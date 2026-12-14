//! Hourly summary of the readings, for charts of long spans.
//!
//! A year at a 20 s interval is 1.6 million rows per channel; a chart of it
//! needs only about a thousand points. `readings_hourly` keeps, per hour and
//! channel, the sum, count, min and max of every metric, so buckets of an hour
//! or more read a few thousand rows instead. Sum and count rather than the
//! average, so several hours merge into an exact average.
//!
//! The summary of an hour is computed again from its readings whenever a
//! reading of that hour is written or removed, so it never drifts (a replaced
//! reading included). An hour holds at most 1800 readings per channel.

use std::collections::BTreeSet;

use rusqlite::{Connection, params};

use super::{READINGS, Result, Table};

pub const HOUR: i64 = 3_600_000;

/// The start of the hour `ts` falls in.
pub fn hour_of(ts: i64) -> i64 {
    ts.div_euclid(HOUR) * HOUR
}

/// Compute the summary of one hour of one channel again from its readings.
pub fn refresh(conn: &Connection, table: Table, hour: i64, channel: u8) -> Result<()> {
    let Table { name, key, .. } = table;
    conn.prepare_cached(&format!(
        "DELETE FROM {name}_hourly WHERE hour = ?1 AND channel = ?2"
    ))?
    .execute(params![hour, channel])?;
    // No readings left: no row, rather than one of nulls.
    conn.prepare_cached(&format!(
        "INSERT INTO {name}_hourly
         SELECT ?1, {key},
                SUM(temperature), COUNT(temperature), MIN(temperature), MAX(temperature),
                SUM(humidity), COUNT(humidity), MIN(humidity), MAX(humidity),
                SUM(illuminance), COUNT(illuminance), MIN(illuminance), MAX(illuminance),
                SUM(pressure), COUNT(pressure), MIN(pressure), MAX(pressure),
                SUM(co2), COUNT(co2), MIN(co2), MAX(co2),
                SUM(voc), COUNT(voc), MIN(voc), MAX(voc)
         FROM {name} WHERE ts >= ?1 AND ts < ?1 + 3600000 AND channel = ?2
         GROUP BY {key}"
    ))?
    .execute(params![hour, channel])?;
    if table == READINGS {
        // The channels' eCO2 in a table of its own (see schema.rs, migration
        // 5); a row only for an hour that has eCO2. Further sensors have none.
        conn.prepare_cached("DELETE FROM readings_hourly_eco2 WHERE hour = ?1 AND channel = ?2")?
            .execute(params![hour, channel])?;
        conn.prepare_cached(
            "INSERT INTO readings_hourly_eco2
             SELECT ?1, channel, SUM(eco2), COUNT(eco2), MIN(eco2), MAX(eco2)
             FROM readings WHERE ts >= ?1 AND ts < ?1 + 3600000 AND channel = ?2
             GROUP BY channel HAVING COUNT(eco2) > 0",
        )?
        .execute(params![hour, channel])?;
    }
    Ok(())
}

/// Refresh every hour and channel in `hours` (after a batch of inserts).
pub fn refresh_all(conn: &Connection, hours: &BTreeSet<(Table, i64, u8)>) -> Result<()> {
    for &(table, hour, channel) in hours {
        refresh(conn, table, hour, channel)?;
    }
    Ok(())
}

/// Follow a retention purge: drop the hours before `cutoff_ms` and refresh
/// the hour it falls in, which lost the readings before it.
pub fn purge_older_than(conn: &Connection, table: Table, cutoff_ms: i64) -> Result<()> {
    let name = table.name;
    let hour = hour_of(cutoff_ms);
    conn.execute(
        &format!("DELETE FROM {name}_hourly WHERE hour < ?1"),
        params![hour],
    )?;
    if table == READINGS {
        conn.execute(
            "DELETE FROM readings_hourly_eco2 WHERE hour < ?1",
            params![hour],
        )?;
    }
    let channels: Vec<u8> = conn
        .prepare(&format!(
            "SELECT DISTINCT channel FROM {name}_hourly WHERE hour = ?1"
        ))?
        .query_map(params![hour], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for channel in channels {
        refresh(conn, table, hour, channel)?;
    }
    Ok(())
}

/// Summarize the hours recorded without the summary: an older build (from
/// before the table) that wrote to the same database writes readings only.
/// The newest summarized hour onward is computed again, which is an hour
/// or two after a normal stop.
pub fn catch_up(conn: &Connection, table: Table) -> Result<()> {
    let name = table.name;
    let newest: Option<i64> =
        conn.query_row(&format!("SELECT MAX(ts) FROM {name}"), [], |r| r.get(0))?;
    let Some(newest) = newest else {
        return Ok(());
    };
    let summarized: Option<i64> =
        conn.query_row(&format!("SELECT MAX(hour) FROM {name}_hourly"), [], |r| {
            r.get(0)
        })?;
    let from = match summarized {
        Some(hour) => hour,
        None => conn.query_row(&format!("SELECT MIN(ts) FROM {name}"), [], |r| {
            r.get::<_, i64>(0)
        })?,
    };
    if summarized.is_some_and(|hour| hour >= hour_of(newest)) {
        // Only the newest hour can be behind: refresh it, it is cheap.
        let channels: Vec<u8> = conn
            .prepare(&format!(
                "SELECT DISTINCT channel FROM {name} WHERE ts >= ?1"
            ))?
            .query_map(params![hour_of(newest)], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for channel in channels {
            refresh(conn, table, hour_of(newest), channel)?;
        }
        return Ok(());
    }
    let hours: BTreeSet<(Table, i64, u8)> = conn
        .prepare(&format!(
            "SELECT DISTINCT (ts / 3600000) * 3600000, channel FROM {name} WHERE ts >= ?1"
        ))?
        .query_map(params![hour_of(from)], |r| {
            Ok((table, r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    refresh_all(conn, &hours)
}
