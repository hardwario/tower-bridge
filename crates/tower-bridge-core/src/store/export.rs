//! CSV export, streamed row by row.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use chrono::{Local, TimeZone};
use rusqlite::{Connection, params};

use super::{Result, StoreError};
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

/// Write readings in `[from, to)` as CSV, one row per cycle and I2C channel,
/// and one per cycle and further sensor on a channel; the last two columns
/// name the further sensor (empty for a channel's own row) and the modules
/// that measured the row's values.
/// `progress(done, total)` is called every 10 000 rows and may return
/// `false` to cancel. The `timestamp` column is local time with its UTC
/// offset, so the hour that repeats when the clocks go back can be told
/// apart; `unix_ms` is the same instant for programs.
pub fn write_csv<W: Write>(
    conn: &Connection,
    from: i64,
    to: i64,
    opts: CsvOptions,
    out: W,
    progress: impl FnMut(u64, u64) -> bool,
) -> Result<u64> {
    write_csv_in(&Local, conn, from, to, opts, out, progress)
}

/// [`write_csv`] with the local time of `zone`.
pub(crate) fn write_csv_in<W: Write, Tz: TimeZone>(
    zone: &Tz,
    conn: &Connection,
    from: i64,
    to: i64,
    opts: CsvOptions,
    mut out: W,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<u64>
where
    Tz::Offset: std::fmt::Display,
{
    let total = super::count(conn, from, to)?;
    let temp_col = if opts.fahrenheit {
        "temperature_f"
    } else {
        "temperature_c"
    };
    writeln!(
        out,
        "timestamp,unix_ms,device,channel,{temp_col},humidity_pct,illuminance_lx,pressure_hpa,altitude_m,co2_ppm,voc_ppb,sensor,source"
    )?;
    let names = super::SourceNames::load(conn, from, to)?;
    let mut stmt = conn.prepare(super::EXPORT_ROWS)?;
    let mut rows = stmt.query(params![from, to])?;
    let mut n = 0u64;
    while let Some(r) = rows.next()? {
        let ts: i64 = r.get(0)?;
        let serial: String = r.get(1)?;
        let t: Option<f64> = r.get(2)?;
        let h: Option<f64> = r.get(3)?;
        let l: Option<f64> = r.get(4)?;
        let p: Option<f64> = r.get(5)?;
        let channel: u8 = r.get(6)?;
        let co2: Option<f64> = r.get(7)?;
        let voc: Option<f64> = r.get(8)?;
        let sensor: String = r.get(9)?;
        let source = names.of(ts, channel, &sensor);
        let stamp = zone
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
            "{stamp},{ts},{serial},{channel},{},{},{},{},{},{},{},{sensor},{}",
            fmt(t, 2),
            fmt(h, 1),
            fmt(l, 1),
            fmt(p.map(|p| p / 100.0), 2),
            fmt(p.map(|p| altitude(p, opts.sea_level_pa)), 1),
            fmt(co2, 0),
            fmt(voc, 0),
            csv_field(&source),
        )?;
        n += 1;
        if n.is_multiple_of(10_000) && !progress(n, total) {
            return Err(StoreError::Cancelled);
        }
    }
    out.flush()?;
    progress(n, total);
    Ok(n)
}

/// Quote a field that holds a comma or a quote.
fn csv_field(s: &str) -> String {
    if s.contains([',', '"']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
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
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    let result = File::create(&part).map_err(StoreError::from).and_then(|f| {
        write_csv(
            conn,
            from,
            to,
            opts,
            BufWriter::with_capacity(64 * 1024, f),
            progress,
        )
    });
    match result {
        Ok(n) => {
            std::fs::rename(&part, path)?;
            Ok(n)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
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
        assert_eq!(n, 1);
        let text = String::from_utf8(buf).map_err(std::io::Error::other)?;
        let mut lines = text.lines();
        assert_eq!(
            lines.next(),
            Some(
                "timestamp,unix_ms,device,channel,temperature_c,humidity_pct,illuminance_lx,pressure_hpa,altitude_m,co2_ppm,voc_ppb,sensor,source"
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
        assert_eq!(&row[11..], ["", ""], "no further sensor, no source logged");
        Ok(())
    }

    /// GitHub issue #2: the export names the module of every row.
    #[test]
    fn further_sensors_have_rows_naming_their_module() -> Result<()> {
        use crate::model::{Metric, ModuleKind, SensorSource};
        let source = |metric, module, id: &str, primary| SensorSource {
            metric,
            channel: 0,
            module,
            sensor: "X".into(),
            address: 0,
            id: id.into(),
            primary,
        };
        let mut s = Store::open_in_memory()?;
        s.log_sources(
            1000,
            &[
                source(
                    Metric::Temperature,
                    ModuleKind::ClimateModuleR2,
                    "sht30-45",
                    true,
                ),
                source(
                    Metric::Temperature,
                    ModuleKind::HumidityTag,
                    "sht20-40",
                    false,
                ),
                source(Metric::Co2, ModuleKind::Co2Module, "lp8-4d", true),
            ],
        )?;
        let mut tag = reading(2000, 5.0);
        tag.sensor = Some("sht20-40".into());
        s.insert_many(&[tag, reading(2000, 21.0), reading(500, 20.0)])?;
        let mut buf = Vec::new();
        let opts = CsvOptions {
            fahrenheit: false,
            sea_level_pa: 101_325.0,
        };
        assert_eq!(
            write_csv(s.conn(), 0, i64::MAX, opts, &mut buf, |_, _| true)?,
            3
        );
        let text = String::from_utf8(buf).map_err(std::io::Error::other)?;
        let tails: Vec<String> = text
            .lines()
            .skip(1)
            .map(|l| {
                let f: Vec<&str> = l.splitn(12, ',').collect();
                format!("{} {} {}", f[1], f[4], f[11])
            })
            .collect();
        assert_eq!(
            tails,
            vec![
                "500 20.00 ,".to_string(),
                "2000 21.00 ,\"Climate Module R2, CO2 Module\"".to_string(),
                "2000 5.00 sht20-40,Humidity Tag".to_string(),
            ]
        );
        Ok(())
    }

    /// The hour that repeats when the clocks go back: the timestamps read the
    /// same and only the UTC offset (and the Unix time) tell the rows apart.
    #[test]
    fn the_repeated_hour_differs_by_offset_and_unix_ms() -> Result<()> {
        use crate::store::tests::{AFTER, AutumnZone, BEFORE};
        let mut s = Store::open_in_memory()?;
        s.insert_many(&[reading(BEFORE, 20.0), reading(AFTER, 21.0)])?;
        let mut buf = Vec::new();
        let opts = CsvOptions {
            fahrenheit: false,
            sea_level_pa: 101_325.0,
        };
        let n = write_csv_in(
            &AutumnZone,
            s.conn(),
            0,
            i64::MAX,
            opts,
            &mut buf,
            |_, _| true,
        )?;
        assert_eq!(n, 2);
        let text = String::from_utf8(buf).map_err(std::io::Error::other)?;
        let rows: Vec<(&str, &str)> = text
            .lines()
            .skip(1)
            .filter_map(|l| l.split_once(','))
            .filter_map(|(stamp, rest)| Some((stamp, rest.split(',').next()?)))
            .collect();
        assert_eq!(
            rows,
            [
                ("2026-10-25T02:30:00+02:00", "1792888200000"),
                ("2026-10-25T02:30:00+01:00", "1792891800000"),
            ]
        );
        assert_eq!(rows[0].0[..19], rows[1].0[..19], "the same clock reading");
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
