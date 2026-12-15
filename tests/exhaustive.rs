use std::collections::BTreeSet;

use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use rust_decimal::{Decimal, RoundingStrategy};
use rust_decimal_macros::dec;
use world_tax::{
    DatabaseError, ProcessingError, Region, SellerStatus, TaxDatabase, TaxScenario, TransactionType,
};

const MAX_PRINTED: usize = 20;

struct Location {
    region: Region,
    unknown: bool,
    max_rate: Decimal,
}

fn unknown_codes() -> BTreeSet<String> {
    let path = format!("{}/rate_overrides.json", env!("CARGO_MANIFEST_DIR"));
    let data = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let json: serde_json::Value =
        serde_json::from_str(&data).unwrap_or_else(|e| panic!("parse {path}: {e}"));
    json["unknown"]
        .as_object()
        .expect("rate_overrides.json has an `unknown` object")
        .keys()
        .cloned()
        .collect()
}

fn standard_rate(db: &TaxDatabase, region: &Region) -> Decimal {
    db.get_rate(&region.country, region.region.as_deref(), None)
        .map_or(Decimal::ZERO, |lines| {
            lines
                .iter()
                .map(|l| Decimal::from_f64(l.rate).expect("rate fits a Decimal"))
                .sum()
        })
}

fn locations(db: &TaxDatabase) -> Vec<Location> {
    let mut regions = Vec::new();
    for code in db.country_codes() {
        regions.push((code.to_string(), None));
        let country = db.get_country(code).expect("listed code loads");
        if let Some(states) = &country.states {
            let mut codes: Vec<&String> = states.keys().collect();
            codes.sort();
            regions.extend(
                codes
                    .into_iter()
                    .map(|s| (code.to_string(), Some(s.clone()))),
            );
        }
    }
    let unknown = unknown_codes();
    regions.extend(unknown.iter().map(|c| (c.clone(), None)));

    regions
        .into_iter()
        .map(|(country, region)| {
            let region = Region { country, region };
            Location {
                unknown: unknown.contains(&region.country),
                max_rate: standard_rate(db, &region),
                region,
            }
        })
        .collect()
}

fn describe(region: &Region) -> String {
    match &region.region {
        Some(r) => r.clone(),
        None => region.country.clone(),
    }
}

/// Returns why the result is not allowed, or `None` if it is.
fn check_result(
    result: &Result<Decimal, ProcessingError>,
    src: &Location,
    dst: &Location,
    scenario: &TaxScenario,
    amount: Decimal,
) -> Option<String> {
    let domestic = scenario.is_same_country() && scenario.is_same_state();
    let any_unknown = src.unknown || dst.unknown;
    let any_bare_federal = [&src.region, &dst.region]
        .iter()
        .any(|r| matches!(r.country.as_str(), "US" | "CA") && r.region.is_none());

    match result {
        Ok(tax) => {
            let bound = amount.abs() * src.max_rate.max(dst.max_rate);
            if amount.is_sign_positive() && *tax < Decimal::ZERO {
                Some(format!("negative tax {tax}"))
            } else if amount.is_sign_negative() && *tax > Decimal::ZERO {
                Some(format!("positive tax {tax} on a negative amount"))
            } else if tax.abs() > bound {
                Some(format!("tax {tax} exceeds bound {bound}"))
            } else {
                None
            }
        }
        Err(ProcessingError::DatabaseError(DatabaseError::CountryNotFound(_))) if any_unknown => {
            None
        }
        Err(ProcessingError::DatabaseError(DatabaseError::RegionNotFound(_)))
            if any_bare_federal =>
        {
            None
        }
        Err(ProcessingError::SellerStatusRequired)
            if scenario.seller_status.is_none() && !domestic =>
        {
            None
        }
        Err(e) => Some(format!("unexpected error {e:?}")),
    }
}

fn check_agreement(
    f64_result: &Result<f64, ProcessingError>,
    decimal_result: &Result<Decimal, ProcessingError>,
) -> Option<String> {
    match (f64_result, decimal_result) {
        (Ok(f), Ok(d)) => {
            let rounded = d.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
            let decimal_cents = (rounded * dec!(100)).to_i64();
            #[allow(clippy::cast_possible_truncation)]
            let f64_cents = (f * 100.0).round() as i64;
            (decimal_cents != Some(f64_cents))
                .then(|| format!("f64 {f} and Decimal {rounded} differ"))
        }
        (Err(a), Err(b)) if format!("{a:?}") == format!("{b:?}") => None,
        (a, b) => Some(format!("f64 {a:?} and Decimal {b:?} differ")),
    }
}

#[test]
fn every_pair_gives_an_allowed_outcome() {
    let db = TaxDatabase::new().unwrap();
    let locations = locations(&db);
    let statuses = [
        None,
        Some(SellerStatus::AboveThreshold),
        Some(SellerStatus::BelowThreshold),
    ];
    let amounts = [(100.0_f64, dec!(100)), (-37.45_f64, dec!(-37.45))];

    let mut failures = Vec::new();
    let mut scenarios = 0_usize;

    for dst in &locations {
        for src in &locations {
            for transaction_type in [TransactionType::B2B, TransactionType::B2C] {
                for digital in [false, true] {
                    for status in statuses {
                        let mut scenario = TaxScenario::new(
                            src.region.clone(),
                            dst.region.clone(),
                            transaction_type.clone(),
                        );
                        scenario.is_digital_product_or_service = digital;
                        scenario.seller_status = status;
                        scenarios += 1;

                        for (amount_f64, amount) in amounts {
                            let decimal_result = scenario.calculate_tax_decimal(amount, &db);
                            let f64_result = scenario.calculate_tax(amount_f64, &db);
                            let problem =
                                check_result(&decimal_result, src, dst, &scenario, amount)
                                    .or_else(|| check_agreement(&f64_result, &decimal_result));
                            if let Some(problem) = problem {
                                failures.push(format!(
                                    "{} -> {} {transaction_type:?} digital={digital} \
                                     status={status:?} amount={amount}: {problem}",
                                    describe(&src.region),
                                    describe(&dst.region),
                                ));
                            }
                        }
                    }
                }
            }
        }
    }

    println!(
        "{} locations, {} pairs, {scenarios} scenarios",
        locations.len(),
        locations.len() * locations.len()
    );
    assert!(
        failures.is_empty(),
        "{} failures, first {}:\n{}",
        failures.len(),
        failures.len().min(MAX_PRINTED),
        failures[..failures.len().min(MAX_PRINTED)].join("\n")
    );
}
