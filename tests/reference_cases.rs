use std::collections::{BTreeSet, HashSet};
use std::str::FromStr;

use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::Deserialize;
use serde_json::Value;
use world_tax::{
    DatabaseError, ProcessingError, Region, SellerStatus, TaxDatabase, TaxScenario, TaxType,
    TradeAgreementOverride, TransactionType, VatRate,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Place {
    country: String,
    region: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedRate {
    r#type: String,
    rate: String,
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    tags: Vec<String>,
    source: Place,
    destination: Place,
    transaction: TransactionType,
    digital: bool,
    seller_status: Option<SellerStatus>,
    resale_certificate: bool,
    vat_rate: Option<VatRate>,
    agreement: Option<String>,
    amount: String,
    expected_tax: Option<String>,
    expected_error: Option<String>,
    expected_rates: Option<Vec<ExpectedRate>>,
    source_url: String,
    checked: String,
    note: String,
}

fn read(name: &str) -> String {
    let path = format!("{}/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn region(place: &Place) -> Result<Region, String> {
    Region::new(place.country.clone(), place.region.clone()).map_err(|e| e.to_string())
}

fn scenario(case: &Case) -> Result<TaxScenario, String> {
    let mut s = TaxScenario::new(
        region(&case.source)?,
        region(&case.destination)?,
        case.transaction.clone(),
    );
    s.is_digital_product_or_service = case.digital;
    s.has_resale_certificate = case.resale_certificate;
    s.vat_rate.clone_from(&case.vat_rate);
    s.seller_status = case.seller_status;
    s.trade_agreement_override = case.agreement.as_deref().map(|a| match a {
        "none" => TradeAgreementOverride::NoAgreement,
        name => TradeAgreementOverride::UseAgreement(name.to_string()),
    });
    Ok(s)
}

fn error_name(err: &ProcessingError) -> String {
    match err {
        ProcessingError::SellerStatusRequired => "seller_status_required".to_string(),
        ProcessingError::DatabaseError(DatabaseError::RegionNotFound(_)) => {
            "region_not_found".to_string()
        }
        ProcessingError::DatabaseError(DatabaseError::CountryNotFound(_)) => {
            "country_not_found".to_string()
        }
        other => format!("{other:?}"),
    }
}

fn tax_type_name(tax_type: &TaxType) -> &'static str {
    match tax_type {
        TaxType::VAT(_) => "vat",
        TaxType::GST => "gst",
        TaxType::HST => "hst",
        TaxType::PST => "pst",
        TaxType::QST => "qst",
        TaxType::StateSalesTax => "state_sales_tax",
        TaxType::Levy(_) => "levy",
    }
}

fn line_name(tax_type: &TaxType) -> Option<String> {
    match tax_type {
        TaxType::Levy(name) => Some(name.clone()),
        _ => None,
    }
}

fn is_iso_date(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    let [y, m, d] = parts.as_slice() else {
        return false;
    };
    let num = |p: &str, len: usize| {
        (p.len() == len && p.bytes().all(|b| b.is_ascii_digit())).then(|| p.parse::<u32>().ok())
    };
    matches!(
        (num(y, 4), num(m, 2), num(d, 2)),
        (Some(Some(_)), Some(Some(1..=12)), Some(Some(1..=31)))
    )
}

fn structure_errors(case: &Case) -> Vec<String> {
    let mut errors = Vec::new();
    if !case.source_url.starts_with("https://") {
        errors.push(format!("source_url is not https: {}", case.source_url));
    }
    if !is_iso_date(&case.checked) {
        errors.push(format!("checked is not YYYY-MM-DD: {}", case.checked));
    }
    if case.expected_tax.is_some() == case.expected_error.is_some() {
        errors.push("needs exactly one of expected_tax and expected_error".to_string());
    }
    if case.tags.is_empty() {
        errors.push("tags is empty".to_string());
    }
    if case.note.trim().is_empty() {
        errors.push("note is empty".to_string());
    }
    for country in case.tags.iter().filter_map(|t| t.strip_prefix("digital-")) {
        if case.destination.country != country
            || !case.digital
            || case.transaction != TransactionType::B2C
        {
            errors.push(format!(
                "tag digital-{country} needs a B2C digital sale into {country}"
            ));
        }
    }
    for country in case
        .tags
        .iter()
        .filter_map(|t| t.strip_prefix("below-threshold-"))
    {
        if case.destination.country != country
            || !case.digital
            || case.transaction != TransactionType::B2C
            || case.seller_status != Some(SellerStatus::BelowThreshold)
        {
            errors.push(format!(
                "tag below-threshold-{country} needs a B2C digital sale into {country} below the threshold"
            ));
        }
    }
    for country in case.tags.iter().filter_map(|t| t.strip_prefix("levy-")) {
        if case.source.country != country
            || case.destination.country != country
            || case.transaction != TransactionType::B2C
        {
            errors.push(format!(
                "tag levy-{country} needs a domestic B2C sale in {country}"
            ));
        }
    }
    errors
}

fn check_rates(case: &Case, s: &TaxScenario, db: &TaxDatabase) -> Option<String> {
    let expected = case.expected_rates.as_ref()?;
    type Line = (String, Option<Decimal>, Option<String>);
    let want: Vec<Line> = expected
        .iter()
        .map(|r| {
            let rate = Decimal::from_str(&r.rate).ok().map(|d| d.normalize());
            (r.r#type.clone(), rate, r.name.clone())
        })
        .collect();
    let got: Vec<Line> = match s.get_rates(db) {
        Ok(rates) => rates
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let rate = Decimal::from_f64(r.rate).map(|d| d.normalize());
                // The name is compared only where the case states one
                let name = line_name(&r.tax_type)
                    .filter(|_| expected.get(i).is_some_and(|e| e.name.is_some()));
                (tax_type_name(&r.tax_type).to_string(), rate, name)
            })
            .collect(),
        Err(e) => return Some(format!("rates: expected {want:?}, got error {e:?}")),
    };
    (want != got).then(|| format!("rates: expected {want:?}, got {got:?}"))
}

fn check_case(case: &Case, db: &TaxDatabase) -> Vec<String> {
    let mut failures = Vec::new();
    let s = match scenario(case) {
        Ok(s) => s,
        Err(e) => return vec![format!("scenario: {e}")],
    };
    let Ok(amount) = Decimal::from_str(&case.amount) else {
        return vec![format!("amount is not a decimal: {}", case.amount)];
    };

    let result = s
        .calculate_tax_decimal(amount, db)
        .map(|t| t.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero));
    let float_result = amount
        .to_f64()
        .ok_or_else(|| "amount does not fit f64".to_string())
        .and_then(|a| s.calculate_tax(a, db).map_err(|e| error_name(&e)));

    match (&case.expected_tax, &case.expected_error, &result) {
        (Some(want), _, Ok(got)) => match Decimal::from_str(want) {
            Ok(want) if want == *got => {}
            Ok(want) => failures.push(format!("tax: expected {want}, got {got}")),
            Err(_) => failures.push(format!("expected_tax is not a decimal: {want}")),
        },
        (Some(want), _, Err(e)) => failures.push(format!("tax: expected {want}, got error {e:?}")),
        (None, Some(want), Ok(got)) => failures.push(format!("expected error {want}, got {got}")),
        (None, Some(want), Err(e)) if error_name(e) != *want => {
            failures.push(format!("expected error {want}, got {}", error_name(e)));
        }
        _ => {}
    }

    match (&result, &float_result) {
        (Ok(dec), Ok(float)) if dec.to_f64() != Some(*float) => {
            failures.push(format!("calculate_tax gave {float}, decimal gave {dec}"));
        }
        (Ok(dec), Err(e)) => {
            failures.push(format!("calculate_tax failed ({e}), decimal gave {dec}"));
        }
        (Err(e), Ok(float)) => failures.push(format!(
            "calculate_tax gave {float}, decimal failed ({})",
            error_name(e)
        )),
        _ => {}
    }

    failures.extend(check_rates(case, &s, db));
    failures
}

fn required_tags() -> BTreeSet<String> {
    let mut tags: BTreeSet<String> = [
        "eu-b2b",
        "eu-b2c-below",
        "eu-b2c-above",
        "eu-digital",
        "eu-goods",
        "us-in-state",
        "us-interstate-above",
        "us-interstate-below",
        "us-b2b-certificate",
        "gcc",
        "thailand",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    for region in [
        "ab", "bc", "mb", "nb", "nl", "ns", "nt", "nu", "on", "pe", "qc", "sk", "yt",
    ] {
        tags.insert(format!("ca-{region}"));
    }

    let rates: Value = serde_json::from_str(&read("vat_rates.json")).expect("parse vat_rates.json");
    for (code, country) in rates.as_object().expect("vat_rates.json is an object") {
        let flag = &country["foreign_seller_digital"];
        if !flag.is_null() {
            tags.insert(format!("digital-{code}"));
        }
        if flag["rule"] == "threshold_based" {
            tags.insert(format!("below-threshold-{code}"));
        }
        if country["levies"].as_array().is_some_and(|l| !l.is_empty()) {
            tags.insert(format!("levy-{code}"));
        }
    }
    tags
}

#[test]
fn reference_cases() {
    let cases: Vec<Case> = serde_json::from_str(&read("tests/reference_cases.json"))
        .unwrap_or_else(|e| panic!("parse tests/reference_cases.json: {e}"));
    let db = TaxDatabase::new().expect("embedded data parses");

    let mut failures = Vec::new();
    let mut ids = HashSet::new();
    for case in &cases {
        if !ids.insert(case.id.as_str()) {
            failures.push(format!("{}: duplicate id", case.id));
        }
        for error in structure_errors(case)
            .into_iter()
            .chain(check_case(case, &db))
        {
            failures.push(format!("{}: {error}", case.id));
        }
    }

    let present: BTreeSet<&str> = cases
        .iter()
        .flat_map(|c| c.tags.iter().map(String::as_str))
        .collect();
    let missing: Vec<String> = required_tags()
        .into_iter()
        .filter(|t| !present.contains(t.as_str()))
        .collect();

    let mut report = Vec::new();
    if !failures.is_empty() {
        report.push(format!(
            "{} case failure(s):\n  {}",
            failures.len(),
            failures.join("\n  ")
        ));
    }
    if !missing.is_empty() {
        report.push(format!(
            "{} missing required tag(s): {}",
            missing.len(),
            missing.join(", ")
        ));
    }
    assert!(
        report.is_empty(),
        "{} cases checked\n{}",
        cases.len(),
        report.join("\n")
    );
}
