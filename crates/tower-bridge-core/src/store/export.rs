//! CSV export, streamed row by row.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use chrono::{Local, TimeZone};
use rusqlite::{Connection, params};

use super::{Result, StoreError, TABLES, Table};
use crate::model::{altitude, celsius_to_fahrenheit};

#[derive(Clone, Copy, Debug)]
pub struct CsvOptions {
    pub fahrenheit: bool,
    /// Sea-level reference for the derived altitude column.
    pub sea_level_pa: f64,
}

fn fmt(v: Option<f64>, decimals: usize) -> String {
    v.map(|x| format!("{x:.decimals$}")).unwrap_or_default()
}

/// Write readings in `[from, to)` as CSV: the channels' rows, then the further sensors'.
/// `progress(done, total)` is called every 10 000 rows and may return
/// `false` to cancel.
pub fn write_csv<W: Write>(
    conn: &Connection,
    from: i64,
    to: i64,
    opts: CsvOptions,
    mut out: W,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<u64> {
    let total = super::count(conn, from, to)?;
    let temp_col = if opts.fahrenheit {
        "temperature_f"
    } else {
        "temperature_c"
    };
    writeln!(
        out,
        "timestamp,unix_ms,device,channel,{temp_col},humidity_pct,illuminance_lx,pressure_hpa,altitude_m,co2_ppm,voc_ppb,eco2_ppm,sensor_id"
    )?;
    let mut n = 0u64;
    for Table {
        name,
        key,
        sensor_id,
    } in TABLES
    {
        let mut stmt = conn.prepare(&format!(
        "SELECT r.ts, d.serial, r.temperature, r.humidity, r.illuminance, r.pressure, r.channel, r.co2, r.voc, r.eco2, {sensor_id}
         FROM {name} r JOIN devices d ON d.id = r.device_id
         WHERE r.ts >= ?1 AND r.ts < ?2 ORDER BY r.ts, {key}"
    ))?;
        let mut rows = stmt.query(params![from, to])?;
        while let Some(r) = rows.next()? {
            let ts: i64 = r.get(0)?;
            let serial: String = r.get(1)?;
            let t: Option<f64> = r.get(2)?;
            let h: Option<f64> = r.get(3)?;
            let l: Option<f64> = r.get(4)?;
            let p: Option<f64> = r.get(5)?;
            let channel: i64 = r.get(6)?;
            let co2: Option<f64> = r.get(7)?;
            let voc: Option<f64> = r.get(8)?;
            let eco2: Option<f64> = r.get(9)?;
            let sensor_id: Option<String> = r.get(10)?;
            let stamp = Local
                .timestamp_millis_opt(ts)
                .single()
                .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, false))
                .unwrap_or_default();
            let t = if opts.fahrenheit {
                t.map(celsius_to_fahrenheit)
            } else {
                t
            };
            writeln!(
                out,
                "{stamp},{ts},{serial},{channel},{},{},{},{},{},{},{},{},{}",
                fmt(t, 2),
                fmt(h, 1),
                fmt(l, 1),
                fmt(p.map(|p| p / 100.0), 2),
                fmt(p.map(|p| altitude(p, opts.sea_level_pa)), 1),
                fmt(co2, 0),
                fmt(voc, 0),
                fmt(eco2, 0),
                sensor_id.unwrap_or_default(),
            )?;
            n += 1;
            if n.is_multiple_of(10_000) && !progress(n, total) {
                return Err(StoreError::Cancelled);
            }
        }
    }
    out.flush()?;
    progress(n, total);
    Ok(n)
}

/// Read the rows of a CSV in the layout of `write_csv`; also says whether
/// its temperature is in °F.
#[cfg(feature = "xlsx")]
pub fn csv_rows(
    mut r: impl std::io::BufRead,
) -> Result<(bool, impl Iterator<Item = Result<super::ExportRow>>)> {
    let mut header = String::new();
    r.read_line(&mut header)?;
    let fahrenheit = header.split(',').nth(4) == Some("temperature_f");
    let rows = r.lines().map(|line| {
        let line = line?;
        let invalid = || {
            let row: String = line.chars().take(100).collect();
            StoreError::Export(format!("unexpected CSV row: {row}"))
        };
        let f: Vec<&str> = line.split(',').collect();
        // 11 fields from TOWER Bridge before eCO2 and the further sensors.
        let n = match f.len() {
            11 => 7,
            13 => 8,
            _ => return Err(invalid()),
        };
        let mut values = [None; 8];
        for (v, s) in values.iter_mut().zip(&f[4..4 + n]) {
            if !s.is_empty() {
                *v = Some(s.parse().map_err(|_| invalid())?);
            }
        }
        Ok(super::ExportRow {
            ts: f[1].parse().map_err(|_| invalid())?,
            device: f[2].to_string(),
            channel: f[3].parse().map_err(|_| invalid())?,
            values,
            sensor_id: f.get(12).filter(|s| !s.is_empty()).map(|s| s.to_string()),
        })
    });
    Ok((fahrenheit, rows))
}

/// Export into `path` atomically: write `<path>.part`, then rename.
pub fn export_to_file(
    conn: &Connection,
    path: &Path,
    from: i64,
    to: i64,
    opts: CsvOptions,
    progress: impl FnMut(u64, u64) -> bool,
) -> Result<u64> {
    write_atomically(path, |f| {
        write_csv(
            conn,
            from,
            to,
            opts,
            BufWriter::with_capacity(64 * 1024, f),
            progress,
        )
    })
}

/// Write `path` through `<path>.part`: renamed when `write` succeeds, removed when it fails.
pub fn write_atomically<T, E: From<std::io::Error>>(
    path: &Path,
    write: impl FnOnce(File) -> std::result::Result<T, E>,
) -> std::result::Result<T, E> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    let result = File::create(&part)
        .map_err(E::from)
        .and_then(write)
        // Fails on Windows while another program has the old file open.
        .and_then(|v| Ok(std::fs::rename(&part, path).map(|()| v)?));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use crate::store::tests::reading;

    #[test]
    fn csv_layout() -> Result<()> {
        let mut s = Store::open_in_memory()?;
        s.insert(&reading(1_700_000_000_000, 21.456))?;
        s.insert(&crate::model::Reading {
            sensor_id: Some("sht20-40".into()),
            ..reading(1_600_000_000_000, 19.0)
        })?;
        let mut buf = Vec::new();
        let n = write_csv(
            s.conn(),
            0,
            i64::MAX,
            CsvOptions {
                fahrenheit: false,
                sea_level_pa: 101_325.0,
            },
            &mut buf,
            |_, _| true,
        )?;
        assert_eq!(n, 2);
        let text = String::from_utf8(buf).map_err(std::io::Error::other)?;
        let mut lines = text.lines();
        assert_eq!(
            lines.next(),
            Some(
                "timestamp,unix_ms,device,channel,temperature_c,humidity_pct,illuminance_lx,pressure_hpa,altitude_m,co2_ppm,voc_ppb,eco2_ppm,sensor_id"
            )
        );
        let row: Vec<&str> = lines.next().unwrap_or_default().split(',').collect();
        assert_eq!(row[1], "1700000000000");
        assert_eq!(row[2], "SN1");
        assert_eq!(row[3], "0");
        assert_eq!(row[4], "21.46");
        assert_eq!(row[5], "40.0");
        assert_eq!(row[6], "");
        assert_eq!(row[7], "1000.00");
        assert_eq!(row[8], "110.9");
        assert_eq!(row[11], "");
        assert_eq!(row[12], "");
        let row: Vec<&str> = lines.next().unwrap_or_default().split(',').collect();
        assert_eq!(
            (row[1], row[4], row[12]),
            ("1600000000000", "19.00", "sht20-40")
        );
        Ok(())
    }

    #[test]
    fn rows_are_ordered_by_time_then_channel() -> Result<()> {
        let mut s = Store::open_in_memory()?;
        for (ts, channel) in [(2000, 1), (1000, 1), (2000, 0), (1000, 0)] {
            let mut r = reading(ts, 20.0);
            r.channel = channel;
            s.insert(&r)?;
        }
        let mut buf = Vec::new();
        let opts = CsvOptions {
            fahrenheit: false,
            sea_level_pa: 101_325.0,
        };
        assert_eq!(
            write_csv(s.conn(), 0, i64::MAX, opts, &mut buf, |_, _| true)?,
            4
        );
        let text = String::from_utf8(buf).map_err(std::io::Error::other)?;
        let keys: Vec<(String, String)> = text
            .lines()
            .skip(1)
            .map(|l| {
                let f: Vec<&str> = l.split(',').collect();
                (f[1].to_string(), f[3].to_string())
            })
            .collect();
        let expected: Vec<(String, String)> =
            [("1000", "0"), ("1000", "1"), ("2000", "0"), ("2000", "1")]
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect();
        assert_eq!(keys, expected);
        Ok(())
    }

    #[cfg(feature = "xlsx")]
    #[test]
    fn csv_rows_read_what_write_csv_wrote() -> Result<()> {
        let mut s = Store::open_in_memory()?;
        s.insert(&reading(1000, 21.5))?;
        let mut r = reading(1000, 20.0);
        r.channel = 1;
        r.values.humidity = None;
        s.insert(&r)?;
        let mut buf = Vec::new();
        let opts = CsvOptions {
            fahrenheit: true,
            sea_level_pa: 101_325.0,
        };
        write_csv(s.conn(), 0, i64::MAX, opts, &mut buf, |_, _| true)?;
        let (fahrenheit, rows) = csv_rows(&buf[..])?;
        let rows = rows.collect::<Result<Vec<_>>>()?;
        let row = |channel, t, h| crate::store::ExportRow {
            ts: 1000,
            device: "SN1".into(),
            channel,
            values: [
                Some(t),
                h,
                None,
                Some(1000.0),
                Some(110.9),
                None,
                None,
                None,
            ],
            sensor_id: None,
        };
        assert!(fahrenheit);
        assert_eq!(rows, vec![row(0, 70.7, Some(40.0)), row(1, 68.0, None)]);
        Ok(())
    }

    #[test]
    fn file_export_is_atomic() -> Result<()> {
        let mut s = Store::open_in_memory()?;
        s.insert(&reading(1000, 20.0))?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("out.csv");
        let opts = CsvOptions {
            fahrenheit: true,
            sea_level_pa: 101_325.0,
        };
        export_to_file(s.conn(), &path, 0, i64::MAX, opts, |_, _| true)?;
        let text = std::fs::read_to_string(&path)?;
        assert!(text.contains("temperature_f"));
        assert!(text.contains(",68.00,"));
        assert!(!dir.path().join("out.csv.part").exists());
        Ok(())
    }
}
