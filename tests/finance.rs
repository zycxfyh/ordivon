use bigdecimal::BigDecimal;
use ordivon::finance::{AdmittedCloseSeries, Date, admit_adjusted_close_csv};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::str::FromStr;

fn digest(raw: &[u8]) -> String {
    hex::encode(Sha256::digest(raw))
}
fn day(s: &str) -> Date {
    s.parse().unwrap()
}
fn symbols() -> BTreeSet<String> {
    ["ALPHA", "BETA"].into_iter().map(String::from).collect()
}
fn admit(raw: &[u8]) -> Result<AdmittedCloseSeries, &'static str> {
    admit_adjusted_close_csv(
        raw,
        &digest(raw),
        &symbols(),
        day("2000-01-03"),
        day("2000-01-05"),
    )
}
fn fixture(row: &str) -> String {
    format!("Date,ALPHA,BETA\n2000-01-03,1.01,2.02\n{row}\n2000-01-05,3.03,4.04\n")
}

#[test]
fn explicit_absence_is_not_zero_and_source_tail_is_retained() {
    let raw = fixture("2000-01-04,,") + "2000-01-06,,\n";
    let r = admit(raw.as_bytes()).unwrap();
    assert_eq!(r.no_quote_dates, vec![day("2000-01-04")]);
    assert_eq!(r.observations.len(), 2);
    assert_eq!(r.observations[0].session, day("2000-01-03"));
    assert_eq!(
        r.observations[0].prices["ALPHA"],
        BigDecimal::from_str("1.01").unwrap()
    );
    assert_eq!(
        r.observations[0].prices["BETA"],
        BigDecimal::from_str("2.02").unwrap()
    );
    assert_eq!(r.last_source_row, day("2000-01-06"));
    assert_eq!(r.source_sha256, digest(raw.as_bytes()));
}
#[test]
fn rejects_digest_mismatch_and_noncanonical_hash_case() {
    let raw = fixture("2000-01-04,,");
    for bad in ["0".repeat(64), digest(raw.as_bytes()).to_uppercase()] {
        assert!(
            admit_adjusted_close_csv(
                raw.as_bytes(),
                &bad,
                &symbols(),
                day("2000-01-03"),
                day("2000-01-05")
            )
            .is_err()
        );
    }
}
#[test]
fn rejects_partial_ragged_and_illegal_prices() {
    for row in [
        "2000-01-04,,2",
        "2000-01-04,",
        "2000-01-04,,,",
        "2000-01-04,0,0",
        "2000-01-04,NaN,2",
        "2000-01-04,Infinity,2",
        "2000-01-04,-1,2",
        "2000-01-04,0,2",
        "2000-01-04,bad,2",
        "2000-01-04,.+1,2",
    ] {
        assert!(admit(fixture(row).as_bytes()).is_err(), "{row}");
    }
}
#[test]
fn dates_strictly_increasing_and_canonical() {
    for date in [
        "2000-01-03",
        "2000-01-02",
        "20000104",
        "2000-1-4",
        "0000-01-04",
        "2000-02-30",
    ] {
        assert!(
            admit(fixture(&format!("{date},1,2")).as_bytes()).is_err(),
            "{date}"
        );
    }
}
#[test]
fn civil_dates_preserve_the_source_calendar_and_year_bounds() {
    let prefix = "Date,ALPHA,BETA\n0001-01-01,1,2\n2000-01-03,1,2\n2000-01-05,3,4\n";
    let valid = format!("{prefix}2000-02-29,5,6\n9999-12-31,7,8\n");
    assert_eq!(
        admit(valid.as_bytes()).unwrap().last_source_row,
        day("9999-12-31")
    );
    for invalid in [
        "2100-02-29",
        "2000-01-06T00:00:00",
        "2000-01-06 ",
        "+010000-01-01",
    ] {
        assert!(
            admit(format!("{prefix}{invalid},5,6\n").as_bytes()).is_err(),
            "{invalid}"
        );
    }
    // Dates outside the replay window still need validation, even before year one.
    let zero_year = valid.replace("0001-01-01", "0000-01-01");
    assert!(admit(zero_year.as_bytes()).is_err());
}

#[test]
fn missing_first_or_last_prices_cannot_qualify() {
    for raw in [
        "Date,ALPHA,BETA\n2000-01-03,1,2\n2000-01-04,3,4\n",
        "Date,ALPHA,BETA\n2000-01-03,,\n2000-01-04,1,2\n2000-01-05,3,4\n",
    ] {
        assert!(admit(raw.as_bytes()).is_err());
    }
}
#[test]
fn price_precision_exceeds_machine_decimal_and_floating_point() {
    let price = "0.123456789012345678901234567890123456789012345678900";
    let raw = fixture(&format!("2000-01-04,{price},1e-200"));
    let r = admit(raw.as_bytes()).unwrap();
    assert_eq!(
        r.observations[1].prices["ALPHA"],
        price.parse::<BigDecimal>().unwrap()
    );
    assert_eq!(
        r.observations[1].prices["BETA"],
        "1e-200".parse::<BigDecimal>().unwrap()
    );
}
#[test]
fn strict_csv_even_for_ignored_columns_and_rows() {
    let prefix = "Date,ALPHA,BETA,extra\n2000-01-03,1,2,note\n2000-01-05,3,4,note\n";
    for tail in [
        "2000-01-06,5,6,\"unterminated\n",
        "2000-01-06,5,6,\"closed\"garbage\n",
    ] {
        assert!(
            admit(format!("{prefix}{tail}").as_bytes()).is_err(),
            "{tail}"
        );
    }
    let valid = format!(
        "{prefix}2000-01-06,5,6,\"a comma, and an escaped \"\"quote\"\"\ninside a field\"\n"
    );
    assert!(admit(valid.as_bytes()).is_ok());
    // DictReader(strict=True) accepts quote characters *inside unquoted* fields.
    assert!(admit(format!("{prefix}2000-01-06,5,6,note\"content\n").as_bytes()).is_ok());
}
#[test]
fn invalid_headers_utf8_and_field_size() {
    let base = fixture("2000-01-04,,");
    for h in [
        "Date,ALPHA,ALPHA",
        "date,ALPHA,BETA",
        "Date,BETA",
        "\u{feff}Date,ALPHA,BETA",
        "\nDate,ALPHA,BETA",
    ] {
        assert!(
            admit(base.replacen("Date,ALPHA,BETA", h, 1).as_bytes()).is_err(),
            "{h}"
        );
    }
    let mut invalid = base.as_bytes().to_vec();
    invalid.extend_from_slice(b"2000-01-06,\xff,1\n");
    assert!(admit(&invalid).is_err());
    assert!(admit(format!("{base}2000-01-06,{},1\n", "1".repeat(131_073)).as_bytes()).is_err());
}

#[test]
fn familiar_unicode_decimal_digits_and_exponent_forms_remain_exact() {
    let raw = fixture("2000-01-04,  ١_２.०e+٠_١  ,１");
    let result = admit(raw.as_bytes()).unwrap();
    assert_eq!(
        result.observations[1].prices["ALPHA"],
        BigDecimal::from(120)
    );
    assert_eq!(result.observations[1].prices["BETA"], BigDecimal::from(1));
    let bad = fixture("2000-01-04,²,1"); // numeric character, but not a positional decimal digit
    assert!(admit(bad.as_bytes()).is_err());
}
