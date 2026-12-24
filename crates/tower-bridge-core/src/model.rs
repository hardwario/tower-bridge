//! Shared data types.

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize};

/// Standard sea-level pressure in pascals, the default altitude reference.
pub const STANDARD_SEA_LEVEL_PA: f64 = 101_325.0;

/// A measured quantity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    Temperature,
    Humidity,
    Illuminance,
    Pressure,
    /// Carbon dioxide (TOWER CO2 Module).
    Co2,
    /// Total volatile organic compounds (TOWER VOC-LP Tag, TOWER VOC Tag).
    Voc,
    /// Equivalent CO2, estimated from the VOCs (TOWER VOC Tag).
    Eco2,
}

impl Metric {
    pub const ALL: [Metric; 7] = [
        Metric::Temperature,
        Metric::Humidity,
        Metric::Illuminance,
        Metric::Pressure,
        Metric::Co2,
        Metric::Voc,
        Metric::Eco2,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Metric::Temperature => "temperature",
            Metric::Humidity => "humidity",
            Metric::Illuminance => "illuminance",
            Metric::Pressure => "pressure",
            Metric::Co2 => "co2",
            Metric::Voc => "voc",
            Metric::Eco2 => "eco2",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Metric::Temperature => "Temperature",
            Metric::Humidity => "Humidity",
            Metric::Illuminance => "Illuminance",
            Metric::Pressure => "Pressure",
            Metric::Co2 => "CO2",
            Metric::Voc => "VOC",
            Metric::Eco2 => "eCO2",
        }
    }
}

/// Values produced by one measurement cycle, in SI units: °C, %RH, lux, Pa;
/// CO2 and eCO2 in ppm, TVOC in ppb. `None` means the sensor is absent or the
/// measurement failed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Values {
    pub temperature: Option<f64>,
    pub humidity: Option<f64>,
    pub illuminance: Option<f64>,
    pub pressure: Option<f64>,
    #[serde(default)]
    pub co2: Option<f64>,
    #[serde(default)]
    pub voc: Option<f64>,
    #[serde(default)]
    pub eco2: Option<f64>,
}

impl Values {
    pub fn get(&self, metric: Metric) -> Option<f64> {
        match metric {
            Metric::Temperature => self.temperature,
            Metric::Humidity => self.humidity,
            Metric::Illuminance => self.illuminance,
            Metric::Pressure => self.pressure,
            Metric::Co2 => self.co2,
            Metric::Voc => self.voc,
            Metric::Eco2 => self.eco2,
        }
    }

    pub fn set(&mut self, metric: Metric, value: Option<f64>) {
        match metric {
            Metric::Temperature => self.temperature = value,
            Metric::Humidity => self.humidity = value,
            Metric::Illuminance => self.illuminance = value,
            Metric::Pressure => self.pressure = value,
            Metric::Co2 => self.co2 = value,
            Metric::Voc => self.voc = value,
            Metric::Eco2 => self.eco2 = value,
        }
    }

    pub fn is_empty(&self) -> bool {
        Metric::ALL.iter().all(|m| self.get(*m).is_none())
    }
}

/// A timestamped reading from the sensors on one switch channel of a bridge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Reading {
    /// Unix time in milliseconds (UTC) at the start of the measurement cycle;
    /// the same for every channel measured in that cycle.
    pub ts: i64,
    /// Device identity (USB serial number or a stable substitute).
    pub device: String,
    /// I2C switch channel the values come from.
    #[serde(default)]
    pub channel: u8,
    /// Set for a further sensor (see [`SensorSource::sensor_id`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensor_id: Option<String>,
    #[serde(flatten)]
    pub values: Values,
    /// Altitude in metres derived from pressure and the configured sea-level reference.
    pub altitude: Option<f64>,
}

/// Climate Module hardware revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClimateRevision {
    /// TMP112 (temperature) + SHT20 (humidity).
    R1,
    /// SHT30 (temperature + humidity).
    R2,
}

impl ClimateRevision {
    pub fn as_str(self) -> &'static str {
        match self {
            ClimateRevision::R1 => "R1",
            ClimateRevision::R2 => "R2",
        }
    }
}

/// A TOWER module or tag that carries sensors, or one found but not supported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleKind {
    ClimateModuleR1,
    ClimateModuleR2,
    HumidityTag,
    TemperatureTag,
    LuxMeterTag,
    BarometerTag,
    Co2Module,
    VocLpTag,
    VocTag,
    LcdModule,
    SensorModule,
}

impl ModuleKind {
    /// Product name, e.g. `Humidity Tag`.
    pub fn name(self) -> &'static str {
        match self {
            ModuleKind::ClimateModuleR1 => "Climate Module R1",
            ModuleKind::ClimateModuleR2 => "Climate Module R2",
            ModuleKind::HumidityTag => "Humidity Tag",
            ModuleKind::TemperatureTag => "Temperature Tag",
            ModuleKind::LuxMeterTag => "Lux Meter Tag",
            ModuleKind::BarometerTag => "Barometer Tag",
            ModuleKind::Co2Module => "CO2 Module",
            ModuleKind::VocLpTag => "VOC-LP Tag",
            ModuleKind::VocTag => "VOC Tag",
            ModuleKind::LcdModule => "LCD Module",
            ModuleKind::SensorModule => "Sensor Module",
        }
    }

    pub fn supported(self) -> bool {
        !matches!(self, ModuleKind::LcdModule | ModuleKind::SensorModule)
    }

    pub fn revision(self) -> Option<ClimateRevision> {
        match self {
            ModuleKind::ClimateModuleR1 => Some(ClimateRevision::R1),
            ModuleKind::ClimateModuleR2 => Some(ClimateRevision::R2),
            _ => None,
        }
    }
}

/// Which transport is used to reach the I2C bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    /// FT260 driven directly over USB HID (hidapi).
    Hid,
    /// Linux kernel `hid-ft260` driver exposed through `/dev/i2c-N`.
    I2cDev,
}

/// Identity of an opened bridge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct DeviceInfo {
    pub backend: Backend,
    pub serial: String,
    pub path: String,
    /// FT260 chip version string when known.
    pub chip: Option<String>,
    /// TOWER Bridge Modules plugged in, this one included. Only this one is
    /// read, and the FT260 has no serial number to tell them apart.
    #[serde(default = "one")]
    pub bridges_connected: u32,
    #[serde(default, deserialize_with = "known_entries")]
    pub modules: Vec<ModuleInfo>,
}

/// A module found on a channel, also one the app does not support.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModuleInfo {
    pub module: ModuleKind,
    pub channel: u8,
    pub supported: bool,
}

impl ModuleInfo {
    pub fn new(module: ModuleKind, channel: u8) -> Self {
        Self {
            module,
            channel,
            supported: module.supported(),
        }
    }
}

fn one() -> u32 {
    1
}

/// Why the bridge cannot be used right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceErrorKind {
    /// No TOWER Bridge Module is plugged in.
    NotFound,
    /// The device exists but the OS denied access (Linux udev rules).
    PermissionDenied,
    /// Linux: the kernel driver owns the FT260 but `i2c-dev` is not loaded.
    I2cDevNotLoaded,
    /// Another program holds the device.
    Busy,
    /// Anything else (protocol failure during initialisation, ...).
    Failed,
    /// A remote bridge's API server does not answer (wrong address, down).
    Unreachable,
    /// A remote bridge's API server refused the token.
    Unauthorized,
    /// A remote bridge answered with an error.
    RemoteFailed,
    /// The remote bridge's address is this computer and nothing answers there.
    OwnAddress,
    /// A remote bridge's certificate does not match `bridge.fingerprint`.
    UntrustedCertificate,
    /// HTTPS is on at one end only: the remote bridge or `bridge.tls`.
    HttpsMismatch,
}

/// Connection state reported by the acquisition thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DeviceState {
    /// Looking for a bridge.
    Searching,
    /// The bridge could not be opened.
    #[serde(rename_all = "snake_case")]
    Error {
        kind: DeviceErrorKind,
        message: String,
    },
    /// The bridge is open but no sensor answers on the bus.
    #[serde(rename_all = "snake_case")]
    NoModule { device: DeviceInfo },
    /// The bridge works and sensors were found.
    #[serde(rename_all = "snake_case")]
    Ready {
        device: DeviceInfo,
        /// Which sensor provides each value on each channel, ordered by
        /// channel and metric.
        #[serde(deserialize_with = "known_entries")]
        sources: Vec<SensorSource>,
    },
}

/// The entries of a list this build knows: a newer bridge may report modules
/// and metrics it does not, and one of them must not cost the rest.
pub fn known_entries<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry<T> {
        Known(T),
        Unknown(IgnoredAny),
    }
    let entries = Vec::<Entry<T>>::deserialize(d)?;
    Ok(entries
        .into_iter()
        .filter_map(|e| match e {
            Entry::Known(t) => Some(t),
            Entry::Unknown(_) => None,
        })
        .collect())
}

/// The sensor behind one value: switch channel, module, part and I2C address.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SensorSource {
    pub metric: Metric,
    pub channel: u8,
    pub module: ModuleKind,
    /// Sensor part, e.g. `TMP112`.
    pub sensor: String,
    /// 7-bit I2C address.
    pub address: u8,
    /// Part and address (`sht20-40`) of a further sensor: a second part measuring
    /// the metric on this channel. The first part has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensor_id: Option<String>,
    /// Its readings look like two devices answering at its address.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub address_collision: bool,
}

/// The modules on each channel, in channel order, without repeats.
pub fn modules(sources: &[SensorSource]) -> Vec<(u8, ModuleKind)> {
    let mut out: Vec<(u8, ModuleKind)> = sources.iter().map(|s| (s.channel, s.module)).collect();
    out.sort();
    out.dedup();
    out
}

/// Which source of `metric` an alert comes from, for a notification: `None`
/// while only one sensor measures the metric, else the module name (`Humidity
/// Tag`), with the channel (`Humidity Tag, channel 1`) or the part and address
/// (`Temperature Tag, TMP112 0x49`) when another sensor has the same name.
/// `channel_name` is the channel in the reader's language, with `{n}` for its number.
pub fn source_label(
    sources: &[SensorSource],
    metric: Metric,
    channel: u8,
    sensor_id: Option<&str>,
    channel_name: &str,
) -> Option<String> {
    let channel_text = channel_name.replace("{n}", &channel.to_string());
    let of_metric: Vec<&SensorSource> = sources.iter().filter(|s| s.metric == metric).collect();
    if of_metric.len() < 2 {
        return None;
    }
    let Some(mine) = of_metric
        .iter()
        .find(|s| s.channel == channel && s.sensor_id.as_deref() == sensor_id)
    else {
        return Some(channel_text);
    };
    let label = mine.module.name();
    let twins: Vec<&&SensorSource> = of_metric
        .iter()
        .filter(|s| {
            s.module == mine.module && (s.channel, &s.sensor_id) != (mine.channel, &mine.sensor_id)
        })
        .collect();
    if twins.iter().any(|s| s.channel == channel) {
        Some(format!("{label}, {} 0x{:02X}", mine.sensor, mine.address))
    } else if twins.is_empty() {
        Some(label.to_string())
    } else {
        Some(format!("{label}, {channel_text}"))
    }
}

/// Human readable list, e.g. `Climate Module R1 (channel 0), Humidity Tag,
/// Lux Meter Tag (channel 1)`.
pub fn describe_modules(sources: &[SensorSource]) -> String {
    let modules = modules(sources);
    let mut parts = Vec::new();
    let mut channels: Vec<u8> = modules.iter().map(|(c, _)| *c).collect();
    channels.dedup();
    for channel in channels {
        let names: Vec<&str> = modules
            .iter()
            .filter(|(c, _)| *c == channel)
            .map(|(_, m)| m.name())
            .collect();
        parts.push(format!("{} (channel {channel})", names.join(", ")));
    }
    parts.join(", ")
}

impl DeviceState {
    pub fn device(&self) -> Option<&DeviceInfo> {
        match self {
            DeviceState::NoModule { device } | DeviceState::Ready { device, .. } => Some(device),
            _ => None,
        }
    }

    pub fn is_ready(&self) -> bool {
        matches!(self, DeviceState::Ready { .. })
    }

    /// Sensor sources while ready, otherwise none.
    pub fn sources(&self) -> &[SensorSource] {
        match self {
            DeviceState::Ready { sources, .. } => sources,
            _ => &[],
        }
    }
}

/// Barometric altitude (international standard atmosphere) in metres.
pub fn altitude(pressure_pa: f64, sea_level_pa: f64) -> f64 {
    44_330.77 * (1.0 - (pressure_pa / sea_level_pa).powf(0.190_263))
}

/// Convert degrees Celsius to Fahrenheit.
pub fn celsius_to_fahrenheit(c: f64) -> f64 {
    c * 9.0 / 5.0 + 32.0
}

pub fn fahrenheit_to_celsius(f: f64) -> f64 {
    (f - 32.0) * 5.0 / 9.0
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn altitude_at_reference_is_zero() {
        assert!(altitude(STANDARD_SEA_LEVEL_PA, STANDARD_SEA_LEVEL_PA).abs() < 1e-9);
    }

    #[test]
    fn altitude_decreases_with_pressure() {
        let h = altitude(89_874.6, STANDARD_SEA_LEVEL_PA);
        assert!((h - 1000.0).abs() < 1.0, "h = {h}");
    }

    pub(crate) fn source(
        metric: Metric,
        channel: u8,
        module: ModuleKind,
        sensor_id: Option<&str>,
    ) -> SensorSource {
        SensorSource {
            metric,
            channel,
            module,
            sensor: "X".into(),
            address: 0,
            sensor_id: sensor_id.map(str::to_string),
            address_collision: false,
        }
    }

    #[test]
    fn source_labels_tell_channels_apart() {
        let t = Metric::Temperature;
        let one = [source(t, 0, ModuleKind::ClimateModuleR1, None)];
        assert_eq!(
            source_label(&one, t, 0, None, "channel {n}"),
            None,
            "a single source needs no label"
        );
        let two = [
            source(t, 0, ModuleKind::ClimateModuleR1, None),
            source(t, 1, ModuleKind::HumidityTag, None),
        ];
        assert_eq!(
            source_label(&two, t, 1, None, "channel {n}").as_deref(),
            Some("Humidity Tag")
        );
        assert_eq!(
            source_label(&two, t, 0, None, "channel {n}").as_deref(),
            Some("Climate Module R1")
        );
        let twins = [
            source(t, 0, ModuleKind::HumidityTag, None),
            source(t, 1, ModuleKind::HumidityTag, None),
        ];
        assert_eq!(
            source_label(&twins, t, 1, None, "channel {n}").as_deref(),
            Some("Humidity Tag, channel 1")
        );
        assert_eq!(
            source_label(&two, t, 5, None, "channel {n}").as_deref(),
            Some("channel 5")
        );
    }

    #[test]
    fn device_state_skips_unknown_sources_and_modules() -> Result<(), serde_json::Error> {
        let known = source(Metric::Temperature, 0, ModuleKind::HumidityTag, None);
        let s: DeviceState = serde_json::from_value(serde_json::json!({
            "status": "ready",
            "device": {"backend": "hid", "serial": "", "path": "", "chip": null, "modules": [
                {"module": "humidity_tag", "channel": 0, "supported": true},
                {"module": "new_tag", "channel": 1, "supported": true},
            ]},
            "sources": [known, {"metric": "voc", "channel": 1, "module": "new_tag", "sensor": "X", "address": 0}],
        }))?;
        let modules = [ModuleInfo::new(ModuleKind::HumidityTag, 0)];
        assert!(matches!(s, DeviceState::Ready { device, sources }
            if sources == [known] && device.modules == modules));
        Ok(())
    }

    #[test]
    fn device_state_serializes_with_tag() -> Result<(), serde_json::Error> {
        let s = serde_json::to_value(DeviceState::Searching)?;
        assert_eq!(s["status"], "searching");
        Ok(())
    }
}
