//! Excel (XLSX) export, streamed in constant memory.

use std::path::Path;

use chrono::{DateTime, Datelike, Local, TimeZone, Timelike, Utc};
use rusqlite::{Connection, params};
use rust_xlsxwriter::{ExcelDateTime, Format, FormatBorder, Workbook, Worksheet, XlsxError};

use super::{CsvOptions, Result, StoreError, TABLES, Table};
use crate::model::{altitude, celsius_to_fahrenheit};

/// Excel allows 1 048 576 rows per sheet, one of them is the header.
const MAX_DATA_ROWS: u32 = 1_048_575;

/// Localised sheet name and column headers (with units).
#[derive(Clone, Debug)]
pub struct XlsxLabels {
    /// Excel number format of the time column, e.g. `yyyy-mm-dd hh:mm:ss`.
    pub datetime_format: String,
    pub sheet: String,
    pub time: String,
    pub time_utc: String,
    pub device: String,
    pub channel: String,
    pub temperature: String,
    pub humidity: String,
    pub illuminance: String,
    pub pressure: String,
    pub altitude: String,
    pub co2: String,
    pub voc: String,
    pub eco2: String,
    pub sensor: String,
}

fn xlsx_err(e: XlsxError) -> StoreError {
    StoreError::Export(e.to_string())
}

/// Sheet names: at most 31 characters, without `[]:*?/\`.
fn sheet_name(base: &str, index: usize) -> String {
    let clean: String = base
        .chars()
        .filter(|c| !matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\'))
        .collect();
    let clean = if clean.trim().is_empty() {
        "Data".to_string()
    } else {
        clean
    };
    let name = if index == 0 {
        clean
    } else {
        format!("{clean} {}", index + 1)
    };
    name.chars().take(31).collect()
}

struct Formats {
    header: Format,
    time: Format,
    numbers: [Format; 8],
}

fn start_sheet<'a>(
    workbook: &'a mut Workbook,
    labels: &XlsxLabels,
    index: usize,
    f: &Formats,
) -> Result<&'a mut Worksheet> {
    let sheet = workbook
        .add_worksheet_with_constant_memory()
        .map_err(xlsx_err)?;
    sheet
        .set_name(sheet_name(&labels.sheet, index))
        .map_err(xlsx_err)?;
    let headers = [
        &labels.time,
        &labels.time_utc,
        &labels.device,
        &labels.channel,
        &labels.temperature,
        &labels.humidity,
        &labels.illuminance,
        &labels.pressure,
        &labels.altitude,
        &labels.co2,
        &labels.voc,
        &labels.eco2,
        &labels.sensor,
    ];
    for (col, text) in headers.iter().enumerate() {
        sheet
            .write_string_with_format(0, col as u16, text.as_str(), &f.header)
            .map_err(xlsx_err)?;
    }
    for (col, width) in [
        20.0, 20.0, 14.0, 12.0, 18.0, 16.0, 18.0, 16.0, 18.0, 12.0, 12.0, 12.0, 14.0,
    ]
    .iter()
    .enumerate()
    {
        sheet
            .set_column_width(col as u16, *width)
            .map_err(xlsx_err)?;
    }
    sheet.set_freeze_panes(1, 0).map_err(xlsx_err)?;
    Ok(sheet)
}

fn excel_time<Tz: TimeZone>(t: &DateTime<Tz>) -> Result<ExcelDateTime> {
    let seconds = f64::from(t.second()) + f64::from(t.timestamp_subsec_millis()) / 1000.0;
    ExcelDateTime::from_ymd(t.year() as u16, t.month() as u8, t.day() as u8)
        .and_then(|d| d.and_hms(t.hour() as u16, t.minute() as u8, seconds))
        .map_err(xlsx_err)
}

/// One exported row; the values are temperature, humidity, illuminance,
/// pressure (hPa), altitude, CO2, VOC and eCO2 in the units of the export.
#[derive(Debug, PartialEq)]
pub struct ExportRow {
    pub ts: i64,
    pub device: String,
    pub channel: i64,
    pub values: [Option<f64>; 8],
    /// The sensor of a further sensor's row.
    pub sensor_id: Option<String>,
}

/// Export readings in `[from, to)` to `path`, one row per cycle and I2C
/// channel (written to `<path>.part`, renamed on success). `progress(done, total)` may return `false` to cancel.
pub fn export_xlsx_to_file(
    conn: &Connection,
    path: &Path,
    from: i64,
    to: i64,
    opts: CsvOptions,
    labels: &XlsxLabels,
    progress: impl FnMut(u64, u64) -> bool,
) -> Result<u64> {
    let total = super::count(conn, from, to)?;
    let mut stmts = Vec::new();
    for Table {
        name,
        key,
        sensor_id,
    } in TABLES
    {
        stmts.push(conn.prepare(&format!(
            "SELECT r.ts, d.serial, r.temperature, r.humidity, r.illuminance, r.pressure, r.channel, r.co2, r.voc, r.eco2, {sensor_id}
             FROM {name} r JOIN devices d ON d.id = r.device_id
             WHERE r.ts >= ?1 AND r.ts < ?2 ORDER BY r.ts, {key}"
        ))?);
    }
    let mut tables = Vec::new();
    for stmt in &mut stmts {
        tables.push(stmt.query_map(params![from, to], |r| {
            let t: Option<f64> = r.get(2)?;
            let p: Option<f64> = r.get(5)?;
            Ok(ExportRow {
                ts: r.get(0)?,
                device: r.get(1)?,
                channel: r.get(6)?,
                values: [
                    if opts.fahrenheit {
                        t.map(celsius_to_fahrenheit)
                    } else {
                        t
                    },
                    r.get(3)?,
                    r.get(4)?,
                    p.map(|p| p / 100.0),
                    p.map(|p| altitude(p, opts.sea_level_pa)),
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ],
                sensor_id: r.get(10)?,
            })
        })?);
    }
    write_xlsx(
        path,
        tables
            .into_iter()
            .flatten()
            .map(|r| r.map_err(StoreError::from)),
        total,
        labels,
        progress,
    )
}

/// Write `rows` to `path` (through `<path>.part`); `total` only feeds `progress`.
pub fn write_xlsx(
    path: &Path,
    rows: impl Iterator<Item = Result<ExportRow>>,
    total: u64,
    labels: &XlsxLabels,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<u64> {
    let formats = Formats {
        header: Format::new()
            .set_bold()
            .set_border_bottom(FormatBorder::Thin),
        time: Format::new().set_num_format(&labels.datetime_format),
        numbers: [
            Format::new().set_num_format("0.00"),
            Format::new().set_num_format("0.0"),
            Format::new().set_num_format("0.0"),
            Format::new().set_num_format("0.00"),
            Format::new().set_num_format("0.0"),
            Format::new().set_num_format("0"),
            Format::new().set_num_format("0"),
            Format::new().set_num_format("0"),
        ],
    };

    let mut workbook = Workbook::new();
    let mut n = 0u64;
    let mut sheet_index = 0usize;
    let mut row: u32 = 0;
    let mut sheet = start_sheet(&mut workbook, labels, sheet_index, &formats)?;
    let mut last_row_per_sheet = Vec::new();

    for r in rows {
        let r = r?;
        if row == MAX_DATA_ROWS {
            last_row_per_sheet.push(row);
            sheet_index += 1;
            row = 0;
            sheet = start_sheet(&mut workbook, labels, sheet_index, &formats)?;
        }
        row += 1;
        if let Some(local) = Local.timestamp_millis_opt(r.ts).single() {
            sheet
                .write_datetime_with_format(row, 0, &excel_time(&local)?, &formats.time)
                .map_err(xlsx_err)?;
        }
        if let Some(utc) = Utc.timestamp_millis_opt(r.ts).single() {
            sheet
                .write_datetime_with_format(row, 1, &excel_time(&utc)?, &formats.time)
                .map_err(xlsx_err)?;
        }
        sheet.write_string(row, 2, r.device).map_err(xlsx_err)?;
        sheet
            .write_number(row, 3, r.channel as f64)
            .map_err(xlsx_err)?;
        for (i, v) in r.values.iter().enumerate() {
            if let Some(v) = v {
                sheet
                    .write_number_with_format(row, 4 + i as u16, *v, &formats.numbers[i])
                    .map_err(xlsx_err)?;
            }
        }
        if let Some(id) = r.sensor_id {
            sheet.write_string(row, 12, id).map_err(xlsx_err)?;
        }

        n += 1;
        if n.is_multiple_of(10_000) && !progress(n, total) {
            return Err(StoreError::Cancelled);
        }
    }
    last_row_per_sheet.push(row);
    for (i, last) in last_row_per_sheet.iter().enumerate() {
        if let Ok(s) = workbook.worksheet_from_index(i) {
            let _ = s.autofilter(0, 0, (*last).max(1), 12);
        }
    }

    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    let result = workbook
        .save(&part)
        .map_err(xlsx_err)
        // Fails on Windows while Excel has the old file open.
        .and_then(|()| Ok(std::fs::rename(&part, path)?));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    progress(n, total);
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;
    use crate::store::tests::reading;

    fn labels() -> XlsxLabels {
        XlsxLabels {
            datetime_format: "d. m. yyyy hh:mm:ss".into(),
            sheet: "Měření".into(),
            time: "Čas".into(),
            time_utc: "Čas (UTC)".into(),
            device: "Zařízení".into(),
            channel: "Kanál I²C".into(),
            temperature: "Teplota (°C)".into(),
            humidity: "Vlhkost (%)".into(),
            illuminance: "Osvětlení (lx)".into(),
            pressure: "Tlak (hPa)".into(),
            altitude: "Nadmořská výška (m)".into(),
            co2: "CO₂ (ppm)".into(),
            voc: "VOC (ppb)".into(),
            eco2: "eCO₂ (ppm)".into(),
            sensor: "Senzor".into(),
        }
    }

    #[test]
    fn writes_a_valid_workbook() -> Result<()> {
        let mut s = Store::open_in_memory()?;
        for i in 0..100 {
            s.insert(&reading(
                1_700_000_000_000 + i * 10_000,
                20.0 + i as f64 / 10.0,
            ))?;
        }
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("out.xlsx");
        let opts = CsvOptions {
            fahrenheit: false,
            sea_level_pa: 101_325.0,
        };
        let n = export_xlsx_to_file(s.conn(), &path, 0, i64::MAX, opts, &labels(), |_, _| true)?;
        assert_eq!(n, 100);
        let bytes = std::fs::read(&path)?;
        assert_eq!(&bytes[..2], b"PK", "xlsx is a zip archive");
        assert!(!dir.path().join("out.xlsx.part").exists());
        Ok(())
    }

    #[test]
    fn the_utc_column_tells_the_repeated_hour_apart() -> Result<()> {
        // 02:30 in Prague twice on 2026-10-25, once in summer and once in winter time.
        let at = |hour| {
            Utc.with_ymd_and_hms(2026, 10, 25, hour, 30, 0)
                .single()
                .ok_or_else(|| StoreError::Export("no such time".into()))
        };
        assert!(excel_time(&at(0)?)?.to_excel() < excel_time(&at(1)?)?.to_excel());
        Ok(())
    }

    #[test]
    fn sheet_names_are_valid() {
        assert_eq!(sheet_name("Měření", 0), "Měření");
        assert_eq!(sheet_name("Měření", 1), "Měření 2");
        assert_eq!(sheet_name("a/b:c*?", 0), "abc");
        assert_eq!(sheet_name(&"x".repeat(40), 0).chars().count(), 31);
    }
}
