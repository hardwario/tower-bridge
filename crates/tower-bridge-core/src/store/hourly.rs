//! Hourly summary of the readings, for charts of long spans.
//!
//! A year at a 20 s interval is 1.6 million rows per channel; a chart of it
//! needs only about a thousand points. `readings_hourly` keeps, per hour and
//! channel, the sum, count, min and max of every metric, so buckets of an hour
//! or more read a few thousand rows instead. Sum and count rather than the
//! average, so several hours merge into an exact average.
//! `sensor_readings_hourly` does the same for the further sensors of a
//! channel (`sensor_readings`), per hour, channel and sensor.
//!
//! eCO2 has a summary table of its own, `readings_hourly_eco2`. Builds up to
//! 1.1.1 fill `readings_hourly` with an `INSERT ... SELECT` that names no
//! columns, both when they store a reading and when they open the database,
//! so one more column there would leave them without history. Only a
//! channel's own readings carry eCO2 (one VOC Tag fits on a channel), so the
//! further sensors need no such table.
//!
//! The summary of an hour is computed again from its readings whenever a
//! reading of that hour is written or removed, so it never drifts (a replaced
//! reading included). An hour holds at most 1800 readings per channel.

use std::collections::BTreeSet;

use rusqlite::{Connection, params};

use super::Result;

pub const HOUR: i64 = 3_600_000;

/// The start of the hour `ts` falls in.
pub fn hour_of(ts: i64) -> i64 {
    ts.div_euclid(HOUR) * HOUR
}

/// The summary columns of the readings in a `WHERE`, in the tables' order.
const SUMMARY: &str = "SUM(temperature), COUNT(temperature), MIN(temperature), MAX(temperature),
        SUM(humidity), COUNT(humidity), MIN(humidity), MAX(humidity),
        SUM(illuminance), COUNT(illuminance), MIN(illuminance), MAX(illuminance),
        SUM(pressure), COUNT(pressure), MIN(pressure), MAX(pressure),
        SUM(co2), COUNT(co2), MIN(co2), MAX(co2),
        SUM(voc), COUNT(voc), MIN(voc), MAX(voc)";

/// An hour of one series: of a channel (`sensor` `None`) or of one of its
/// further sensors.
pub type HourKey = (i64, u8, Option<String>);

/// Compute the summary of one hour of one channel, or of one further sensor
/// on it, again from its readings.
pub fn refresh(conn: &Connection, hour: i64, channel: u8, sensor: Option<&str>) -> Result<()> {
    match sensor {
        None => {
            conn.prepare_cached("DELETE FROM readings_hourly WHERE hour = ?1 AND channel = ?2")?
                .execute(params![hour, channel])?;
            // No readings left: no row, rather than one of nulls.
            conn.prepare_cached(&format!(
                "INSERT INTO readings_hourly
                 SELECT ?1, channel, {SUMMARY}
                 FROM readings WHERE ts >= ?1 AND ts < ?1 + 3600000 AND channel = ?2
                 GROUP BY channel"
            ))?
            .execute(params![hour, channel])?;
            conn.prepare_cached(
                "DELETE FROM readings_hourly_eco2 WHERE hour = ?1 AND channel = ?2",
            )?
            .execute(params![hour, channel])?;
            // Only an hour with eCO2 gets a row: most channels never have one.
            conn.prepare_cached(
                "INSERT INTO readings_hourly_eco2 (hour, channel, eco2_sum, eco2_n, eco2_min, eco2_max)
                 SELECT ?1, channel, SUM(eco2), COUNT(eco2), MIN(eco2), MAX(eco2)
                 FROM readings
                 WHERE ts >= ?1 AND ts < ?1 + 3600000 AND channel = ?2 AND eco2 IS NOT NULL
                 GROUP BY channel",
            )?
            .execute(params![hour, channel])?;
        }
        Some(sensor) => {
            conn.prepare_cached(
                "DELETE FROM sensor_readings_hourly WHERE hour = ?1 AND channel = ?2 AND sensor = ?3",
            )?
            .execute(params![hour, channel, sensor])?;
            conn.prepare_cached(&format!(
                "INSERT INTO sensor_readings_hourly
                 SELECT ?1, channel, sensor, {SUMMARY}
                 FROM sensor_readings
                 WHERE ts >= ?1 AND ts < ?1 + 3600000 AND channel = ?2 AND sensor = ?3
                 GROUP BY channel, sensor"
            ))?
            .execute(params![hour, channel, sensor])?;
        }
    }
    Ok(())
}

/// Refresh every hour and series in `hours` (after a batch of inserts).
pub fn refresh_all(conn: &Connection, hours: &BTreeSet<HourKey>) -> Result<()> {
    for (hour, channel, sensor) in hours {
        refresh(conn, *hour, *channel, sensor.as_deref())?;
    }
    Ok(())
}

/// Follow a retention purge: drop the hours before `cutoff_ms` and refresh
/// the hour it falls in, which lost the readings before it.
pub fn purge_older_than(conn: &Connection, cutoff_ms: i64) -> Result<()> {
    let hour = hour_of(cutoff_ms);
    conn.execute("DELETE FROM readings_hourly WHERE hour < ?1", params![hour])?;
    conn.execute(
        "DELETE FROM readings_hourly_eco2 WHERE hour < ?1",
        params![hour],
    )?;
    conn.execute(
        "DELETE FROM sensor_readings_hourly WHERE hour < ?1",
        params![hour],
    )?;
    let mut series: Vec<(u8, Option<String>)> = conn
        .prepare("SELECT channel FROM readings_hourly WHERE hour = ?1")?
        .query_map(params![hour], |r| Ok((r.get(0)?, None)))?
        .collect::<rusqlite::Result<_>>()?;
    series.extend(
        conn.prepare("SELECT channel, sensor FROM sensor_readings_hourly WHERE hour = ?1")?
            .query_map(params![hour], |r| Ok((r.get(0)?, Some(r.get(1)?))))?
            .collect::<rusqlite::Result<Vec<_>>>()?,
    );
    for (channel, sensor) in series {
        refresh(conn, hour, channel, sensor.as_deref())?;
    }
    Ok(())
}

/// Summarize the hours recorded without the summary: an older build (from
/// before the table) that wrote to the same database writes readings only.
/// The newest summarized hour onward is computed again, which is an hour
/// or two after a normal stop. Further sensors are written only by builds
/// that keep their summary.
pub fn catch_up(conn: &Connection) -> Result<()> {
    let newest: Option<i64> = conn.query_row("SELECT MAX(ts) FROM readings", [], |r| r.get(0))?;
    let Some(newest) = newest else {
        return Ok(());
    };
    let summarized: Option<i64> =
        conn.query_row("SELECT MAX(hour) FROM readings_hourly", [], |r| r.get(0))?;
    let from = match summarized {
        Some(hour) => hour,
        None => conn.query_row("SELECT MIN(ts) FROM readings", [], |r| r.get::<_, i64>(0))?,
    };
    if summarized.is_some_and(|hour| hour >= hour_of(newest)) {
        // Only the newest hour can be behind: refresh it, it is cheap.
        let channels: Vec<u8> = conn
            .prepare("SELECT DISTINCT channel FROM readings WHERE ts >= ?1")?
            .query_map(params![hour_of(newest)], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for channel in channels {
            refresh(conn, hour_of(newest), channel, None)?;
        }
        return Ok(());
    }
    let hours: BTreeSet<HourKey> = conn
        .prepare("SELECT DISTINCT (ts / 3600000) * 3600000, channel FROM readings WHERE ts >= ?1")?
        .query_map(params![hour_of(from)], |r| Ok((r.get(0)?, r.get(1)?, None)))?
        .collect::<rusqlite::Result<_>>()?;
    refresh_all(conn, &hours)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use crate::store::tests::reading;

    /// A row of `readings_hourly_eco2`: hour, sum, count, min, max.
    type Eco2Hour = (i64, f64, i64, f64, f64);

    fn eco2_hours(conn: &Connection) -> Result<Vec<Eco2Hour>> {
        Ok(conn
            .prepare(
                "SELECT hour, eco2_sum, eco2_n, eco2_min, eco2_max
                 FROM readings_hourly_eco2 ORDER BY hour",
            )?
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    #[test]
    fn eco2_has_an_hourly_summary_of_its_own() -> Result<()> {
        let mut s = Store::open_in_memory()?;
        // Hour 1 with eCO2 in two of its three readings, hour 2 without.
        for (ts, eco2) in [
            (HOUR + 1000, Some(500.0)),
            (HOUR + 2000, Some(700.0)),
            (HOUR + 3000, None),
            (2 * HOUR + 1000, None),
        ] {
            let mut r = reading(ts, 20.0);
            r.values.eco2 = eco2;
            s.insert(&r)?;
        }
        assert_eq!(eco2_hours(s.conn())?, vec![(HOUR, 1200.0, 2, 500.0, 700.0)]);
        // A replaced reading is summarized again.
        let mut r = reading(HOUR + 2000, 20.0);
        r.values.eco2 = Some(900.0);
        s.insert(&r)?;
        assert_eq!(eco2_hours(s.conn())?, vec![(HOUR, 1400.0, 2, 500.0, 900.0)]);
        // The other summary is as it was: one row an hour, eCO2 or not.
        let hours: i64 = s
            .conn()
            .query_row("SELECT COUNT(*) FROM readings_hourly", [], |r| r.get(0))?;
        assert_eq!(hours, 2);
        // Retention drops the summary with its hour.
        s.purge_older_than(2 * HOUR)?;
        assert_eq!(eco2_hours(s.conn())?, vec![]);
        Ok(())
    }
}
