//! Tax calculation types and structures.
//!
//! This module contains the core types used for tax calculations across different
//! tax systems including VAT, GST, HST, and other regional tax schemes. It provides
//! the fundamental data structures and enums needed to represent tax scenarios,
//! trade agreements, and calculation rules.

use crate::errors::{InputValidationError, ProcessingError};
use log::debug;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;
use strum_macros::Display;
use typeshare::typeshare;

/// Represents different types of tax systems used globally.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaxSystemType {
    /// Value Added Tax - Common in EU and many other countries
    Vat,
    /// Goods and Services Tax
    Gst,
    /// Provincial Sales Tax (Canadian)
    Pst,
    /// Harmonized Sales Tax (Canadian)
    Hst,
    /// Quebec Sales Tax
    Qst,
    /// No tax system applicable
    None,
}

/// Defines the type of transaction between parties.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransactionType {
    /// Business to Business transaction
    B2B,
    /// Business to Consumer transaction
    B2C,
}

/// Specifies how tax should be calculated for a given transaction.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaxCalculationType {
    /// Use the seller's (origin) tax rate
    Origin,
    /// Use the buyer's (destination) tax rate
    Destination,
    /// Buyer pays tax in their country
    ReverseCharge,
    /// Tax applies but at zero rate
    ZeroRated,
    /// No tax applies
    Exempt,
    /// Tax status unknown
    None,
    /// Calculation depends on the seller's threshold status
    ThresholdBased,
}

/// Represents different types of taxes that can be applied.
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", content = "content")]
#[serde(rename_all = "snake_case")]
pub enum TaxType {
    /// Value Added Tax with specific rate
    VAT(VatRate),
    /// Goods and Services Tax
    GST,
    /// Harmonized Sales Tax
    HST,
    /// Provincial Sales Tax
    PST,
    /// Quebec Sales Tax
    QST,
    /// US State Sales Tax
    StateSalesTax,
    /// Levy charged next to VAT, carrying the levy's name
    Levy(String),
}

/// Different rates that can be applied for Value Added Tax.
#[typeshare]
#[derive(Debug, Clone, Display, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum VatRate {
    /// Standard VAT rate
    Standard,
    /// Reduced VAT rate
    Reduced,
    /// Alternative reduced VAT rate
    ReducedAlt,
    /// Super-reduced VAT rate
    SuperReduced,
    /// Zero-rated goods/services
    Zero,
    /// VAT exempt
    Exempt,
    /// Reverse charge applies
    ReverseCharge,
}

/// Defines the type of trade agreement between regions.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TradeAgreementType {
    /// Agreement between multiple countries in a customs union (e.g., EU)
    CustomsUnion,
    /// Agreement between states within a federal system
    FederalState,
}

/// Seller's position relative to the destination's registration threshold.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SellerStatus {
    /// Above the threshold, or registered in the destination
    AboveThreshold,
    /// Below the threshold and not registered in the destination
    BelowThreshold,
}

/// Override options for trade agreement application.
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
pub enum TradeAgreementOverride {
    /// Explicitly use a specific agreement (e.g., "EU", "USMCA")
    UseAgreement(String),
    /// Force no trade agreement to be applied
    NoAgreement,
}

/// Represents a trade agreement between regions or states.
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeAgreement {
    /// Name of the trade agreement
    pub name: String,
    /// Type of the trade agreement
    pub r#type: TradeAgreementType,
    /// List of member regions/states
    pub members: Vec<String>,
    /// Tax rules under this agreement
    pub tax_rules: TaxRules,
}

impl TradeAgreement {
    /// Returns true if this is a federal-level agreement
    pub fn is_federal(&self) -> bool {
        self.r#type == TradeAgreementType::FederalState
    }

    /// Returns true if this is an international agreement
    pub fn is_international(&self) -> bool {
        self.r#type == TradeAgreementType::CustomsUnion
    }
}

/// Tax calculation rule, optionally resolved by the seller's threshold status.
///
/// The threshold fields document the seller's annual sales threshold the rule refers to;
/// they are never compared against a transaction amount.
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaxRuleConfig {
    /// Tax calculation type; `threshold_based` selects a branch by seller status
    pub r#type: TaxCalculationType,
    /// Tax calculation type for a seller below the threshold
    pub below_threshold: Option<TaxCalculationType>,
    /// Tax calculation type for a seller above the threshold or registered in the destination
    pub above_threshold: Option<TaxCalculationType>,
    /// Seller's annual sales threshold
    pub threshold: Option<u32>,
    /// Currency of the threshold
    pub threshold_currency: Option<String>,
    /// What the threshold measures
    pub threshold_note: Option<String>,
    /// Whether a resale certificate is required for special treatment
    pub requires_resale_certificate: Option<bool>,
}

impl TaxRuleConfig {
    /// Resolves the rule to a calculation type.
    ///
    /// A `threshold_based` rule gives `above_threshold` or `below_threshold` by seller status,
    /// and `Destination` if that branch is missing. Any other rule type is returned as is.
    ///
    /// # Errors
    ///
    /// Returns `ProcessingError::SellerStatusRequired` for a `threshold_based` rule when
    /// `seller_status` is `None`.
    pub fn resolve(
        &self,
        seller_status: Option<SellerStatus>,
    ) -> Result<TaxCalculationType, ProcessingError> {
        if self.r#type != TaxCalculationType::ThresholdBased {
            return Ok(self.r#type.clone());
        }
        let branch = match seller_status.ok_or(ProcessingError::SellerStatusRequired)? {
            SellerStatus::AboveThreshold => &self.above_threshold,
            SellerStatus::BelowThreshold => &self.below_threshold,
        };
        Ok(branch.clone().unwrap_or(TaxCalculationType::Destination))
    }

    /// Determines if the transaction qualifies for reseller treatment
    pub fn is_reseller(&self, has_resale_certificate: bool) -> bool {
        if let Some(requires) = self.requires_resale_certificate {
            return requires && has_resale_certificate;
        }
        false
    }
}

/// Collection of tax rules for different transaction scenarios
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaxRules {
    /// Rules for internal B2B transactions
    pub internal_b2b: Option<TaxRuleConfig>,
    /// Rules for internal B2C transactions
    pub internal_b2c: Option<TaxRuleConfig>,
}

/// Product-specific tax rules configuration
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProductRules {
    /// Default tax rule to apply
    pub default: String,
    /// Tax rules for specific products
    pub specific_products: HashMap<String, String>,
}

/// Represents tax information for a state/province
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct State {
    /// Standard tax rate for the state
    pub standard_rate: f64,
    /// Type of tax system used in the state
    #[serde(rename = "type")]
    pub tax_type: TaxSystemType,
    /// Where the rate data comes from
    #[serde(default)]
    pub source: Option<Source>,
}

/// Reference for a data entry
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    /// URL of the authoritative source
    pub url: String,
    /// Date the entry takes effect (YYYY-MM-DD)
    #[serde(default)]
    pub effective: Option<String>,
}

/// How a country taxes digital services sold by foreign sellers to consumers
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ForeignSellerDigitalRule {
    /// Destination tax applies from the first sale
    Always,
    /// Destination tax applies once the seller exceeds the registration threshold
    ThresholdBased,
}

/// Foreign seller rule for digital services
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForeignSellerDigital {
    /// Rule applied to foreign sellers
    pub rule: ForeignSellerDigitalRule,
}

/// What a levy's rate is applied to
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LevyBase {
    /// The net price of the sale
    Price,
    /// The VAT charged on the sale
    Tax,
}

/// Levy charged next to VAT as its own invoice line
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Levy {
    /// Name of the levy as it appears on an invoice
    pub name: String,
    /// Rate as a decimal, applied to `base`
    pub rate: f64,
    /// What the rate is applied to
    pub base: LevyBase,
}

/// Custom deserializer for handling rate values that might be boolean or numeric
fn deserialize_rate<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: Deserializer<'de>,
{
    // An untagged enum can't read numbers when serde_json's `arbitrary_precision` is enabled
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Null | serde_json::Value::Bool(_) => Ok(None),
        serde_json::Value::Number(rate) => rate
            .as_f64()
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom("rate is not a valid number")),
        other => Err(serde::de::Error::custom(format!(
            "expected a number, boolean or null, got {other}"
        ))),
    }
}

/// Represents tax information for a country
#[typeshare]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Country {
    /// Type of tax system used in the country
    #[serde(rename = "type")]
    pub tax_type: TaxSystemType,
    /// Currency code for the country
    pub currency: String,
    /// Standard tax rate
    pub standard_rate: f64,
    /// Reduced tax rate if applicable
    #[serde(default, deserialize_with = "deserialize_rate")]
    pub reduced_rate: Option<f64>,
    /// Alternative reduced tax rate if applicable
    #[serde(default, deserialize_with = "deserialize_rate")]
    pub reduced_rate_alt: Option<f64>,
    /// Super-reduced tax rate if applicable
    #[serde(default, deserialize_with = "deserialize_rate")]
    pub super_reduced_rate: Option<f64>,
    /// Parking rate if applicable
    #[serde(default, deserialize_with = "deserialize_rate")]
    pub parking_rate: Option<f64>,
    /// Full name of the VAT system
    pub vat_name: Option<String>,
    /// Abbreviation of the VAT system name
    pub vat_abbr: Option<String>,
    /// Tax information for states/provinces if applicable
    pub states: Option<HashMap<String, State>>,
    /// Foreign seller rule for digital services if the country has one
    #[serde(default)]
    pub foreign_seller_digital: Option<ForeignSellerDigital>,
    /// Levies charged next to VAT on positive-rate sales
    #[serde(default)]
    pub levies: Option<Vec<Levy>>,
    /// Where the rate data comes from
    #[serde(default)]
    pub source: Option<Source>,
}

/// Represents a geographical region for tax purposes
///
/// # Examples
///
/// ```
/// # use world_tax::types::Region;
/// // Create a region for France (no sub-region)
/// let france = Region::new("FR".to_string(), None).unwrap();
///
/// // Create a region for California, USA
/// let california = Region::new("US".to_string(), Some("US-CA".to_string())).unwrap();
/// ```
#[typeshare]
#[derive(Debug, Clone)]
pub struct Region {
    /// ISO 3166-1 alpha-2 country code
    pub country: String,
    /// Optional ISO 3166-2 region code
    pub region: Option<String>,
}

impl Region {
    /// Creates a new Region with validation
    pub fn new(country: String, region: Option<String>) -> Result<Self, InputValidationError> {
        Self::validate(&country, &region)?;
        Ok(Self { country, region })
    }

    /// Validates country and region codes against ISO standards
    fn validate(country: &str, region: &Option<String>) -> Result<(), InputValidationError> {
        // Kosovo uses the user-assigned code XK, which ISO 3166-1 doesn't list
        if country == "XK" {
            return match region {
                Some(code) => Err(InputValidationError::UnexpectedRegionCode(code.clone())),
                None => Ok(()),
            };
        }

        let country_info = rust_iso3166::from_alpha2(country)
            .ok_or_else(|| InputValidationError::InvalidCountryCode(country.to_string()))?;

        debug!("Found country: {}", country_info.name);

        if let Some(region_code) = region {
            let _ = country_info
                .subdivisions()
                .ok_or_else(|| InputValidationError::UnexpectedRegionCode(region_code.clone()))?;

            let region_info = rust_iso3166::iso3166_2::from_code(region_code)
                .filter(|_| {
                    region_code
                        .strip_prefix(country)
                        .is_some_and(|rest| rest.starts_with('-'))
                })
                .ok_or_else(|| InputValidationError::InvalidRegionCode(region_code.clone()))?;

            debug!("Found region: {}", region_info.name);
        }

        Ok(())
    }
}

/// Represents a complete tax calculation scenario
#[typeshare]
#[derive(Debug, Clone)]
pub struct TaxScenario {
    /// Region where the seller is located
    pub source_region: Region,
    /// Region where the buyer is located
    pub destination_region: Region,
    /// Type of transaction (B2B or B2C)
    pub transaction_type: TransactionType,
    /// How the tax should be calculated
    // pub calculation_type: TaxCalculationType,
    /// Optional override for trade agreement application
    pub trade_agreement_override: Option<TradeAgreementOverride>,
    /// Whether the product/service is digital
    pub is_digital_product_or_service: bool,
    /// Whether the buyer has a resale certificate (relevant for B2B in US)
    pub has_resale_certificate: bool,
    /// Specific VAT rate to apply if applicable
    pub vat_rate: Option<VatRate>,
    /// Seller's threshold status in the destination, if known
    pub seller_status: Option<SellerStatus>,
}

/// Represents a specific tax rate and its characteristics.
#[typeshare]
#[derive(Debug, Serialize, Deserialize)]
pub struct TaxRate {
    /// The numerical tax rate as a decimal (e.g., 0.20 for 20%)
    pub rate: f64,
    /// The type of tax (VAT, GST, etc.)
    pub tax_type: TaxType,
    /// Whether this tax compounds on top of other taxes
    pub compound: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numeric_boolean_null_and_missing_rates() {
        let json = r#"{
            "type": "vat",
            "currency": "EUR",
            "standard_rate": 0.2,
            "reduced_rate": 0.1,
            "reduced_rate_alt": false,
            "super_reduced_rate": null
        }"#;
        let country: Country = serde_json::from_str(json).expect("country should parse");

        assert_eq!(country.reduced_rate, Some(0.1));
        assert_eq!(country.reduced_rate_alt, None);
        assert_eq!(country.super_reduced_rate, None);
        assert_eq!(country.parking_rate, None);

        let invalid =
            r#"{"type": "vat", "currency": "EUR", "standard_rate": 0.2, "reduced_rate": "0.1"}"#;
        assert!(serde_json::from_str::<Country>(invalid).is_err());
    }

    #[test]
    fn parses_country_with_source_and_foreign_seller_digital() {
        let json = r#"{
            "type": "vat",
            "currency": "NOK",
            "standard_rate": 0.25,
            "source": {"url": "https://example.org/no", "effective": "2025-01-01"},
            "foreign_seller_digital": {
                "rule": "threshold_based",
                "threshold": {"amount": 50000, "currency": "NOK"},
                "source": {"url": "https://example.org/no-voec"}
            },
            "states": {
                "NO-03": {"standard_rate": 0.25, "type": "vat", "source": {"url": "https://example.org/no-03"}}
            }
        }"#;
        let country: Country = serde_json::from_str(json).expect("country should parse");

        let source = country.source.expect("source should be set");
        assert_eq!(source.url, "https://example.org/no");
        assert_eq!(source.effective.as_deref(), Some("2025-01-01"));
        assert_eq!(
            country.foreign_seller_digital.map(|f| f.rule),
            Some(ForeignSellerDigitalRule::ThresholdBased)
        );
        let state = &country.states.expect("states should be set")["NO-03"];
        assert_eq!(
            state.source.as_ref().map(|s| s.url.as_str()),
            Some("https://example.org/no-03")
        );
    }

    fn rule(r#type: TaxCalculationType) -> TaxRuleConfig {
        TaxRuleConfig {
            r#type,
            below_threshold: Some(TaxCalculationType::Origin),
            above_threshold: Some(TaxCalculationType::Destination),
            threshold: Some(10000),
            threshold_currency: Some("EUR".to_string()),
            threshold_note: None,
            requires_resale_certificate: None,
        }
    }

    #[test]
    fn resolve_threshold_rule_by_seller_status() {
        let rule = rule(TaxCalculationType::ThresholdBased);
        assert!(matches!(
            rule.resolve(None),
            Err(ProcessingError::SellerStatusRequired)
        ));
        assert_eq!(
            rule.resolve(Some(SellerStatus::AboveThreshold)).ok(),
            Some(TaxCalculationType::Destination)
        );
        assert_eq!(
            rule.resolve(Some(SellerStatus::BelowThreshold)).ok(),
            Some(TaxCalculationType::Origin)
        );
    }

    #[test]
    fn resolve_non_threshold_rule_ignores_seller_status() {
        let rule = rule(TaxCalculationType::ReverseCharge);
        for status in [
            None,
            Some(SellerStatus::AboveThreshold),
            Some(SellerStatus::BelowThreshold),
        ] {
            assert_eq!(
                rule.resolve(status).ok(),
                Some(TaxCalculationType::ReverseCharge)
            );
        }
    }

    #[test]
    fn resolve_threshold_rule_missing_branch_is_destination() {
        let mut rule = rule(TaxCalculationType::ThresholdBased);
        rule.below_threshold = None;
        assert_eq!(
            rule.resolve(Some(SellerStatus::BelowThreshold)).ok(),
            Some(TaxCalculationType::Destination)
        );
    }
}
