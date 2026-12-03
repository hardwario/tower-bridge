//! Threshold alerts with hysteresis and notification cooldown.
//!
//! All values are SI units (°C, %RH, lux, Pa). The engine is pure: it turns
//! readings into events; the caller decides how to notify. A rule applies to
//! its metric on every I2C channel and every further sensor on it (a Humidity
//! Tag next to a Climate Module), and each such series is tracked on its own.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::model::{Metric, Values};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct AlertRule {
    pub enabled: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Distance back inside the limit needed to clear an alert.
    pub hysteresis: f64,
    /// Minimum milliseconds between two notifications for the same limit.
    pub cooldown_ms: u64,
    pub notify_recovery: bool,
}

impl Default for AlertRule {
    fn default() -> Self {
        Self {
            enabled: false,
            min: None,
            max: None,
            hysteresis: 0.0,
            cooldown_ms: 900_000,
            notify_recovery: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct AlertRules {
    pub temperature: AlertRule,
    pub humidity: AlertRule,
    pub illuminance: AlertRule,
    pub pressure: AlertRule,
    pub co2: AlertRule,
    pub voc: AlertRule,
}

impl Default for AlertRules {
    fn default() -> Self {
        Self {
            temperature: AlertRule {
                min: Some(18.0),
                max: Some(28.0),
                hysteresis: 0.5,
                ..AlertRule::default()
            },
            humidity: AlertRule {
                min: Some(30.0),
                max: Some(60.0),
                hysteresis: 2.0,
                ..AlertRule::default()
            },
            illuminance: AlertRule {
                hysteresis: 10.0,
                ..AlertRule::default()
            },
            pressure: AlertRule {
                hysteresis: 100.0,
                ..AlertRule::default()
            },
            // Above about 1000 ppm a room wants airing.
            co2: AlertRule {
                max: Some(1200.0),
                hysteresis: 50.0,
                ..AlertRule::default()
            },
            voc: AlertRule {
                max: Some(500.0),
                hysteresis: 25.0,
                ..AlertRule::default()
            },
        }
    }
}

impl AlertRules {
    pub fn get(&self, metric: Metric) -> &AlertRule {
        match metric {
            Metric::Temperature => &self.temperature,
            Metric::Humidity => &self.humidity,
            Metric::Illuminance => &self.illuminance,
            Metric::Pressure => &self.pressure,
            Metric::Co2 => &self.co2,
            Metric::Voc => &self.voc,
        }
    }

    pub fn get_mut(&mut self, metric: Metric) -> &mut AlertRule {
        match metric {
            Metric::Temperature => &mut self.temperature,
            Metric::Humidity => &mut self.humidity,
            Metric::Illuminance => &mut self.illuminance,
            Metric::Pressure => &mut self.pressure,
            Metric::Co2 => &mut self.co2,
            Metric::Voc => &mut self.voc,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bound {
    Low,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    Triggered,
    Recovered,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AlertEvent {
    pub ts: i64,
    pub metric: Metric,
    /// I2C channel of the sensor.
    pub channel: u8,
    /// The further sensor of the channel (e.g. `sht20-40`) whose value it
    /// is; absent for the channel's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sensor: Option<String>,
    pub bound: Bound,
    pub kind: AlertKind,
    pub value: f64,
    pub threshold: f64,
    /// Whether a notification should be shown (false when suppressed by the
    /// cooldown, or for a recovery that is not notified).
    pub notify: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ActiveAlert {
    pub metric: Metric,
    pub channel: u8,
    /// See [`AlertEvent::sensor`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensor: Option<String>,
    pub bound: Bound,
    pub since: i64,
    pub threshold: f64,
    pub value: f64,
}

#[derive(Clone, Debug, Default)]
struct BoundState {
    active: bool,
    since: i64,
    value: f64,
    last_notified: Option<i64>,
    notified_episode: bool,
    /// Someone has seen it; kept in memory only, and cleared when the alert
    /// starts again.
    acknowledged: bool,
}

/// A series a rule watches: a metric of a channel, or of a further sensor
/// on it.
pub type Watched = (Metric, u8, Option<String>);

#[derive(Debug, Default)]
pub struct AlertEngine {
    rules: AlertRules,
    state: HashMap<(Metric, u8, Option<String>, Bound), BoundState>,
}

impl AlertEngine {
    pub fn new(rules: AlertRules) -> Self {
        Self {
            rules,
            state: HashMap::new(),
        }
    }

    pub fn rules(&self) -> &AlertRules {
        &self.rules
    }

    /// Replace the rules. Active alerts stay, and the next values are
    /// checked against the new limits: an edit neither repeats a
    /// notification nor forgets when the last one was sent.
    pub fn set_rules(&mut self, rules: AlertRules) {
        // A rule switched off or a limit removed ends its alerts at once:
        // with no readings coming (the bridge unplugged) they would stay.
        self.state.retain(|(metric, _, _, bound), _| {
            let rule = rules.get(*metric);
            rule.enabled
                && match bound {
                    Bound::Low => rule.min.is_some(),
                    Bound::High => rule.max.is_some(),
                }
        });
        self.rules = rules;
    }

    /// End the alerts of series no longer measured (the sensor is gone);
    /// they could never end otherwise. When a notification was shown is
    /// kept: a loose connector must not notify on every return. Returns
    /// whether an active alert ended.
    pub fn retain_sources(&mut self, measured: &[Watched]) -> bool {
        let before = self.active().len();
        for ((m, c, sensor, _), s) in &mut self.state {
            if !measured
                .iter()
                .any(|(mm, cc, ss)| (mm, cc, ss) == (m, c, sensor))
            {
                *s = BoundState {
                    last_notified: s.last_notified,
                    ..BoundState::default()
                };
            }
        }
        self.active().len() != before
    }

    /// Check the values of `channel`'s reading.
    pub fn evaluate(&mut self, ts: i64, channel: u8, values: &Values) -> Vec<AlertEvent> {
        self.evaluate_series(ts, channel, None, values)
    }

    /// Check the values of a reading of `channel`, or of its further
    /// `sensor`.
    pub fn evaluate_series(
        &mut self,
        ts: i64,
        channel: u8,
        sensor: Option<&str>,
        values: &Values,
    ) -> Vec<AlertEvent> {
        let mut events = Vec::new();
        let sensor = sensor.map(str::to_string);
        for metric in Metric::ALL {
            let rule = self.rules.get(metric).clone();
            for bound in [Bound::Low, Bound::High] {
                let limit = match bound {
                    Bound::Low => rule.min,
                    Bound::High => rule.max,
                };
                let (true, Some(limit)) = (rule.enabled, limit) else {
                    self.state
                        .retain(|(m, _, _, b), _| (*m, *b) != (metric, bound));
                    continue;
                };
                let Some(value) = values.get(metric) else {
                    continue;
                };
                let st = self
                    .state
                    .entry((metric, channel, sensor.clone(), bound))
                    .or_default();
                let hyst = rule.hysteresis.max(0.0);
                let (beyond, back_inside) = match bound {
                    Bound::High => (value > limit, value <= limit - hyst),
                    Bound::Low => (value < limit, value >= limit + hyst),
                };
                st.value = value;
                let cooldown_ms = i64::try_from(rule.cooldown_ms).unwrap_or(i64::MAX);
                let cooled_down = st
                    .last_notified
                    .is_none_or(|t| ts.saturating_sub(t) >= cooldown_ms);
                if st.active && beyond && !st.notified_episode && cooled_down {
                    // An alert that started within the repeat interval was
                    // held back, not dropped: still beyond the limit once the
                    // interval has passed, it is notified (and logged) now.
                    // Otherwise a value that briefly came back and then stayed
                    // out of range for hours would never be reported.
                    st.notified_episode = true;
                    st.last_notified = Some(ts);
                    events.push(AlertEvent {
                        ts,
                        metric,
                        channel,
                        sensor: sensor.clone(),
                        bound,
                        kind: AlertKind::Triggered,
                        value,
                        threshold: limit,
                        notify: true,
                    });
                } else if !st.active && beyond {
                    let notify = cooled_down;
                    st.active = true;
                    st.acknowledged = false;
                    st.since = ts;
                    st.notified_episode = notify;
                    if notify {
                        st.last_notified = Some(ts);
                    }
                    events.push(AlertEvent {
                        ts,
                        metric,
                        channel,
                        sensor: sensor.clone(),
                        bound,
                        kind: AlertKind::Triggered,
                        value,
                        threshold: limit,
                        notify,
                    });
                } else if st.active && back_inside {
                    st.active = false;
                    events.push(AlertEvent {
                        ts,
                        metric,
                        channel,
                        sensor: sensor.clone(),
                        bound,
                        kind: AlertKind::Recovered,
                        value,
                        threshold: limit,
                        notify: rule.notify_recovery && st.notified_episode,
                    });
                    st.notified_episode = false;
                }
            }
        }
        events
    }

    /// Mark every active alert as seen. Alerts that start later, or start
    /// again, are not.
    pub fn acknowledge_all(&mut self) {
        for s in self.state.values_mut().filter(|s| s.active) {
            s.acknowledged = true;
        }
    }

    pub fn active(&self) -> Vec<ActiveAlert> {
        self.active_where(|_| true)
    }

    /// The active alerts nobody has acknowledged.
    pub fn unacknowledged(&self) -> Vec<ActiveAlert> {
        self.active_where(|s| !s.acknowledged)
    }

    fn active_where(&self, keep: impl Fn(&BoundState) -> bool) -> Vec<ActiveAlert> {
        let mut out: Vec<ActiveAlert> = self
            .state
            .iter()
            .filter(|(_, s)| s.active && keep(s))
            .filter_map(|((metric, channel, sensor, bound), s)| {
                let rule = self.rules.get(*metric);
                let threshold = match bound {
                    Bound::Low => rule.min,
                    Bound::High => rule.max,
                }?;
                Some(ActiveAlert {
                    metric: *metric,
                    channel: *channel,
                    sensor: sensor.clone(),
                    bound: *bound,
                    since: s.since,
                    threshold,
                    value: s.value,
                })
            })
            .collect();
        out.sort_by(|a, b| {
            (a.metric as u8, a.channel, &a.sensor, a.bound as u8).cmp(&(
                b.metric as u8,
                b.channel,
                &b.sensor,
                b.bound as u8,
            ))
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(v: Option<f64>) -> Values {
        Values {
            temperature: v,
            ..Values::default()
        }
    }

    fn engine() -> AlertEngine {
        AlertEngine::new(AlertRules {
            temperature: AlertRule {
                enabled: true,
                min: Some(18.0),
                max: Some(25.0),
                hysteresis: 1.0,
                cooldown_ms: 600_000,
                notify_recovery: true,
            },
            ..AlertRules::default()
        })
    }

    fn kinds(ev: &[AlertEvent]) -> Vec<(Bound, AlertKind, bool)> {
        ev.iter().map(|e| (e.bound, e.kind, e.notify)).collect()
    }

    #[test]
    fn trigger_and_recover_with_hysteresis() {
        let mut e = engine();
        assert!(e.evaluate(0, 0, &temp(Some(24.0))).is_empty());
        let ev = e.evaluate(1_000, 0, &temp(Some(25.5)));
        assert_eq!(kinds(&ev), vec![(Bound::High, AlertKind::Triggered, true)]);
        assert_eq!(e.active().len(), 1);
        // Inside the limit but within hysteresis: still active.
        assert!(e.evaluate(2_000, 0, &temp(Some(24.5))).is_empty());
        let ev = e.evaluate(3_000, 0, &temp(Some(23.9)));
        assert_eq!(kinds(&ev), vec![(Bound::High, AlertKind::Recovered, true)]);
        assert!(e.active().is_empty());
    }

    #[test]
    fn flapping_is_rate_limited_by_cooldown() {
        let mut e = engine();
        let ev = e.evaluate(0, 0, &temp(Some(26.0)));
        assert!(ev[0].notify);
        let ev = e.evaluate(10_000, 0, &temp(Some(23.0)));
        assert_eq!(kinds(&ev), vec![(Bound::High, AlertKind::Recovered, true)]);
        // Re-trigger within the 600 s cooldown: event but no notification,
        // and its recovery is not notified either.
        let ev = e.evaluate(20_000, 0, &temp(Some(26.0)));
        assert_eq!(kinds(&ev), vec![(Bound::High, AlertKind::Triggered, false)]);
        let ev = e.evaluate(30_000, 0, &temp(Some(23.0)));
        assert_eq!(kinds(&ev), vec![(Bound::High, AlertKind::Recovered, false)]);
        // After the cooldown it notifies again.
        let ev = e.evaluate(700_000, 0, &temp(Some(26.0)));
        assert_eq!(kinds(&ev), vec![(Bound::High, AlertKind::Triggered, true)]);
    }

    #[test]
    fn an_alert_held_back_by_the_cooldown_is_notified_once_it_passed() {
        let mut e = engine();
        e.evaluate(0, 0, &temp(Some(26.0)));
        e.evaluate(10_000, 0, &temp(Some(23.0)));
        // Back beyond the limit within the 600 s cooldown, and it stays there.
        let ev = e.evaluate(20_000, 0, &temp(Some(26.0)));
        assert_eq!(kinds(&ev), vec![(Bound::High, AlertKind::Triggered, false)]);
        assert!(e.evaluate(300_000, 0, &temp(Some(26.5))).is_empty());
        // Inside the hysteresis band (24 to 25) it is no longer beyond: wait.
        assert!(e.evaluate(600_000, 0, &temp(Some(24.5))).is_empty());
        let ev = e.evaluate(610_000, 0, &temp(Some(26.0)));
        assert_eq!(kinds(&ev), vec![(Bound::High, AlertKind::Triggered, true)]);
        assert_eq!(e.active()[0].since, 20_000);
        // Once only, and its recovery is notified like any other.
        assert!(e.evaluate(2_000_000, 0, &temp(Some(26.0))).is_empty());
        let ev = e.evaluate(2_010_000, 0, &temp(Some(23.0)));
        assert_eq!(kinds(&ev), vec![(Bound::High, AlertKind::Recovered, true)]);
    }

    #[test]
    fn low_bound() {
        let mut e = engine();
        let ev = e.evaluate(0, 0, &temp(Some(17.0)));
        assert_eq!(kinds(&ev), vec![(Bound::Low, AlertKind::Triggered, true)]);
        assert!(e.evaluate(1, 0, &temp(Some(18.5))).is_empty());
        let ev = e.evaluate(2, 0, &temp(Some(19.0)));
        assert_eq!(kinds(&ev), vec![(Bound::Low, AlertKind::Recovered, true)]);
    }

    #[test]
    fn missing_values_keep_state() {
        let mut e = engine();
        e.evaluate(0, 0, &temp(Some(30.0)));
        assert!(e.evaluate(1, 0, &temp(None)).is_empty());
        assert_eq!(e.active().len(), 1);
    }

    #[test]
    fn a_rule_edit_keeps_the_alert_and_checks_the_new_limits() {
        let mut e = engine();
        e.evaluate(0, 0, &temp(Some(30.0)));
        // Only the repeat interval changes: no second notification.
        let mut rules = e.rules().clone();
        rules.temperature.cooldown_ms += 60_000;
        e.set_rules(rules.clone());
        assert!(e.evaluate(1, 0, &temp(Some(30.0))).is_empty());
        assert_eq!(e.active().len(), 1);
        // A limit above the value ends it, as the value falling would.
        rules.temperature.max = Some(35.0);
        e.set_rules(rules);
        let ev = e.evaluate(2, 0, &temp(Some(30.0)));
        assert_eq!(kinds(&ev), vec![(Bound::High, AlertKind::Recovered, true)]);
        assert!(e.active().is_empty());
    }

    #[test]
    fn disabling_clears_state() {
        let mut e = engine();
        e.evaluate(0, 0, &temp(Some(30.0)));
        let mut rules = e.rules().clone();
        rules.temperature.enabled = false;
        e.set_rules(rules);
        assert!(e.active().is_empty(), "at once, not at the next reading");
        assert!(e.evaluate(1, 0, &temp(Some(30.0))).is_empty());
        assert!(e.active().is_empty());
    }

    #[test]
    fn channels_are_tracked_separately() {
        let mut e = engine();
        let ev = e.evaluate(0, 1, &temp(Some(30.0)));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].channel, 1);
        assert!(e.evaluate(1, 0, &temp(Some(20.0))).is_empty());
        let active = e.active();
        assert_eq!(active.len(), 1);
        assert_eq!((active[0].channel, active[0].bound), (1, Bound::High));
        let ev = e.evaluate(2, 0, &temp(Some(30.0)));
        assert_eq!(ev.len(), 1, "channel 0 alerts on its own");
        assert_eq!(e.active().len(), 2);
    }

    #[test]
    fn alerts_of_vanished_sensors_are_cleared() {
        let mut e = engine();
        e.evaluate(0, 1, &temp(Some(30.0)));
        e.evaluate(0, 0, &temp(Some(30.0)));
        assert_eq!(e.active().len(), 2);
        // Channel 1 lost its thermometer but kept other sensors.
        let measured = [
            (Metric::Temperature, 0, None),
            (Metric::Humidity, 0, None),
            (Metric::Humidity, 1, None),
        ];
        assert!(e.retain_sources(&measured));
        let active = e.active();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].channel, 0);
        assert!(!e.retain_sources(&measured), "nothing more to drop");
    }

    #[test]
    fn a_further_sensor_alerts_on_its_own() {
        let mut e = engine();
        assert!(e.evaluate(0, 0, &temp(Some(20.0))).is_empty());
        let ev = e.evaluate_series(0, 0, Some("sht20-40"), &temp(Some(30.0)));
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].sensor.as_deref(), Some("sht20-40"));
        assert!(ev[0].notify);
        let active = e.active();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].sensor.as_deref(), Some("sht20-40"));
        assert!(
            e.evaluate(1, 0, &temp(Some(20.0))).is_empty(),
            "the channel's value does not end the tag's alert"
        );
        assert_eq!(e.active().len(), 1);
        // The tag is unplugged: its alert ends, the channel's stays watched.
        assert!(e.retain_sources(&[(Metric::Temperature, 0, None)]));
        assert!(e.active().is_empty());
    }

    #[test]
    fn huge_cooldown_never_renotifies() {
        let mut e = engine();
        let mut rules = e.rules().clone();
        rules.temperature.cooldown_ms = u64::MAX;
        e.set_rules(rules);
        assert!(e.evaluate(1_000, 0, &temp(Some(30.0)))[0].notify);
        e.evaluate(2_000, 0, &temp(Some(20.0)));
        let ev = e.evaluate(3_000, 0, &temp(Some(30.0)));
        assert_eq!(kinds(&ev), vec![(Bound::High, AlertKind::Triggered, false)]);
    }

    #[test]
    fn no_recovery_notification_when_disabled() {
        let mut e = engine();
        let mut rules = e.rules().clone();
        rules.temperature.notify_recovery = false;
        e.set_rules(rules);
        e.evaluate(0, 0, &temp(Some(30.0)));
        let ev = e.evaluate(1, 0, &temp(Some(20.0)));
        assert_eq!(kinds(&ev), vec![(Bound::High, AlertKind::Recovered, false)]);
    }

    #[test]
    fn acknowledging_marks_the_active_alerts() {
        let mut e = engine();
        e.evaluate(0, 0, &temp(Some(30.0)));
        assert_eq!(e.unacknowledged().len(), 1);
        e.acknowledge_all();
        assert!(e.unacknowledged().is_empty());
        assert_eq!(e.active().len(), 1, "it is still active");
    }

    #[test]
    fn an_alert_that_clears_and_returns_is_not_acknowledged() {
        let mut e = engine();
        e.evaluate(0, 0, &temp(Some(30.0)));
        e.acknowledge_all();
        e.evaluate(1_000, 0, &temp(Some(20.0)));
        e.evaluate(2_000, 0, &temp(Some(30.0)));
        assert_eq!(e.unacknowledged().len(), 1);
    }

    #[test]
    fn an_alert_that_starts_later_is_not_acknowledged() {
        let mut e = engine();
        e.evaluate(0, 0, &temp(Some(30.0)));
        e.acknowledge_all();
        e.evaluate(1_000, 1, &temp(Some(30.0)));
        let open: Vec<u8> = e.unacknowledged().iter().map(|a| a.channel).collect();
        assert_eq!(open, vec![1]);
    }

    #[test]
    fn new_rules_keep_acknowledged() {
        let mut e = engine();
        e.evaluate(0, 0, &temp(Some(30.0)));
        e.acknowledge_all();
        let mut rules = e.rules().clone();
        rules.temperature.max = Some(26.0);
        e.set_rules(rules);
        assert_eq!(e.active().len(), 1);
        assert!(e.unacknowledged().is_empty());
    }
}
