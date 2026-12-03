//! Excel (XLSX) export, streamed in constant memory.

use std::path::Path;

use chrono::{Datelike, Local, TimeZone, Timelike, Utc};
use rusqlite::{Connection, params};
use rust_xlsxwriter::{ExcelDateTime, Format, FormatBorder, Workbook, Worksheet, XlsxError};

use super::{CsvOptions, Result, StoreError};
use crate::model::{altitude, celsius_to_fahrenheit};

/// Excel allows 1 048 576 rows per sheet, one of them is the header.
const MAX_DATA_ROWS: u32 = 1_048_575;

// The columns, from one place: the sheet is read by position (and a change
// of the columns, like a new value in the middle, must show as a conflict
// when branches meet, not as a silent shift).
/// Local time of the reading.
const COL_TIME: u16 = 0;
/// The same instant in UTC: the local time repeats for an hour when the
/// clocks go back, and this column does not.
const COL_UTC: u16 = 1;
const COL_DEVICE: u16 = 2;
const COL_CHANNEL: u16 = 3;
/// The seven values, one column each.
const COL_VALUES: u16 = 4;
const COL_SENSOR: u16 = COL_VALUES + 7;
const COL_SOURCE: u16 = COL_SENSOR + 1;

/// Localised sheet name and column headers (with units).
#[derive(Clone, Debug)]
pub struct XlsxLabels {
    /// Excel number format of the time column, e.g. `yyyy-mm-dd hh:mm:ss`.
    pub datetime_format: String,
    pub sheet: String,
    pub time: String,
    /// The time column again in UTC.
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
    /// A further sensor on the channel (empty for the channel's own row).
    pub sensor: String,
    /// The modules that measured the row's values.
    pub source: String,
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
    numbers: [Format; 7],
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
        &labels.sensor,
        &labels.source,
    ];
    for (col, text) in headers.iter().enumerate() {
        sheet
            .write_string_with_format(0, col as u16, text.as_str(), &f.header)
            .map_err(xlsx_err)?;
    }
    for (col, width) in [
        20.0, 20.0, 14.0, 12.0, 18.0, 16.0, 18.0, 16.0, 18.0, 12.0, 12.0, 14.0, 28.0,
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

/// An Excel date and time for an instant, as the clock of `zone` shows it.
fn wall_clock<Tz: TimeZone>(zone: &Tz, ts: i64) -> Result<Option<ExcelDateTime>> {
    let Some(local) = zone.timestamp_millis_opt(ts).single() else {
        return Ok(None);
    };
    let seconds = f64::from(local.second()) + f64::from(local.timestamp_subsec_millis()) / 1000.0;
    ExcelDateTime::from_ymd(local.year() as u16, local.month() as u8, local.day() as u8)
        .and_then(|d| d.and_hms(local.hour() as u16, local.minute() as u8, seconds))
        .map(Some)
        .map_err(xlsx_err)
}

/// Export readings in `[from, to)` to `path`, one row per cycle and I2C
/// channel (written to `<path>.part`, renamed on success). The first column
/// is local time, the second the same instant in UTC. `progress(done, total)`
/// may return `false` to cancel.
pub fn export_xlsx_to_file(
    conn: &Connection,
    path: &Path,
    from: i64,
    to: i64,
    opts: CsvOptions,
    labels: &XlsxLabels,
    progress: impl FnMut(u64, u64) -> bool,
) -> Result<u64> {
    export_xlsx_in(&Local, conn, path, from, to, opts, labels, progress)
}

/// [`export_xlsx_to_file`] with the local time of `zone`.
// One more than clippy likes: the zone is the only addition to a public
// function that is called from the app and the CLI.
#[allow(clippy::too_many_arguments)]
pub(crate) fn export_xlsx_in<Tz: TimeZone>(
    zone: &Tz,
    conn: &Connection,
    path: &Path,
    from: i64,
    to: i64,
    opts: CsvOptions,
    labels: &XlsxLabels,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<u64> {
    let total = super::count(conn, from, to)?;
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
        ],
    };

    let mut workbook = Workbook::new();
    let names = super::SourceNames::load(conn, from, to)?;
    let mut stmt = conn.prepare(super::EXPORT_ROWS)?;
    let mut rows = stmt.query(params![from, to])?;

    let mut n = 0u64;
    let mut sheet_index = 0usize;
    let mut row: u32 = 0;
    let mut sheet = start_sheet(&mut workbook, labels, sheet_index, &formats)?;
    let mut last_row_per_sheet = Vec::new();

    while let Some(r) = rows.next()? {
        if row == MAX_DATA_ROWS {
            last_row_per_sheet.push(row);
            sheet_index += 1;
            row = 0;
            sheet = start_sheet(&mut workbook, labels, sheet_index, &formats)?;
        }
        row += 1;
        let ts: i64 = r.get(0)?;
        let serial: String = r.get(1)?;
        let t: Option<f64> = r.get(2)?;
        let t = if opts.fahrenheit {
            t.map(celsius_to_fahrenheit)
        } else {
            t
        };
        let p: Option<f64> = r.get(5)?;
        let values = [
            t,
            r.get::<_, Option<f64>>(3)?,
            r.get::<_, Option<f64>>(4)?,
            p.map(|p| p / 100.0),
            p.map(|p| altitude(p, opts.sea_level_pa)),
            r.get::<_, Option<f64>>(7)?,
            r.get::<_, Option<f64>>(8)?,
        ];

        if let Some(local) = wall_clock(zone, ts)? {
            sheet
                .write_datetime_with_format(row, COL_TIME, &local, &formats.time)
                .map_err(xlsx_err)?;
        }
        if let Some(utc) = wall_clock(&Utc, ts)? {
            sheet
                .write_datetime_with_format(row, COL_UTC, &utc, &formats.time)
                .map_err(xlsx_err)?;
        }
        sheet
            .write_string(row, COL_DEVICE, serial)
            .map_err(xlsx_err)?;
        let channel: u8 = r.get(6)?;
        sheet
            .write_number(row, COL_CHANNEL, f64::from(channel))
            .map_err(xlsx_err)?;
        let sensor: String = r.get(9)?;
        let source = names.of(ts, channel, &sensor);
        if !sensor.is_empty() {
            sheet
                .write_string(row, COL_SENSOR, &sensor)
                .map_err(xlsx_err)?;
        }
        if !source.is_empty() {
            sheet
                .write_string(row, COL_SOURCE, &source)
                .map_err(xlsx_err)?;
        }
        for (i, v) in values.iter().enumerate() {
            if let Some(v) = v {
                sheet
                    .write_number_with_format(row, COL_VALUES + i as u16, *v, &formats.numbers[i])
                    .map_err(xlsx_err)?;
            }
        }

        n += 1;
        if n.is_multiple_of(10_000) && !progress(n, total) {
            return Err(StoreError::Cancelled);
        }
    }
    last_row_per_sheet.push(row);
    for (i, last) in last_row_per_sheet.iter().enumerate() {
        if let Ok(s) = workbook.worksheet_from_index(i) {
            let _ = s.autofilter(0, 0, (*last).max(1), COL_SOURCE);
        }
    }

    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    match workbook.save(&part) {
        Ok(()) => {
            std::fs::rename(&part, path)?;
            progress(n, total);
            Ok(n)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(xlsx_err(e))
        }
    }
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
            sensor: "Čidlo".into(),
            source: "Zdroj".into(),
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

    /// One cell of a worksheet, as written to the file.
    #[derive(Debug, Default)]
    struct Cell {
        /// The `s` attribute: which format the cell has.
        style: Option<String>,
        text: Option<String>,
        number: Option<f64>,
    }

    /// The cells of `xl/worksheets/sheet1.xml`, by reference (`A1`), and its
    /// autofilter range. Reads only what this writer produces: cells with a
    /// number in `<v>` or an inline string.
    fn read_sheet(
        path: &Path,
    ) -> std::result::Result<
        (std::collections::HashMap<String, Cell>, String),
        Box<dyn std::error::Error>,
    > {
        use std::io::Read;
        let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?)?;
        let mut xml = String::new();
        archive
            .by_name("xl/worksheets/sheet1.xml")?
            .read_to_string(&mut xml)?;
        let attribute = |tag: &str, name: &str| -> Option<String> {
            let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
            Some(tag[start..].split('"').next()?.to_string())
        };
        let mut cells = std::collections::HashMap::new();
        for piece in xml.split("<c ").skip(1) {
            let (tag, rest) = piece.split_once('>').unwrap_or_default();
            // `<c ` was split off: the first attribute needs its space back.
            let tag = format!(" {tag}");
            let tag = tag.as_str();
            let body = rest.split("</c>").next().unwrap_or_default();
            let Some(reference) = attribute(tag, "r") else {
                continue;
            };
            let between = |open: &str, close: &str| -> Option<String> {
                let from = body.find(open)? + open.len();
                Some(body[from..].split(close).next()?.to_string())
            };
            cells.insert(
                reference,
                Cell {
                    style: attribute(tag, "s"),
                    text: between("<t>", "</t>")
                        .or_else(|| between("<t xml:space=\"preserve\">", "</t>")),
                    number: between("<v>", "</v>").and_then(|v| v.parse().ok()),
                },
            );
        }
        let filter = xml
            .split("<autoFilter ")
            .nth(1)
            .and_then(|t| attribute(&format!(" {}", t.split('>').next()?), "ref"))
            .unwrap_or_default();
        Ok((cells, filter))
    }

    /// The repeated hour at the end of daylight saving time: the first
    /// column reads the same twice, the UTC column does not.
    #[test]
    fn the_utc_column_tells_the_repeated_hour_apart()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        use crate::model::{Metric, ModuleKind, SensorSource};
        use crate::store::tests::{AFTER, AutumnZone, BEFORE};
        let mut s = Store::open_in_memory()?;
        let source = |module, id: &str, primary| SensorSource {
            metric: Metric::Temperature,
            channel: 0,
            module,
            sensor: "X".into(),
            address: 0,
            id: id.into(),
            primary,
        };
        s.log_sources(
            1000,
            &[
                source(ModuleKind::ClimateModuleR2, "sht30-45", true),
                source(ModuleKind::HumidityTag, "sht20-40", false),
            ],
        )?;
        let mut tag = reading(AFTER, 5.0);
        tag.sensor = Some("sht20-40".into());
        s.insert_many(&[reading(BEFORE, 20.0), tag])?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("out.xlsx");
        let opts = CsvOptions {
            fahrenheit: false,
            sea_level_pa: 101_325.0,
        };
        let n = export_xlsx_in(
            &AutumnZone,
            s.conn(),
            &path,
            0,
            i64::MAX,
            opts,
            &labels(),
            |_, _| true,
        )?;
        assert_eq!(n, 2);
        let (cells, filter) = read_sheet(&path)?;
        let text = |reference: &str| cells.get(reference).and_then(|c| c.text.clone());
        let number = |reference: &str| cells.get(reference).and_then(|c| c.number);

        // The headers, and every column found by its header.
        let headers: Vec<String> = (0..13u8)
            .map(|i| text(&format!("{}1", char::from(b'A' + i))).unwrap_or_default())
            .collect();
        assert_eq!(headers[..4], ["Čas", "Čas (UTC)", "Zařízení", "Kanál I²C"]);
        let column = |header: &str| -> std::result::Result<char, String> {
            headers
                .iter()
                .position(|h| h == header)
                .map(|i| char::from(b'A' + i as u8))
                .ok_or_else(|| format!("no column {header}"))
        };

        // The same local time twice, an hour apart in UTC.
        assert_eq!(number("A2"), number("A3"));
        assert!(number("A2").is_some());
        let apart = number("B3").unwrap_or(0.0) - number("B2").unwrap_or(0.0);
        assert!((apart - 1.0 / 24.0).abs() < 1e-9, "an hour apart: {apart}");
        assert_eq!(
            cells.get("A2").and_then(|c| c.style.clone()),
            cells.get("B2").and_then(|c| c.style.clone()),
            "the same date format"
        );
        assert!(cells.get("A2").and_then(|c| c.style.clone()).is_some());

        // The other columns moved one to the right and still say the same.
        let temperature = column("Teplota (°C)")?;
        assert_eq!(number(&format!("{temperature}2")), Some(20.0));
        assert_eq!(number(&format!("{temperature}3")), Some(5.0));
        let sensor = column("Čidlo")?;
        assert_eq!(text(&format!("{sensor}2")), None);
        assert_eq!(text(&format!("{sensor}3")).as_deref(), Some("sht20-40"));
        let source = column("Zdroj")?;
        assert_eq!(
            text(&format!("{source}2")).as_deref(),
            Some("Climate Module R2")
        );
        assert_eq!(text(&format!("{source}3")).as_deref(), Some("Humidity Tag"));
        assert_eq!(number("C2"), None);
        assert_eq!(text("C2").as_deref(), Some("SN1"));
        assert!(
            filter.ends_with(&format!("{source}3")),
            "the filter reaches the last column: {filter}"
        );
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
