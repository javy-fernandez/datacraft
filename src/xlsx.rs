//! Excel files: one table, a sheet or more, written row by row.

use crate::i18n::{tr, trf};
use anyhow::{Context, ensure};
use rust_xlsxwriter::{Format, Workbook, Worksheet};
use std::io::{Seek, Write};

/// What a sheet holds, its header included.
const ROWS: u32 = 1_048_576;
const COLUMNS: usize = 16_384;
/// The longest text of a cell, in UTF-16 units.
const TEXT: usize = 32_767;
/// The digits a number keeps in Excel.
const DIGITS: usize = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Number,
    Date,
}

/// A value of the table. A number or a date that Excel would change stays a text.
#[derive(Clone, Copy, Debug)]
pub enum Value<'a> {
    Empty,
    Bool(bool),
    Text(&'a str),
    Number(&'a str),
    Date(&'a str),
}

impl<'a> Value<'a> {
    pub fn of(kind: Kind, text: &'a str) -> Self {
        match kind {
            Kind::Text => Value::Text(text),
            Kind::Number => Value::Number(text),
            Kind::Date => Value::Date(text),
        }
    }
}

/// What the texts of a column are, when nothing else tells: numbers or dates only if all are.
pub fn kind_of<'a>(values: impl Iterator<Item = &'a str>) -> Kind {
    let (mut numbers, mut dates, mut any) = (true, true, false);
    for value in values {
        any = true;
        // `12e4` is rather a code; the servers write `1e+20`.
        let code = value.contains(['e', 'E']) && !value.contains(['+', '-']);
        numbers = numbers && !code && number(value).is_some();
        dates = dates && date(value).is_some();
        if !numbers && !dates {
            return Kind::Text;
        }
    }
    match (any, numbers, dates) {
        (true, true, _) => Kind::Number,
        (true, _, true) => Kind::Date,
        _ => Kind::Text,
    }
}

/// The number and how many decimals it shows (none for `1e+20`), if Excel keeps all its digits.
fn number(text: &str) -> Option<(f64, Option<usize>)> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    if let Some(e) = exponent
        && !digits(e.strip_prefix(['+', '-']).unwrap_or(e))
    {
        return None;
    }
    let (whole, decimals) = match mantissa.split_once('.') {
        Some((whole, decimals)) if digits(decimals) => (whole, decimals),
        Some(_) => return None,
        None => (mantissa, ""),
    };
    if !digits(whole) || (whole.len() > 1 && whole.starts_with('0')) {
        return None;
    }
    let kept = format!("{whole}{}", decimals.trim_end_matches('0'));
    if kept.trim_start_matches('0').len() > DIGITS {
        return None;
    }
    let value: f64 = text.parse().ok()?;
    // Excel has nothing smaller or larger than that.
    let size = value.abs();
    let fits = size == 0.0 || (1e-300..1e300).contains(&size);
    let shown = exponent.is_none().then_some(decimals.len());
    fits.then_some((value, shown))
}

/// The day count of Excel for `2024-01-31`, `2024-01-31 10:20:30.5` or with a `T`, and its
/// format. Nothing for a time zone, which a cell cannot hold, nor for years before 1900.
fn date(text: &str) -> Option<(f64, &'static str)> {
    use chrono::{Datelike, NaiveDate, NaiveTime, Timelike};
    let (day, time) = match text.get(..10)? {
        day if day.len() == text.len() => (day, None),
        day => (day, Some(text[10..].strip_prefix([' ', 'T'])?)),
    };
    let bytes = day.as_bytes();
    if !bytes.iter().enumerate().all(|(i, b)| match i {
        4 | 7 => *b == b'-',
        _ => b.is_ascii_digit(),
    }) {
        return None;
    }
    let day = NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?;
    if day.year() < 1900 {
        return None;
    }
    let start = NaiveDate::from_ymd_opt(1899, 12, 30)?;
    let mut days = (day - start).num_days();
    // Excel has a 29 February in 1900.
    if days < 61 {
        days -= 1;
    }
    let Some(time) = time else {
        return Some((days as f64, "yyyy-mm-dd"));
    };
    let time = NaiveTime::parse_from_str(time, "%H:%M:%S%.f")
        .or_else(|_| NaiveTime::parse_from_str(time, "%H:%M"))
        .ok()?;
    let nanos = f64::from(time.nanosecond().min(999_999_999));
    let seconds = f64::from(time.num_seconds_from_midnight()) + nanos / 1e9;
    let format = if nanos == 0.0 {
        "yyyy-mm-dd hh:mm:ss"
    } else {
        "yyyy-mm-dd hh:mm:ss.000"
    };
    Some((days as f64 + seconds / 86_400.0, format))
}

/// `text` within what a cell holds.
fn fitting(text: &str) -> &str {
    // A character has at least as many bytes as units.
    if text.len() <= TEXT {
        return text;
    }
    let mut units = 0;
    for (at, c) in text.char_indices() {
        units += c.len_utf16();
        if units > TEXT {
            return &text[..at];
        }
    }
    text
}

/// A name Excel takes for the `n`-th sheet of a table.
fn sheet_name(table: &str, n: usize) -> String {
    let end = if n > 1 {
        format!(" ({n})")
    } else {
        String::new()
    };
    let mut name = String::new();
    for c in table.chars() {
        let c = if c.is_control() || "[]:*?/\\".contains(c) {
            '_'
        } else {
            c
        };
        if name.encode_utf16().count() + c.len_utf16() + end.len() > 31 {
            break;
        }
        name.push(c);
    }
    let name = name.trim_matches([' ', '\'']);
    // Excel keeps "History" for itself.
    if name.is_empty() || name.eq_ignore_ascii_case("history") {
        return format!("Table{end}");
    }
    format!("{name}{end}")
}

pub struct Book {
    book: Workbook,
    sheet: Worksheet,
    table: String,
    columns: Vec<String>,
    /// The longest text of each column of the sheet, up to a limit.
    widths: Vec<usize>,
    sheets: usize,
    /// The next row of the sheet.
    row: u32,
    /// Rows a sheet takes.
    rows: u32,
    header: Format,
    /// Number and date formats, by their code.
    formats: std::collections::HashMap<String, Format>,
    /// Texts cut to what a cell holds.
    pub cut: u64,
}

impl Book {
    pub fn new(table: &str, columns: Vec<String>) -> anyhow::Result<Self> {
        Self::with_rows(table, columns, ROWS)
    }

    fn with_rows(table: &str, columns: Vec<String>, rows: u32) -> anyhow::Result<Self> {
        ensure!(
            columns.len() <= COLUMNS,
            trf(
                "An Excel sheet holds at most {n} columns",
                &[("n", &COLUMNS)]
            )
        );
        let mut book = Workbook::new();
        let sheet = book.new_worksheet_with_constant_memory()?;
        let mut book = Self {
            book,
            sheet,
            table: table.to_owned(),
            widths: Vec::new(),
            columns,
            sheets: 0,
            row: 0,
            rows,
            header: Format::new().set_bold(),
            formats: Default::default(),
            cut: 0,
        };
        book.start_sheet()?;
        Ok(book)
    }

    fn start_sheet(&mut self) -> anyhow::Result<()> {
        self.sheets += 1;
        self.sheet.set_name(sheet_name(&self.table, self.sheets))?;
        self.sheet.set_freeze_panes(1, 0)?;
        self.widths.clear();
        for (i, name) in self.columns.iter().enumerate() {
            let name = fitting(name);
            let sheet = &mut self.sheet;
            sheet.write_string_with_format(0, i as u16, name, &self.header)?;
            // With the button of the filter.
            self.widths.push(shown_width(name) + 3);
        }
        self.row = 1;
        Ok(())
    }

    fn end_sheet(&mut self) -> anyhow::Result<()> {
        for (i, width) in self.widths.iter().enumerate() {
            let width = (*width).clamp(8, 60) as f64 + 1.0;
            self.sheet.set_column_width(i as u16, width)?;
        }
        if let Some(last) = self.columns.len().checked_sub(1) {
            self.sheet.autofilter(0, 0, self.row - 1, last as u16)?;
        }
        Ok(())
    }

    pub fn row<'a>(&mut self, values: impl Iterator<Item = Value<'a>>) -> anyhow::Result<()> {
        if self.row == self.rows {
            self.end_sheet()?;
            let next = self.book.new_worksheet_with_constant_memory()?;
            let full = std::mem::replace(&mut self.sheet, next);
            self.book.push_worksheet(full);
            self.start_sheet()?;
        }
        for (i, value) in values.enumerate() {
            let (text, number) = match value {
                Value::Empty => continue,
                Value::Bool(value) => {
                    self.sheet.write_boolean(self.row, i as u16, value)?;
                    continue;
                }
                Value::Text(text) => (text, None),
                Value::Number(text) => {
                    let format = |decimals| match decimals {
                        None => "General".to_owned(),
                        Some(0) => "0".to_owned(),
                        // Excel shows no more than 30.
                        Some(n) => format!("0.{}", "0".repeat(usize::min(n, 30))),
                    };
                    (text, number(text).map(|(n, d)| (n, format(d))))
                }
                Value::Date(text) => (text, date(text).map(|(n, f)| (n, f.to_owned()))),
            };
            if let Some(width) = self.widths.get_mut(i) {
                *width = (*width).max(shown_width(text));
            }
            if let Some((number, code)) = number {
                let format = self.formats.entry(code);
                let format = format.or_insert_with_key(|code| Format::new().set_num_format(code));
                let sheet = &mut self.sheet;
                sheet.write_number_with_format(self.row, i as u16, number, format)?;
                continue;
            }
            let held = fitting(text);
            self.cut += u64::from(held.len() < text.len());
            self.sheet.write_string(self.row, i as u16, held)?;
        }
        self.row += 1;
        Ok(())
    }

    /// Writes the file, and tells how many texts were cut.
    pub fn save(mut self, to: impl Write + Seek + Send) -> anyhow::Result<u64> {
        self.end_sheet()?;
        self.book.push_worksheet(self.sheet);
        self.book
            .save_to_writer(to)
            .context(tr("Could not create the export file"))?;
        Ok(self.cut)
    }
}

/// What to tell about the texts that were cut, if any was.
pub fn about_cut(cut: u64) -> Option<String> {
    (cut > 0).then(|| {
        trf(
            "Texts cut to the {limit} characters a cell of Excel holds: {n}",
            &[("limit", &TEXT), ("n", &cut)],
        )
    })
}

/// Characters of the longest line, counted only as far as a column gets wide.
fn shown_width(text: &str) -> usize {
    let lines = text.lines().take(20);
    lines.map(|l| l.chars().take(60).count()).max().unwrap_or(0)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The cells of each sheet, row by row: `n:` numbers with their format, `b:` and `t:`.
    pub fn read(file: &[u8]) -> Vec<(String, Vec<Vec<String>>)> {
        use std::io::Read;
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(file)).unwrap();
        let mut part = |name: &str| {
            let mut text = String::new();
            let mut file = zip.by_name(name).ok()?;
            file.read_to_string(&mut text).unwrap();
            Some(text)
        };
        let styles = part("xl/styles.xml").unwrap();
        let styles = roxmltree::Document::parse(&styles).unwrap();
        let all = |tag: &'static str| {
            let nodes = styles.descendants();
            nodes.filter(move |n| n.tag_name().name() == tag)
        };
        let codes: std::collections::HashMap<_, _> = all("numFmt")
            .map(|n| {
                (
                    n.attribute("numFmtId").unwrap(),
                    n.attribute("formatCode").unwrap(),
                )
            })
            .collect();
        let used: Vec<_> = all("cellXfs")
            .flat_map(|n| n.children())
            .filter_map(|n| n.attribute("numFmtId"))
            .map(|id| match id {
                "0" => "General",
                "1" => "0",
                "2" => "0.00",
                id => codes[id],
            })
            .collect();
        let shared = part("xl/sharedStrings.xml").unwrap_or("<sst/>".into());
        let shared = roxmltree::Document::parse(&shared).unwrap();
        let texts = |n: roxmltree::Node| {
            let nodes = n.descendants().filter(|n| n.tag_name().name() == "t");
            nodes.filter_map(|n| n.text()).collect::<String>()
        };
        let shared: Vec<_> = shared.root_element().children().map(texts).collect();
        let book = part("xl/workbook.xml").unwrap();
        let book = roxmltree::Document::parse(&book).unwrap();
        let sheets = book
            .descendants()
            .filter(|n| n.tag_name().name() == "sheet");
        let mut read = Vec::new();
        for (i, sheet) in sheets.enumerate() {
            let xml = part(&format!("xl/worksheets/sheet{}.xml", i + 1)).unwrap();
            assert!(!xml.contains("<f>"), "no formulas");
            assert!(xml.contains("<autoFilter") && xml.contains("state=\"frozen\""));
            let xml = roxmltree::Document::parse(&xml).unwrap();
            let rows = xml.descendants().filter(|n| n.tag_name().name() == "row");
            let cell = |n: roxmltree::Node| {
                let v = n.children().find(|c| c.tag_name().name() == "v");
                let v = v.and_then(|v| v.text()).unwrap_or_default();
                match n.attribute("t") {
                    Some("s") => format!("t:{}", shared[v.parse::<usize>().unwrap()]),
                    Some("inlineStr") => format!("t:{}", texts(n)),
                    Some("b") => format!("b:{v}"),
                    _ => {
                        let style = n.attribute("s").unwrap_or("0");
                        format!("n:{v} {}", used[style.parse::<usize>().unwrap()])
                    }
                }
            };
            let rows = rows.map(|r| {
                let cells = r.children().filter(|n| n.is_element());
                cells.map(cell).collect()
            });
            read.push((sheet.attribute("name").unwrap().to_owned(), rows.collect()));
        }
        read
    }

    #[test]
    fn numbers_stay_numbers_only_when_excel_keeps_them() {
        for (text, expected) in [
            ("12", Some((12.0, Some(0)))),
            ("-0.50", Some((-0.5, Some(2)))),
            ("0", Some((0.0, Some(0)))),
            ("1e+20", Some((1e20, None))),
            ("123456789012345", Some((123456789012345.0, Some(0)))),
            ("1.500000000000000000", Some((1.5, Some(18)))),
            ("1234567890123456", None),
            ("0.1234567890123456", None),
            ("007", None),
            ("-", None),
            ("", None),
            ("1.", None),
            (".5", None),
            ("+40", None),
            ("1 000", None),
            ("1,5", None),
            ("NaN", None),
            ("inf", None),
            ("1e999", None),
            ("١٢", None),
        ] {
            assert_eq!(number(text), expected, "{text}");
        }
    }

    #[test]
    fn dates_are_counted_like_excel_does() {
        let day = "yyyy-mm-dd";
        for (text, expected) in [
            ("1900-01-01", Some((1.0, day))),
            ("1900-02-28", Some((59.0, day))),
            ("1900-03-01", Some((61.0, day))),
            ("2024-01-31", Some((45322.0, day))),
            ("9999-12-31", Some((2958465.0, day))),
            (
                "2024-01-31 12:00:00",
                Some((45322.5, "yyyy-mm-dd hh:mm:ss")),
            ),
            ("2024-01-31T06:00", Some((45322.25, "yyyy-mm-dd hh:mm:ss"))),
            ("1899-12-31", None),
            ("0000-00-00", None),
            ("2023-02-29", None),
            ("2024-1-31", None),
            ("+024-01-31", None),
            ("2024-01-31 10:00:00+02", None),
            ("2024-01-31T10:00:00Z", None),
            ("2024-01-31 ", None),
            ("ăăăăă", None),
        ] {
            assert_eq!(date(text), expected, "{text}");
        }
        let (part, format) = date("2024-01-31 00:00:00.250").unwrap();
        assert!((part - 45322.0 - 0.25 / 86_400.0).abs() < 1e-9);
        assert!(format.ends_with(".000"));
    }

    #[test]
    fn a_column_is_of_numbers_or_dates_only_as_a_whole() {
        let kind = |values: &[&str]| kind_of(values.iter().copied());
        assert_eq!(kind(&["1", "2.5", "-3"]), Kind::Number);
        assert_eq!(kind(&["1", "02"]), Kind::Text);
        assert_eq!(kind(&["12e4", "13"]), Kind::Text);
        assert_eq!(kind(&["1e-5", "13"]), Kind::Number);
        assert_eq!(kind(&["2024-01-31", "2024-01-31 10:00:00"]), Kind::Date);
        assert_eq!(kind(&["2024-01-31", "0000-00-00"]), Kind::Text);
        assert_eq!(kind(&["2024-01-31", "5"]), Kind::Text);
        assert_eq!(kind(&[]), Kind::Text);
    }

    #[test]
    fn a_long_table_goes_on_in_another_sheet() {
        let columns = vec!["id".to_owned(), "note".to_owned()];
        let mut book = Book::with_rows("a/b [x]", columns, 3).unwrap();
        let long = "😀".repeat(TEXT / 2 + 1);
        for (id, note) in [("1", "=1+1"), ("2", "Știri 😀\nb"), ("3", &long)] {
            let row = [Value::Number(id), Value::Text(note)];
            book.row(row.into_iter()).unwrap();
        }
        book.row([Value::Empty, Value::Bool(true)].into_iter())
            .unwrap();
        let mut file = std::io::Cursor::new(Vec::new());
        assert_eq!(book.save(&mut file).unwrap(), 1);
        let sheets = read(&file.into_inner());
        assert_eq!(sheets.len(), 2);
        assert_eq!(sheets[0].0, "a_b _x_");
        assert_eq!(
            sheets[0].1,
            [
                ["t:id", "t:note"],
                ["n:1 0", "t:=1+1"],
                ["n:2 0", "t:Știri 😀\nb"]
            ]
        );
        assert_eq!(sheets[1].0, "a_b _x_ (2)");
        assert_eq!(sheets[1].1[0], ["t:id", "t:note"]);
        assert_eq!(sheets[1].1[1][1], format!("t:{}", "😀".repeat(TEXT / 2)));
        assert_eq!(sheets[1].1[2], ["b:1"]);
    }

    #[test]
    fn sheets_have_names_excel_takes() {
        assert_eq!(sheet_name("", 1), "Table");
        assert_eq!(sheet_name("History", 1), "Table");
        assert_eq!(sheet_name("'x'", 2), "x (2)");
        let long = sheet_name(&"é".repeat(40), 12);
        assert_eq!(long.chars().count(), 31);
        assert!(long.ends_with(" (12)"));
        let many = vec![String::new(); COLUMNS + 1];
        assert!(Book::new("x", many).is_err());
    }
}
