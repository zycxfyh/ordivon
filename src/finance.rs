// SPDX-License-Identifier: Apache-2.0
//! Admit an offline snapshot by supplied digest and structure. Nothing here fetches
//! prices or attests to publication time, data rights, or financial authority.

use bigdecimal::BigDecimal;
use chrono::{Datelike, NaiveDate};
use csv::ReaderBuilder;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    io::Read,
    str::FromStr,
    sync::LazyLock,
};

#[derive(Debug, PartialEq, Eq)]
pub struct DailyCloses {
    pub session: NaiveDate,
    pub prices: BTreeMap<String, BigDecimal>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AdmittedCloseSeries {
    pub observations: Vec<DailyCloses>,
    pub no_quote_dates: Vec<NaiveDate>,
    pub last_source_row: NaiveDate,
    pub source_sha256: String,
}

type Admission<T> = Result<T, &'static str>;
const MALFORMED: &str = "malformed or unbounded daily CSV";
const FIELD_LIMIT: usize = 131_072;
fn within_field_limit(s: &str) -> bool {
    s.len() <= FIELD_LIMIT || s.chars().count() <= FIELD_LIMIT
}

// csv's regular reader deliberately accepts unclosed quotes and trailing bytes
// after a closing quote. The prior strict dialect rejected those (even in
// unrequested columns), but accepted literal quotes *inside unquoted* fields.
fn strict_quotes(text: &str) -> Admission<()> {
    static LEXICAL_CSV: LazyLock<Regex> = LazyLock::new(|| {
        const FIELD: &str = r#"(?:"(?:[^"]|"")*"|[^",\r\n][^,\r\n]*)?"#;
        Regex::new(&format!(r"\A{FIELD}(?:[,\r\n]{FIELD})*\z")).unwrap()
    });
    if LEXICAL_CSV.is_match(text) {
        Ok(())
    } else {
        Err("invalid source CSV structure")
    }
}

fn date(value: &str) -> Admission<NaiveDate> {
    let d: NaiveDate = value
        .parse()
        .map_err(|_| "invalid source ISO session date")?;
    if !(1..=9999).contains(&d.year()) || d.to_string() != value {
        return Err("noncanonical source ISO date");
    }
    Ok(d)
}

// Decimal accepts surrounding whitespace, underscores, and Unicode decimal
// digits. Nd blocks are ordered runs of ten (adjacent blocks keep that phase).
// The fast path for ordinary ASCII prices borrows the original text.
fn decimal_input(s: &str) -> Admission<Cow<'_, str>> {
    use regex_syntax::hir::{Class, ClassUnicode, HirKind};
    static ND: LazyLock<ClassUnicode> =
        LazyLock::new(
            || match regex_syntax::parse(r"\p{Nd}").unwrap().into_kind() {
                HirKind::Class(Class::Unicode(ranges)) => ranges,
                _ => unreachable!("Nd is a Unicode character class"),
            },
        );
    let s = s.trim();
    if s.is_ascii() && !s.contains('_') {
        return Ok(Cow::Borrowed(s));
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c == '_' {
            continue;
        }
        if c.is_ascii() {
            out.push(c);
            continue;
        }
        let ranges = ND.ranges();
        let range = ranges
            .get(ranges.partition_point(|r| r.end() < c))
            .filter(|r| c >= r.start())
            .ok_or("source price is not a decimal")?;
        out.push(char::from(
            b'0' + ((u32::from(c) - u32::from(range.start())) % 10) as u8,
        ));
    }
    Ok(Cow::Owned(out))
}

pub fn admit_adjusted_close_csv(
    raw: &[u8],
    expected_sha256: &str,
    instruments: &BTreeSet<String>,
    start_date: NaiveDate,
    end_date: NaiveDate,
) -> Admission<AdmittedCloseSeries> {
    if expected_sha256.len() != 64
        || !expected_sha256
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        || hex::encode(Sha256::digest(raw)) != expected_sha256
    {
        return Err("source SHA-256 digest mismatch");
    }
    if raw.is_empty() || raw.len() > 16_000_000 {
        return Err("source size outside supported bounded CSV");
    }
    if instruments.is_empty() || instruments.len() > 32 {
        return Err("instrument set must be nonempty and bounded");
    }
    if start_date >= end_date {
        return Err("replay requires at least two dated sessions");
    }
    strict_quotes(std::str::from_utf8(raw).map_err(|_| "invalid source UTF-8 encoding")?)?;
    if matches!(raw[0], b'\r' | b'\n') {
        return Err("missing or duplicate required CSV columns");
    }

    // A leading U+FEFF is data in the source dialect, not a signature to strip.
    // A one-byte prefix prevents csv from silently modifying the first header.
    let bom = raw.starts_with(&[0xef, 0xbb, 0xbf]);
    let prefix: &[u8] = if bom { &[0x1f] } else { &[] };
    let mut reader = ReaderBuilder::new().from_reader(prefix.chain(raw));
    let headers = reader
        .headers()
        .map_err(|_| "invalid source CSV structure")?;
    let column: BTreeMap<&str, usize> = headers
        .iter()
        .enumerate()
        .map(|(i, h)| (if bom && i == 0 { &h[1..] } else { h }, i))
        .collect();
    if headers.len() != column.len()
        || !column.contains_key("Date")
        || !instruments.iter().all(|s| column.contains_key(s.as_str()))
    {
        return Err("missing or duplicate required CSV columns");
    }
    if !column.keys().all(|s| within_field_limit(s)) {
        return Err(MALFORMED);
    }
    let date_column = column["Date"];
    let prices_at: Vec<_> = instruments
        .iter()
        .map(|s| (s, column[s.as_str()]))
        .collect();
    let mut priced = Vec::new();
    let mut absent = Vec::new();
    let mut last = None;
    for (n, row) in reader.records().enumerate() {
        let row = row.map_err(|_| MALFORMED)?;
        if n >= 80_000 || !row.iter().all(within_field_limit) {
            return Err(MALFORMED);
        }
        let session = date(&row[date_column])?;
        if last.is_some_and(|previous| previous >= session) {
            return Err("source dates must be strictly increasing");
        }
        last = Some(session);
        if !(start_date..=end_date).contains(&session) {
            continue;
        }
        if prices_at.iter().all(|(_, i)| row[*i].is_empty()) {
            absent.push(session);
            continue;
        }
        let mut prices = BTreeMap::new();
        for &(symbol, index) in &prices_at {
            let field = &row[index];
            if field.is_empty() {
                return Err("partially unpriced session; cannot invent missing instrument");
            }
            let input = decimal_input(field)?;
            // BigDecimal parses ".+1" as a number. An exact decimal price never has
            // an internal sign other than immediately after its exponent separator.
            static PRICE: LazyLock<Regex> = LazyLock::new(|| {
                Regex::new(r"\A[+-]?(?:[0-9]+(?:\.[0-9]*)?|\.[0-9]+)(?:[eE][+-]?[0-9]+)?\z")
                    .unwrap()
            });
            if !PRICE.is_match(&input) {
                return Err("source price is not a decimal");
            }
            let price =
                BigDecimal::from_str(&input).map_err(|_| "source price is not a decimal")?;
            if price <= BigDecimal::from(0) {
                return Err("nonpositive or nonfinite source price");
            }
            prices.insert(symbol.clone(), price);
        }
        priced.push(DailyCloses { session, prices });
    }
    if priced.len() < 2 {
        return Err("insufficient priced sessions");
    }
    if priced[0].session != start_date || priced.last().map(|v| v.session) != Some(end_date) {
        return Err("requested first or final session has no prices");
    }
    Ok(AdmittedCloseSeries {
        observations: priced,
        no_quote_dates: absent,
        last_source_row: last.ok_or("insufficient priced sessions")?,
        source_sha256: expected_sha256.to_owned(),
    })
}
