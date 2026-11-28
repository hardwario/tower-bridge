//! What front ends, the API and MQTT ask of the service: settings changes and
//! commands to the bridge. The acquisition thread owns the bridge, so each
//! command goes to it over a channel and waits for its reply.

use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::Receiver;
use tower_bridge_core::acquisition::{AcqCommand, AcqError, Reply, RescanOutcome};
use tower_bridge_core::mqtt::{MqttCommand, warn_rarely};
use tower_bridge_core::nfc::NfcInfo;
use tower_bridge_core::relay::RelayInfo;
use tower_bridge_core::sensor_module::{IoChange, SensorModuleInfo};
use tracing::warn;

use crate::hub::HubMsg;
use crate::settings::Settings;
use crate::state::ServiceState;

impl ServiceState {
    /// Validate, persist and apply new settings.
    pub fn apply_settings(&self, new: Settings) -> std::io::Result<Arc<Settings>> {
        let _guard = self.settings_lock.lock();
        self.apply_locked(new)
    }

    /// Change part of the current settings and apply them.
    pub fn update_settings(
        &self,
        change: impl FnOnce(&mut Settings),
    ) -> std::io::Result<Arc<Settings>> {
        let _guard = self.settings_lock.lock();
        let mut s = (*self.settings()).clone();
        change(&mut s);
        self.apply_locked(s)
    }

    fn apply_locked(&self, new: Settings) -> std::io::Result<Arc<Settings>> {
        let new = Arc::new(new.validated());
        new.save(&self.paths.settings_file())?;
        let old = std::mem::replace(&mut *self.settings.write(), new.clone());
        if old.sample_interval_ms != new.sample_interval_ms {
            let _ = self
                .acq_tx
                .send(AcqCommand::SetInterval(Duration::from_millis(
                    new.sample_interval_ms,
                )));
        }
        if old.i2c_channel != new.i2c_channel {
            let _ = self.acq_tx.send(AcqCommand::SetChannel(new.i2c_channel));
        }
        if old.climate_r1 != new.climate_r1 {
            let _ = self.acq_tx.send(AcqCommand::SetClimateR1(new.climate_r1));
        }
        if old.io != new.io {
            let _ = self
                .acq_tx
                .send(AcqCommand::SetReadInputC(new.io.read_input_c));
        }
        let _ = self.hub_tx.send(HubMsg::SettingsChanged {
            old: old.clone(),
            new: new.clone(),
        });
        if old.api != new.api {
            self.apply_api();
        }
        self.observer().settings_changed(self, &old, &new);
        Ok(new)
    }

    /// Send a command to the acquisition thread and wait for its reply.
    fn request<T>(
        &self,
        make: impl FnOnce(Reply<T>) -> AcqCommand,
        timeout: Duration,
    ) -> Result<T, AcqError> {
        let (reply, done) = crossbeam_channel::bounded(1);
        self.acq_tx
            .send(make(reply))
            .map_err(|e| AcqError::Bus(e.to_string()))?;
        done.recv_timeout(timeout)
            .map_err(|_| AcqError::Bus("no response from the measurement thread".into()))?
    }

    /// Blink the bridge LED; returns when the blinking has finished.
    pub fn identify(&self) -> Result<(), AcqError> {
        self.request(|r| AcqCommand::Identify(Some(r)), Duration::from_secs(5))
    }

    /// Look for the sensors again and report what was found.
    pub fn rescan(&self) -> Result<RescanOutcome, AcqError> {
        self.request(|r| AcqCommand::Rescan(Some(r)), Duration::from_secs(10))
    }

    /// Switch the Relay Module to `true` or `false`; returns its new state.
    pub fn set_relay(&self, state: bool) -> Result<RelayInfo, AcqError> {
        self.request(
            |r| AcqCommand::SetRelay(state, Some(r)),
            Duration::from_secs(5),
        )
    }

    /// Timed relay pulse; the length defaults to the setting. Returns once
    /// the relay has switched over.
    pub fn pulse_relay(
        &self,
        state: Option<bool>,
        duration: Option<Duration>,
    ) -> Result<RelayInfo, AcqError> {
        let duration = duration
            .unwrap_or_else(|| Duration::from_millis(self.settings().relay.pulse_duration_ms));
        self.request(
            |r| AcqCommand::PulseRelay {
                state,
                duration,
                reply: Some(r),
            },
            Duration::from_secs(5),
        )
    }

    /// Change the Sensor Module's outputs (what `change` leaves out stays);
    /// returns its state afterwards.
    pub fn set_io(&self, change: IoChange) -> Result<SensorModuleInfo, AcqError> {
        self.request(
            |r| AcqCommand::SetIo(change, Some(r)),
            Duration::from_secs(5),
        )
    }

    /// Write a URL to the NFC Tag; returns what the tag holds afterwards. Up
    /// to 240 bytes take 16 blocks of about 25 ms each, after the
    /// measurement that may be running.
    pub fn write_nfc_url(&self, url: String) -> Result<NfcInfo, AcqError> {
        self.request(
            |r| AcqCommand::WriteNfcUrl(url, Some(r)),
            Duration::from_secs(10),
        )
    }
}

/// Carry out commands for the relay and the Sensor Module's outputs received
/// over MQTT, when allowed.
pub(crate) fn spawn_mqtt_commands(
    state: Arc<ServiceState>,
    rx: Receiver<MqttCommand>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("mqtt-commands".into())
        .spawn(move || {
            while let Ok(first) = rx.recv() {
                let mut burst = vec![first];
                burst.extend(rx.try_iter());
                let mqtt = state.settings().mqtt.clone();
                if !(mqtt.enabled && mqtt.allow_control) {
                    warn_rarely("ignored MQTT command: control over MQTT is off");
                    continue;
                }
                for cmd in coalesce(burst) {
                    run_mqtt_command(&state, cmd);
                }
            }
        })
        .map(|_| ())
}

/// What a burst of commands comes to. A looping automation would otherwise
/// keep the bridge switching long after the caller gave up, so the relay
/// switches once: its last command wins, whatever its kind, as with the other
/// ways in. The Sensor Module's outputs are not alike: each command names
/// other outputs, so each channel gets one change with every output the burst
/// names, a later command overriding an earlier one for the same output. The
/// relay comes first, then the channels in the order they first appeared.
fn coalesce(burst: Vec<MqttCommand>) -> Vec<MqttCommand> {
    let mut relay = None;
    let mut io: Vec<(u8, IoChange)> = Vec::new();
    for cmd in burst {
        match cmd {
            MqttCommand::SetRelay { .. } | MqttCommand::PulseRelay { .. } => relay = Some(cmd),
            MqttCommand::SetIo { channel, change } => {
                match io.iter_mut().find(|(c, _)| *c == channel) {
                    Some((_, kept)) => {
                        *kept = IoChange {
                            vdd: change.vdd.or(kept.vdd),
                            a: change.a.or(kept.a),
                            b: change.b.or(kept.b),
                        };
                    }
                    None => io.push((channel, change)),
                }
            }
        }
    }
    relay
        .into_iter()
        .chain(
            io.into_iter()
                .map(|(channel, change)| MqttCommand::SetIo { channel, change }),
        )
        .collect()
}

/// Carry out one command, once control over MQTT has been checked.
fn run_mqtt_command(state: &ServiceState, cmd: MqttCommand) {
    let channel = cmd.channel();
    match cmd {
        MqttCommand::SetRelay { state: on, .. } => {
            relay_command(state, channel, |s| s.set_relay(on));
        }
        MqttCommand::PulseRelay {
            state: on,
            duration,
            ..
        } => relay_command(state, channel, |s| s.pulse_relay(on, duration)),
        MqttCommand::SetIo { change, .. } => io_command(state, channel, change),
    }
}

/// The Relay Module a command names must be there, on that channel.
fn relay_command(
    state: &ServiceState,
    channel: u8,
    run: impl FnOnce(&ServiceState) -> Result<RelayInfo, AcqError>,
) {
    if state.relay.read().map(|r| r.channel) != Some(channel) {
        warn_rarely(&format!(
            "ignored MQTT command: no Relay Module on I2C channel {channel}"
        ));
        return;
    }
    if let Err(e) = run(state) {
        warn!("MQTT relay command failed: {e}");
    }
}

/// The Sensor Module a command names must be there, on that channel.
fn io_command(state: &ServiceState, channel: u8, change: IoChange) {
    let Some(change) = io_change_to_run(state.io.read().as_ref(), channel, change) else {
        return;
    };
    if let Err(e) = state.set_io(change) {
        warn!("MQTT Sensor Module command failed: {e}");
    }
}

/// What of `change` the module `io` can carry out for a command naming
/// `channel`; `None` when there is nothing to do.
fn io_change_to_run(
    io: Option<&SensorModuleInfo>,
    channel: u8,
    mut change: IoChange,
) -> Option<IoChange> {
    let Some(io) = io.filter(|io| io.channel == channel) else {
        warn_rarely(&format!(
            "ignored MQTT command: no Sensor Module on I2C channel {channel}"
        ));
        return None;
    };
    // Each topic is a command of its own: the others of the same burst still
    // count, unlike a request that names VDD too, which is refused whole.
    if change.vdd.is_some() && io.vdd.is_none() {
        warn_rarely("ignored MQTT command: Sensor Module R1.0 cannot switch VDD");
        change.vdd = None;
    }
    (!change.is_empty()).then_some(change)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tower_bridge_core::sensor_module::{InputStatus, Pull, Revision};

    use super::*;

    fn io(channel: u8, change: IoChange) -> MqttCommand {
        MqttCommand::SetIo { channel, change }
    }

    fn vdd(on: bool) -> IoChange {
        IoChange {
            vdd: Some(on),
            ..IoChange::default()
        }
    }

    fn a(pull: Pull) -> IoChange {
        IoChange {
            a: Some(pull),
            ..IoChange::default()
        }
    }

    fn b(pull: Pull) -> IoChange {
        IoChange {
            b: Some(pull),
            ..IoChange::default()
        }
    }

    #[test]
    fn a_burst_keeps_the_last_relay_command_and_every_io_change() {
        let burst = vec![
            MqttCommand::SetRelay {
                channel: 0,
                state: true,
            },
            io(0, vdd(true)),
            MqttCommand::PulseRelay {
                channel: 0,
                state: None,
                duration: Some(Duration::from_secs(1)),
            },
            io(0, a(Pull::PullUp4k7)),
            io(1, b(Pull::PullUp56r)),
            // A later field overrides the earlier one for the same channel.
            io(0, vdd(false)),
            MqttCommand::SetRelay {
                channel: 0,
                state: false,
            },
            io(0, b(Pull::Off)),
        ];
        assert_eq!(
            coalesce(burst),
            vec![
                // The relay comes first and keeps its last command, of
                // whatever kind.
                MqttCommand::SetRelay {
                    channel: 0,
                    state: false,
                },
                // I/O follows in the order its channels first appeared.
                io(
                    0,
                    IoChange {
                        vdd: Some(false),
                        a: Some(Pull::PullUp4k7),
                        b: Some(Pull::Off),
                    }
                ),
                io(1, b(Pull::PullUp56r)),
            ]
        );
    }

    /// A Sensor Module on channel 0: an R1.1, which can switch VDD, or an
    /// R1.0, which cannot (its `vdd` is `None`).
    fn module(revision: Revision) -> SensorModuleInfo {
        let r1_0 = revision == Revision::R1_0;
        SensorModuleInfo {
            channel: 0,
            address: 0x3E,
            revision,
            vdd: (!r1_0).then_some(false),
            a: Pull::Off,
            b: Pull::Off,
            c: None,
            c_status: if r1_0 {
                InputStatus::NotAvailable
            } else {
                InputStatus::Disabled
            },
        }
    }

    /// What `run_mqtt_command` would hand to the module for each command of
    /// a coalesced burst.
    fn to_run(module: Option<&SensorModuleInfo>, burst: Vec<MqttCommand>) -> Vec<IoChange> {
        coalesce(burst)
            .into_iter()
            .filter_map(|cmd| match cmd {
                MqttCommand::SetIo { channel, change } => io_change_to_run(module, channel, change),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_vdd_command_for_an_r1_0_is_dropped_and_the_rest_of_the_burst_runs() {
        let r1_0 = module(Revision::R1_0);
        // The VDD topic has no meaning on an R1.0; the pull-up topic of the
        // same burst still does.
        assert_eq!(
            to_run(
                Some(&r1_0),
                vec![io(0, vdd(true)), io(0, a(Pull::PullUp4k7))]
            ),
            vec![a(Pull::PullUp4k7)]
        );
        // A burst of nothing but VDD runs nothing at all.
        assert!(to_run(Some(&r1_0), vec![io(0, vdd(true))]).is_empty());
        assert!(to_run(Some(&r1_0), vec![io(0, vdd(true)), io(0, vdd(false))]).is_empty());
        // An R1.1 takes all of it; no module on the channel takes none.
        let r1_1 = module(Revision::R1_1);
        let burst = || vec![io(0, vdd(true)), io(0, a(Pull::PullUp4k7))];
        assert_eq!(
            to_run(Some(&r1_1), burst()),
            vec![IoChange {
                vdd: Some(true),
                a: Some(Pull::PullUp4k7),
                ..IoChange::default()
            }]
        );
        assert!(to_run(Some(&r1_1), vec![io(1, a(Pull::Off))]).is_empty());
        assert!(to_run(None, burst()).is_empty());
    }

    #[test]
    fn io_changes_do_not_hide_behind_relay_commands_or_each_other() {
        assert!(coalesce(Vec::new()).is_empty());
        // Without a relay command, none is invented.
        assert_eq!(
            coalesce(vec![io(0, a(Pull::Off)), io(0, vdd(true))]),
            vec![io(
                0,
                IoChange {
                    vdd: Some(true),
                    a: Some(Pull::Off),
                    ..IoChange::default()
                }
            )]
        );
        // One command each stays as it is; the last relay command wins even
        // when it names another channel (the channel check comes later).
        let burst = vec![
            io(1, vdd(false)),
            MqttCommand::SetRelay {
                channel: 0,
                state: true,
            },
            MqttCommand::PulseRelay {
                channel: 1,
                state: Some(true),
                duration: None,
            },
        ];
        assert_eq!(
            coalesce(burst),
            vec![
                MqttCommand::PulseRelay {
                    channel: 1,
                    state: Some(true),
                    duration: None,
                },
                io(1, vdd(false)),
            ]
        );
    }
}
