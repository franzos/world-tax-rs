use std::collections::BTreeSet;

use rust_iso3166::ALL_ALPHA2;
use serde_json::Value;
use world_tax::{DatabaseError, TaxCalculationType, TaxDatabase};

fn read_json(name: &str) -> Value {
    let path = format!("{}/{name}", env!("CARGO_MANIFEST_DIR"));
    let data = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    serde_json::from_str(&data).unwrap_or_else(|e| panic!("parse {path}: {e}"))
}

fn unknown_codes() -> BTreeSet<String> {
    read_json("rate_overrides.json")["unknown"]
        .as_object()
        .expect("rate_overrides.json has an `unknown` object")
        .keys()
        .cloned()
        .collect()
}

fn has_https_source(entry: &Value) -> bool {
    entry["source"]["url"]
        .as_str()
        .is_some_and(|url| url.starts_with("https://"))
}

#[test]
fn every_iso_code_is_covered_exactly_once() {
    let db = TaxDatabase::new().unwrap();
    let data: BTreeSet<&str> = db.country_codes().into_iter().collect();
    let unknown = unknown_codes();

    let missing: Vec<&str> = ALL_ALPHA2
        .iter()
        .copied()
        .filter(|c| !data.contains(c) && !unknown.contains(*c))
        .collect();
    let both: Vec<&str> = unknown
        .iter()
        .map(String::as_str)
        .filter(|c| data.contains(c))
        .collect();
    let not_iso: Vec<&str> = unknown
        .iter()
        .map(String::as_str)
        .filter(|c| !ALL_ALPHA2.contains(c))
        .collect();

    assert!(
        missing.is_empty(),
        "ISO codes in neither the data nor `unknown`: {missing:?}"
    );
    assert!(
        both.is_empty(),
        "codes in both the data and `unknown`: {both:?}"
    );
    assert!(
        not_iso.is_empty(),
        "`unknown` codes that are not ISO 3166-1: {not_iso:?}"
    );
}

#[test]
fn unknown_codes_are_not_found_and_data_codes_load() {
    let db = TaxDatabase::new().unwrap();

    let found: Vec<String> = unknown_codes()
        .into_iter()
        .filter(|c| !matches!(db.get_country(c), Err(DatabaseError::CountryNotFound(_))))
        .collect();
    assert!(
        found.is_empty(),
        "`unknown` codes that do not return CountryNotFound: {found:?}"
    );

    let codes = db.country_codes();
    let not_loaded: Vec<&str> = ALL_ALPHA2
        .iter()
        .copied()
        .filter(|c| codes.contains(c) && db.get_country(c).is_err())
        .collect();
    assert!(
        not_loaded.is_empty(),
        "ISO codes in the data that fail to load: {not_loaded:?}"
    );
}

#[test]
fn every_entry_has_a_source() {
    let rates = read_json("vat_rates.json");
    let mut missing = Vec::new();

    for (code, country) in rates.as_object().expect("vat_rates.json is an object") {
        if !has_https_source(country) {
            missing.push(code.clone());
        }
        if let Some(states) = country["states"].as_object() {
            for (state, entry) in states {
                if !has_https_source(entry) {
                    missing.push(state.clone());
                }
            }
        }
        let flag = &country["foreign_seller_digital"];
        if !flag.is_null() && (flag["rule"].as_str().is_none() || !has_https_source(flag)) {
            missing.push(format!("{code} foreign_seller_digital"));
        }
    }

    assert!(
        missing.is_empty(),
        "entries without an https source (or flag without a rule): {missing:?}"
    );
}

#[test]
fn every_levy_is_complete() {
    let rates = read_json("vat_rates.json");
    let mut bad = Vec::new();

    for (code, country) in rates.as_object().expect("vat_rates.json is an object") {
        let Some(levies) = country["levies"].as_array() else {
            continue;
        };
        for levy in levies {
            let name_ok = levy["name"].as_str().is_some_and(|n| !n.trim().is_empty());
            let rate_ok = levy["rate"].as_f64().is_some_and(|r| r > 0.0 && r < 1.0);
            let base_ok = matches!(levy["base"].as_str(), Some("price" | "tax"));
            if !(name_ok && rate_ok && base_ok && has_https_source(levy)) {
                bad.push(format!("{code}: {levy}"));
            }
        }
    }

    assert!(
        bad.is_empty(),
        "levies without a name, a rate in (0, 1), a base or an https source: {bad:?}"
    );
}

#[test]
fn threshold_rules_have_both_concrete_branches() {
    let db = TaxDatabase::new().unwrap();
    let concrete = |branch: &Option<TaxCalculationType>| {
        branch
            .as_ref()
            .is_some_and(|t| *t != TaxCalculationType::ThresholdBased)
    };
    let mut bad = Vec::new();

    for (id, agreement) in &db.trade_agreements {
        let rules = [
            ("internal_b2b", &agreement.tax_rules.internal_b2b),
            ("internal_b2c", &agreement.tax_rules.internal_b2c),
        ];
        for (name, rule) in rules {
            let Some(rule) = rule else { continue };
            if rule.r#type == TaxCalculationType::ThresholdBased
                && !(concrete(&rule.below_threshold) && concrete(&rule.above_threshold))
            {
                bad.push(format!("{id}.{name}"));
            }
        }
    }
    bad.sort();

    assert!(
        bad.is_empty(),
        "threshold_based rules missing a branch or nesting threshold_based: {bad:?}"
    );
}

#[test]
fn canada_has_thirteen_regions() {
    let db = TaxDatabase::new().unwrap();
    let ca = db.get_country("CA").unwrap();
    let regions: BTreeSet<&str> = ca
        .states
        .as_ref()
        .map(|s| s.keys().map(String::as_str).collect())
        .unwrap_or_default();
    let expected: BTreeSet<&str> = [
        "CA-AB", "CA-BC", "CA-MB", "CA-NB", "CA-NL", "CA-NS", "CA-NT", "CA-NU", "CA-ON", "CA-PE",
        "CA-QC", "CA-SK", "CA-YT",
    ]
    .into_iter()
    .collect();

    assert_eq!(regions, expected);
}
