//! Tax rate provider and database functionality.
//!
//! This module provides the core functionality for accessing tax rates,
//! trade agreements, and calculating applicable tax rates for different
//! jurisdictions. It manages the loading and querying of tax-related data
//! from JSON sources.

use log::debug;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use rust_decimal::Decimal;
use std::collections::HashMap;

use super::types::{Country, LevyBase, TaxSystemType, TaxType, VatRate};
use crate::{
    errors::DatabaseError,
    types::{TaxRate, TradeAgreement},
};

/// Database containing tax rates and trade agreements for different jurisdictions.
///
/// The database is initialized from JSON files containing country-specific tax rates
/// and international trade agreements.
pub struct TaxDatabase {
    /// Map of country codes to their tax information
    countries: HashMap<String, Country>,
    /// Map of trade agreement identifiers to their details
    pub trade_agreements: HashMap<String, TradeAgreement>,
}

impl TaxDatabase {
    /// Creates a new TaxDatabase instance using embedded JSON data.
    ///
    /// # Examples
    ///
    /// ```
    /// use world_tax::provider::TaxDatabase;
    ///
    /// let db = TaxDatabase::new().expect("Failed to initialize tax database");
    /// ```
    ///
    /// # Errors
    ///
    /// Returns an error if the embedded JSON data cannot be parsed.
    pub fn new() -> Result<Self, serde_json::Error> {
        let countries = include_str!("../vat_rates.json");
        let trade_agreements = include_str!("../trade_agreements.json");

        Self::from_json(countries, trade_agreements)
    }

    /// Creates a new TaxDatabase instance from JSON strings.
    ///
    /// # Arguments
    ///
    /// * `countries_json` - JSON string containing country tax rates
    /// * `trade_agreements_json` - JSON string containing trade agreements
    ///
    /// # Errors
    ///
    /// Returns an error if either JSON string cannot be parsed.
    pub fn from_json(
        countries_json: &str,
        trade_agreements_json: &str,
    ) -> Result<Self, serde_json::Error> {
        let countries: HashMap<String, Country> = serde_json::from_str(countries_json)?;
        let trade_agreements: HashMap<String, TradeAgreement> =
            serde_json::from_str(trade_agreements_json)?;
        Ok(Self {
            countries,
            trade_agreements,
        })
    }

    /// Creates a new TaxDatabase instance from JSON files.
    ///
    /// # Arguments
    ///
    /// * `rates_path` - Path to the file containing country tax rates
    /// * `agreements_path` - Path to the file containing trade agreements
    ///
    /// # Errors
    ///
    /// Returns an error if either file cannot be read or parsed.
    pub fn from_files(
        rates_path: &str,
        agreements_path: &str,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let rates_data = std::fs::read_to_string(rates_path)?;
        let agreements_data = std::fs::read_to_string(agreements_path)?;

        let countries = serde_json::from_str(&rates_data)?;
        let trade_agreements = serde_json::from_str(&agreements_data)?;

        Ok(Self {
            countries,
            trade_agreements,
        })
    }

    /// Retrieves the federal-level trade agreement for a country.
    ///
    /// # Arguments
    ///
    /// * `country` - The country code to look up
    ///
    /// # Returns
    ///
    /// Returns the trade agreement if one exists at the federal level for the country.
    pub fn get_federal_rule(&self, country: &str) -> Option<TradeAgreement> {
        let rule = self.trade_agreements.get(country);
        if let Some(rule) = rule {
            if rule.is_federal() {
                Some(rule.clone())
            } else {
                None
            }
        } else {
            None
        }
    }

    /// Finds an international trade agreement between two countries.
    ///
    /// # Arguments
    ///
    /// * `source` - The source country code
    /// * `dest` - The destination country code
    ///
    /// # Returns
    ///
    /// Returns the trade agreement if one exists between the two countries.
    pub fn get_international_rule(&self, source: &str, dest: &str) -> Option<TradeAgreement> {
        for agreement in self.trade_agreements.values() {
            if agreement.members.contains(&source.to_string())
                && agreement.members.contains(&dest.to_string())
                && agreement.is_international()
            {
                return Some(agreement.clone());
            }
        }
        None
    }

    /// Retrieves tax information for a specific country.
    ///
    /// # Arguments
    ///
    /// * `code` - The country code to look up
    ///
    /// # Errors
    ///
    /// Returns `DatabaseError::CountryNotFound` if the country code is not found.
    pub fn get_country(&self, code: &str) -> Result<&Country, DatabaseError> {
        let country = self.countries.get(code);
        if let Some(country) = country {
            Ok(country)
        } else {
            Err(DatabaseError::CountryNotFound(code.to_string()))
        }
    }

    /// Returns the country codes in the database, sorted.
    pub fn country_codes(&self) -> Vec<&str> {
        let mut codes: Vec<&str> = self.countries.keys().map(String::as_str).collect();
        codes.sort_unstable();
        codes
    }

    /// Retrieves a specific trade agreement by ID.
    ///
    /// # Arguments
    ///
    /// * `rule_id` - The identifier of the trade agreement
    ///
    /// # Errors
    ///
    /// Returns `DatabaseError::TradeAgreementNotFound` if the agreement is not found.
    pub fn get_rule(&self, rule_id: &str) -> Result<TradeAgreement, DatabaseError> {
        let rule = self.trade_agreements.get(rule_id);
        if let Some(rule) = rule {
            Ok(rule.clone())
        } else {
            Err(DatabaseError::TradeAgreementNotFound(rule_id.to_string()))
        }
    }

    /// Retrieves applicable tax rates for a jurisdiction.
    ///
    /// # Arguments
    ///
    /// * `country` - The country code
    /// * `region` - Optional region/state/province code  
    /// * `vat_rate` - Optional specific VAT rate to apply
    ///
    /// # Returns
    ///
    /// Returns a vector of applicable tax rates for the jurisdiction. A positive VAT line is
    /// followed by one `TaxType::Levy` line per levy of the country, its rate a fraction of
    /// the net price.
    ///
    /// # Errors
    ///
    /// Returns:
    /// - `DatabaseError::CountryNotFound` if the country is not found
    /// - `DatabaseError::VatRateNotFound` if a VAT rate was requested but not found
    /// - `DatabaseError::RegionNotFound` for a US or Canadian lookup without a region code
    ///
    /// # Examples
    ///
    /// ```
    /// # use world_tax::provider::TaxDatabase;
    /// # use world_tax::types::VatRate;
    /// # let db = TaxDatabase::new().unwrap();
    ///
    /// // Get standard VAT rate for France
    /// let rates = db.get_rate("FR", None, Some(&VatRate::Standard)).unwrap();
    ///
    /// // Get state sales tax for California, US
    /// let us_rates = db.get_rate("US", Some("US-CA"), None).unwrap();
    /// ```
    pub fn get_rate(
        &self,
        country: &str,
        region: Option<&str>,
        vat_rate: Option<&VatRate>,
    ) -> Result<Vec<TaxRate>, DatabaseError> {
        let country_data = self.get_country(country)?;
        let mut rates = Vec::new();

        // Sales tax is levied by the states only
        if country == "US" {
            let region_code =
                region.ok_or_else(|| DatabaseError::RegionNotFound(country.to_string()))?;
            // States absent from the data (e.g. US-OR) levy no sales tax
            let state = country_data
                .states
                .as_ref()
                .and_then(|s| s.get(region_code));
            if let Some(state) = state.filter(|s| s.standard_rate > 0.0) {
                rates.push(TaxRate {
                    rate: state.standard_rate,
                    tax_type: TaxType::StateSalesTax,
                    compound: false,
                });
            }
            return Ok(rates);
        }

        match country_data.tax_type {
            TaxSystemType::Gst => {
                // With provincial taxes the rate depends on the province
                if country_data.states.is_some() && region.is_none() {
                    return Err(DatabaseError::RegionNotFound(country.to_string()));
                }
                let state = region.and_then(|code| country_data.states.as_ref()?.get(code));
                let line = |rate, tax_type| TaxRate {
                    rate,
                    tax_type,
                    compound: false,
                };
                let gst = line(country_data.standard_rate, TaxType::GST);
                match state.map(|s| (&s.tax_type, s.standard_rate)) {
                    // HST holds the combined federal and provincial rate.
                    Some((TaxSystemType::Hst, rate)) => rates.push(line(rate, TaxType::HST)),
                    Some((TaxSystemType::Pst, rate)) => {
                        rates.extend([gst, line(rate, TaxType::PST)]);
                    }
                    Some((TaxSystemType::Qst, rate)) => {
                        rates.extend([gst, line(rate, TaxType::QST)]);
                    }
                    _ => rates.push(gst),
                }
            }
            TaxSystemType::Vat => self.handle_vat_rates(country_data, vat_rate, &mut rates)?,
            TaxSystemType::Pst | TaxSystemType::Hst | TaxSystemType::Qst | TaxSystemType::None => {
                debug!("No country-level tax system for {country}");
            }
        }

        if rates.is_empty() {
            if matches!(country_data.tax_type, TaxSystemType::Vat) {
                Err(DatabaseError::VatRateNotFound(
                    vat_rate.unwrap_or(&VatRate::Standard).to_string(),
                ))
            } else {
                Ok(rates)
            }
        } else {
            Ok(rates)
        }
    }

    fn handle_vat_rates(
        &self,
        country: &Country,
        vat_rate: Option<&VatRate>,
        rates: &mut Vec<TaxRate>,
    ) -> Result<(), DatabaseError> {
        let rate_type = vat_rate.unwrap_or(&VatRate::Standard);
        let rate = match rate_type {
            VatRate::Standard => Some(country.standard_rate),
            VatRate::Reduced => country.reduced_rate,
            VatRate::ReducedAlt => country.reduced_rate_alt,
            VatRate::SuperReduced => country.super_reduced_rate,
            VatRate::Zero | VatRate::Exempt | VatRate::ReverseCharge => Some(0.0),
        };

        if let Some(rate_value) = rate {
            rates.push(TaxRate {
                rate: rate_value,
                tax_type: TaxType::VAT(rate_type.clone()),
                compound: false,
            });
            let positive = matches!(
                rate_type,
                VatRate::Standard | VatRate::Reduced | VatRate::ReducedAlt | VatRate::SuperReduced
            );
            if positive {
                rates.extend(country.levies.iter().flatten().map(|levy| TaxRate {
                    rate: match levy.base {
                        LevyBase::Price => levy.rate,
                        LevyBase::Tax => decimal_product(levy.rate, rate_value),
                    },
                    tax_type: TaxType::Levy(levy.name.clone()),
                    compound: false,
                }));
            }
        }
        Ok(())
    }
}

/// Multiplies two rates in `Decimal`, so 0.175 * 0.1 gives 0.0175 instead of 0.017499999999999998.
fn decimal_product(a: f64, b: f64) -> f64 {
    Decimal::from_f64(a)
        .zip(Decimal::from_f64(b))
        .and_then(|(a, b)| a.checked_mul(b))
        .and_then(|p| p.to_f64())
        // Out-of-range or non-finite input falls back to the f64 product
        .unwrap_or(a * b)
}
