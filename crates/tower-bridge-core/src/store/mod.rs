//! SQLite history of readings and alerts.
//!
//! One writer connection (owned by the app's hub thread) inserts readings;
//! readers open short-lived read-only connections. WAL mode lets both run
//! concurrently. Values are stored in SI units (°C, %RH, lux, Pa), one row
//! per measurement cycle and I2C channel.

mod export;
mod history;
mod hourly;
mod retention;
mod schema;
#[cfg(feature = "xlsx")]
mod xlsx;

use std::collections::HashMap;
use std::path::Path;

pub use rusqlite::Connection;
use rusqlite::{OpenFlags, OptionalExtension, ToSql, params, params_from_iter};
use serde::Serialize;

pub use export::{CsvOptions, export_to_file, write_csv};
pub use history::{History, HistoryQuery, Series, bucket_for, query as history};
pub use retention::purge_older_than;
#[cfg(feature = "xlsx")]
pub use xlsx::{XlsxLabels, export_xlsx_to_file};

use crate::alerts::{AlertEvent, AlertKind, Bound};
use crate::model::Reading;

/// A table of readings; its hourly summary is `{name}_hourly`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Table {
    pub name: &'static str,
    /// `channel`, or `channel, sensor_id`: the columns of one series.
    pub key: &'static str,
    /// `NULL` or `sensor_id`: the sensor id as an SQL expression.
    pub sensor_id: &'static str,
}

pub(crate) const READINGS: Table = Table {
    name: "readings",
    key: "channel",
    sensor_id: "NULL",
};

pub(crate) const SENSOR_READINGS: Table = Table {
    name: "sensor_readings",
    key: "channel, sensor_id",
    sensor_id: "sensor_id",
};

pub(crate) const TABLES: [Table; 2] = [READINGS, SENSOR_READINGS];

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Export(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

impl StoreError {
    /// The file is damaged or not a database at all.
    pub fn is_corrupt(&self) -> bool {
        matches!(
            self,
            StoreError::Sqlite(rusqlite::Error::SqliteFailure(e, _))
                if matches!(e.code, rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt)
        )
    }
}

/// Read-write handle.
pub struct Store {
    conn: Connection,
    device_ids: HashMap<String, i64>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::from_connection(Connection::open(path)?)
    }

    /// Open the database; a damaged one is moved aside (with its journal)
    /// and a new one created, rather than running without history. Returns
    /// where the damaged file went.
    pub fn open_or_replace(path: &Path) -> Result<(Self, Option<std::path::PathBuf>)> {
        match Self::open(path) {
            Err(e) if e.is_corrupt() => {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let mut aside = path.as_os_str().to_owned();
                aside.push(format!(".corrupt-{stamp}"));
                let aside = std::path::PathBuf::from(aside);
                std::fs::rename(path, &aside)?;
                // The write-ahead log goes along: it may hold the newest
                // transactions, for whoever tries to rescue the copy.
                let with = |p: &Path, suffix: &str| {
                    let mut name = p.as_os_str().to_owned();
                    name.push(suffix);
                    std::path::PathBuf::from(name)
                };
                let _ = std::fs::rename(with(path, "-wal"), with(&aside, "-wal"));
                let _ = std::fs::remove_file(with(path, "-shm"));
                Ok((Self::open(path)?, Some(aside)))
            }
            other => other.map(|s| (s, None)),
        }
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(mut conn: Connection) -> Result<Self> {
        schema::migrate(&conn)?;
        let tx = conn.transaction()?;
        hourly::catch_up(&tx, READINGS)?;
        tx.commit()?;
        Ok(Self {
            conn,
            device_ids: HashMap::new(),
        })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Register a device (or update its revision) and return its id.
    pub fn device_id(&mut self, serial: &str, revision: Option<&str>) -> Result<i64> {
        if revision.is_none()
            && let Some(id) = self.device_ids.get(serial)
        {
            return Ok(*id);
        }
        let id: i64 = self.conn.query_row(
            "INSERT INTO devices (serial, revision, first_seen) VALUES (?1, ?2, ?3)
             ON CONFLICT(serial) DO UPDATE SET revision = COALESCE(excluded.revision, devices.revision)
             RETURNING id",
            params![serial, revision, crate::acquisition::unix_ms()],
            |r| r.get(0),
        )?;
        self.device_ids.insert(serial.to_string(), id);
        Ok(id)
    }

    /// Insert a reading, and update the hourly summary of its hour.
    pub fn insert(&mut self, reading: &Reading) -> Result<()> {
        if reading.values.is_empty() {
            return Ok(());
        }
        let device_id = self.device_id(&reading.device, None)?;
        let tx = self.conn.transaction()?;
        let table = insert_row(&tx, device_id, reading)?;
        hourly::refresh(&tx, table, hourly::hour_of(reading.ts), reading.channel)?;
        tx.commit()?;
        Ok(())
    }

    /// Insert many readings in one transaction; each hour's summary is
    /// computed once at the end.
    pub fn insert_many(&mut self, readings: &[Reading]) -> Result<()> {
        let mut devices = HashMap::new();
        for r in readings.iter().filter(|r| !r.values.is_empty()) {
            if !devices.contains_key(&r.device) {
                devices.insert(r.device.clone(), self.device_id(&r.device, None)?);
            }
        }
        let tx = self.conn.transaction()?;
        let mut hours = std::collections::BTreeSet::new();
        for r in readings {
            if let Some(&device_id) = devices.get(&r.device)
                && !r.values.is_empty()
            {
                let table = insert_row(&tx, device_id, r)?;
                hours.insert((table, hourly::hour_of(r.ts), r.channel));
            }
        }
        hourly::refresh_all(&tx, &hours)?;
        // Dropped without a commit on an error: rolled back.
        tx.commit()?;
        Ok(())
    }

    pub fn log_alert(&mut self, ev: &AlertEvent) -> Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO alert_log (ts, metric, channel, sensor_id, bound, kind, value, threshold)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?
            .execute(params![
                ev.ts,
                ev.metric.as_str(),
                ev.channel,
                ev.sensor_id,
                bound_str(ev.bound),
                kind_str(ev.kind),
                ev.value,
                ev.threshold
            ])?;
        Ok(())
    }

    pub fn add_mark(&mut self, ts: i64) -> Result<()> {
        self.conn
            .prepare_cached("INSERT OR IGNORE INTO marks (ts) VALUES (?1)")?
            .execute(params![ts])?;
        Ok(())
    }

    /// Delete data older than `cutoff_ms`; returns deleted reading rows.
    pub fn purge_older_than(&mut self, cutoff_ms: i64) -> Result<usize> {
        purge_older_than(&self.conn, cutoff_ms)
    }
}

fn insert_row(conn: &Connection, device_id: i64, reading: &Reading) -> Result<Table> {
    let v = &reading.values;
    let table = if reading.sensor_id.is_some() {
        SENSOR_READINGS
    } else {
        READINGS
    };
    let mut values: Vec<&dyn ToSql> = vec![&reading.ts, &device_id, &reading.channel];
    if let Some(id) = &reading.sensor_id {
        values.push(id);
    }
    values.extend([
        &v.temperature as &dyn ToSql,
        &v.humidity,
        &v.illuminance,
        &v.pressure,
        &v.co2,
        &v.voc,
    ]);
    let marks: Vec<String> = (1..=values.len()).map(|i| format!("?{i}")).collect();
    let Table { name, key, .. } = table;
    conn.prepare_cached(&format!(
        "INSERT OR REPLACE INTO {name} (ts, device_id, {key}, temperature, humidity, illuminance, pressure, co2, voc)
         VALUES ({})",
        marks.join(", ")
    ))?
    .execute(params_from_iter(values))?;
    Ok(table)
}

fn bound_str(b: Bound) -> &'static str {
    match b {
        Bound::Low => "low",
        Bound::High => "high",
    }
}

fn kind_str(k: AlertKind) -> &'static str {
    match k {
        AlertKind::Triggered => "triggered",
        AlertKind::Recovered => "recovered",
    }
}

/// Open a read-only connection to an existing database.
pub fn open_reader(path: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(conn)
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct AlertLogEntry {
    pub ts: i64,
    pub metric: String,
    pub channel: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sensor_id: Option<String>,
    pub bound: String,
    pub kind: String,
    pub value: f64,
    pub threshold: f64,
}

pub fn alert_log(conn: &Connection, limit: usize) -> Result<Vec<AlertLogEntry>> {
    let mut stmt = conn.prepare_cached(
        "SELECT ts, metric, channel, sensor_id, bound, kind, value, threshold FROM alert_log ORDER BY ts DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![limit as i64], |r| {
        Ok(AlertLogEntry {
            ts: r.get(0)?,
            metric: r.get(1)?,
            channel: r.get(2)?,
            sensor_id: r.get(3)?,
            bound: r.get(4)?,
            kind: r.get(5)?,
            value: r.get(6)?,
            threshold: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn marks(conn: &Connection, from: i64, to: i64) -> Result<Vec<i64>> {
    let mut stmt =
        conn.prepare_cached("SELECT ts FROM marks WHERE ts >= ?1 AND ts < ?2 ORDER BY ts")?;
    let rows = stmt.query_map(params![from, to], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Number of reading rows in `[from, to)`, in both tables.
pub fn count(conn: &Connection, from: i64, to: i64) -> Result<u64> {
    let mut n = 0;
    for table in TABLES {
        n += conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM {} WHERE ts >= ?1 AND ts < ?2",
                table.name
            ),
            params![from, to],
            |r| r.get::<_, i64>(0),
        )?;
    }
    Ok(n as u64)
}

/// Timestamp of the oldest reading.
pub fn first_ts(conn: &Connection) -> Result<Option<i64>> {
    Ok(conn
        .query_row("SELECT MIN(ts) FROM readings", [], |r| {
            r.get::<_, Option<i64>>(0)
        })
        .optional()?
        .flatten())
}

/// Oldest and newest reading (Unix ms).
pub fn data_range(conn: &Connection) -> Result<Option<(i64, i64)>> {
    // Two subqueries: SQLite answers each MIN or MAX from the index, but
    // scans the whole table for both in one.
    let (first, last): (Option<i64>, Option<i64>) = conn.query_row(
        "SELECT (SELECT MIN(ts) FROM readings), (SELECT MAX(ts) FROM readings)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(first.zip(last))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Values;

    pub(crate) fn reading(ts: i64, t: f64) -> Reading {
        Reading {
            ts,
            device: "SN1".into(),
            channel: 0,
            sensor_id: None,
            values: Values {
                temperature: Some(t),
                humidity: Some(40.0),
                illuminance: None,
                pressure: Some(100_000.0),
                co2: None,
                voc: None,
            },
            altitude: None,
        }
    }

    #[test]
    fn insert_and_count() -> Result<()> {
        let mut s = Store::open_in_memory()?;
        for i in 0..10 {
            s.insert(&reading(i * 1000, 20.0 + i as f64))?;
        }
        assert_eq!(count(s.conn(), 0, 10_000)?, 10);
        assert_eq!(count(s.conn(), 5_000, 10_000)?, 5);
        assert_eq!(first_ts(s.conn())?, Some(0));
        assert!(data_range(s.conn())?.is_some_and(|(a, b)| a == 0 && b >= a));
        Ok(())
    }

    #[test]
    fn a_further_sensor_is_stored_and_summarized_in_its_own_table() -> Result<()> {
        let mut s = Store::open_in_memory()?;
        let further = Reading {
            sensor_id: Some("sht20-40".into()),
            ..reading(1000, 19.0)
        };
        s.insert(&reading(1000, 21.0))?;
        s.insert(&further)?;
        s.insert_many(&[Reading {
            ts: 2000,
            ..further
        }])?;
        let rows = |table: &str| -> rusqlite::Result<i64> {
            s.conn()
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        };
        assert_eq!((rows("readings")?, rows("sensor_readings")?), (1, 2));
        let summary = |table: &str| -> rusqlite::Result<(i64, f64)> {
            s.conn().query_row(
                &format!("SELECT temperature_n, temperature_sum FROM {table}_hourly"),
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        };
        assert_eq!(summary("readings")?, (1, 21.0));
        assert_eq!(summary("sensor_readings")?, (2, 38.0));
        let h = history(
            s.conn(),
            &HistoryQuery {
                from: 0,
                to: 30 * 24 * hourly::HOUR,
                max_points: 1000,
                sample_interval_ms: 1000,
            },
        )?;
        assert_eq!(h.bucket_ms, hourly::HOUR);
        assert_eq!(h.channels, vec![0, 0]);
        assert_eq!(h.sensor_ids, vec![None, Some("sht20-40".to_string())]);
        let avg = |sensor_id| {
            h.series(crate::model::Metric::Temperature, 0, sensor_id)
                .map(|s| s.avg.clone())
        };
        assert_eq!(avg(None), Some(vec![Some(21.0)]));
        assert_eq!(avg(Some("sht20-40")), Some(vec![Some(19.0)]));
        Ok(())
    }

    #[test]
    fn empty_reading_is_skipped() -> Result<()> {
        let mut s = Store::open_in_memory()?;
        let mut r = reading(0, 1.0);
        r.values = Values::default();
        s.insert(&r)?;
        assert_eq!(count(s.conn(), 0, 1)?, 0);
        Ok(())
    }

    #[test]
    fn device_revision_upsert() -> Result<()> {
        let mut s = Store::open_in_memory()?;
        let a = s.device_id("SN1", Some("R2"))?;
        let b = s.device_id("SN1", None)?;
        let c = s.device_id("SN2", None)?;
        assert_eq!(a, b);
        assert_ne!(a, c);
        Ok(())
    }

    #[test]
    fn marks_are_kept_once_and_expire() -> Result<()> {
        let mut s = Store::open_in_memory()?;
        for ts in [1_000, 2_000, 2_000, 3_000] {
            s.add_mark(ts)?;
        }
        assert_eq!(marks(s.conn(), 0, 3_000)?, [1_000, 2_000]);
        s.purge_older_than(2_000)?;
        assert_eq!(marks(s.conn(), 0, i64::MAX)?, [2_000, 3_000]);
        Ok(())
    }

    #[test]
    fn alert_log_roundtrip() -> Result<()> {
        let mut s = Store::open_in_memory()?;
        s.log_alert(&AlertEvent {
            ts: 5,
            metric: crate::model::Metric::Temperature,
            channel: 1,
            sensor_id: None,
            bound: Bound::High,
            kind: AlertKind::Triggered,
            value: 30.0,
            threshold: 28.0,
            notify: true,
        })?;
        let log = alert_log(s.conn(), 10)?;
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].metric, "temperature");
        assert_eq!(log[0].bound, "high");
        assert_eq!(log[0].channel, 1);
        Ok(())
    }

    #[test]
    fn a_damaged_database_is_moved_aside() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("tower-bridge.db");
        std::fs::write(
            &path,
            b"this is not a database, just text that is long enough",
        )?;
        let (mut store, aside) = Store::open_or_replace(&path)?;
        store.insert(&reading(1000, 21.0))?;
        let Some(aside) = aside else {
            panic!("not moved aside");
        };
        assert!(aside.to_string_lossy().contains(".corrupt-"));
        assert!(std::fs::read(&aside)?.starts_with(b"this is not"));
        // A good database is just opened.
        drop(store);
        let (_, aside) = Store::open_or_replace(&path)?;
        assert!(aside.is_none());
        Ok(())
    }
}
