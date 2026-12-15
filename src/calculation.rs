//! Tax calculation implementation and scenario handling.
//!
//! This module provides the core tax calculation functionality, including
//! determination of applicable tax rates, calculation types, and final tax amounts
//! based on various scenarios and trade agreements.
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};
use rust_decimal::{Decimal, RoundingStrategy};

use crate::types::{ForeignSellerDigitalRule, TaxSystemType};

use super::{
    DatabaseError, ProcessingError, Region, SellerStatus, TaxCalculationType, TaxDatabase, TaxRate,
    TaxScenario, TaxType, TradeAgreement, TradeAgreementOverride, TransactionType, VatRate,
};

impl TaxScenario {
    /// Creates a new tax calculation scenario with default settings.
    ///
    /// # Arguments
    ///
    /// * `source_region` - The region where the seller is located
    /// * `destination_region` - The region where the buyer is located
    /// * `transaction_type` - The type of transaction (B2B or B2C)
    ///
    /// # Examples
    ///
    /// ```
    /// use world_tax::types::{Region, TransactionType, TaxScenario};
    ///
    /// let scenario = TaxScenario::new(
    ///     Region::new("FR".to_string(), None).unwrap(),
    ///     Region::new("DE".to_string(), None).unwrap(),
    ///     TransactionType::B2B
    /// );
    /// ```
    pub fn new(
        source_region: Region,
        destination_region: Region,
        transaction_type: TransactionType,
    ) -> Self {
        Self {
            source_region,
            destination_region,
            transaction_type,
            trade_agreement_override: None,
            is_digital_product_or_service: false,
            has_resale_certificate: false,
            vat_rate: None,
            seller_status: None,
        }
    }

    /// Sets a trade agreement override for the scenario.
    ///
    /// # Arguments
    ///
    /// * `override_type` - The trade agreement override to apply
    pub fn with_trade_agreement_override(mut self, override_type: TradeAgreementOverride) -> Self {
        self.trade_agreement_override = Some(override_type);
        self
    }

    /// Sets the seller's threshold status in the destination.
    ///
    /// # Arguments
    ///
    /// * `status` - Whether the seller is above or below the destination's threshold
    pub fn with_seller_status(mut self, status: SellerStatus) -> Self {
        self.seller_status = Some(status);
        self
    }

    /// Checks if the source and destination are in the same country.
    pub fn is_same_country(&self) -> bool {
        self.source_region.country == self.destination_region.country
    }

    /// Checks if the source and destination are in the same state/region.
    pub fn is_same_state(&self) -> bool {
        self.source_region.region == self.destination_region.region
    }

    /// Determines which trade agreement rules apply to the scenario.
    ///
    /// # Arguments
    ///
    /// * `db` - The tax database containing trade agreements
    ///
    /// # Returns
    ///
    /// Returns the applicable trade agreement, if any.
    fn determine_rule(&self, db: &TaxDatabase) -> Result<Option<TradeAgreement>, DatabaseError> {
        if self.trade_agreement_override.is_some() {
            let overwrite = self.trade_agreement_override.clone().unwrap();
            match overwrite {
                TradeAgreementOverride::UseAgreement(agreement) => {
                    let rule = db.get_rule(agreement.as_str())?;
                    return Ok(Some(rule));
                }
                TradeAgreementOverride::NoAgreement => {
                    return Ok(None);
                }
            }
        }
        if self.is_same_country() {
            // Same country; Federal agreement (for ex. USA)
            Ok(db.get_federal_rule(self.source_region.country.as_str()))
        } else {
            // Different countries; Customs union agreement (for ex. EU)
            Ok(db.get_international_rule(
                self.source_region.country.as_str(),
                self.destination_region.country.as_str(),
            ))
        }
    }

    /// Determines the appropriate tax calculation type for the scenario.
    ///
    /// In order:
    /// 1. A B2B sale into a country whose federal rule honours resale certificates, with a
    ///    certificate, is zero-rated.
    /// 2. A sale within the same country and region uses the origin rate.
    /// 3. With a trade agreement, the agreement's B2B or B2C rule applies, resolved by the
    ///    seller status when it is threshold-based.
    /// 4. Without one, a sale within the same country uses the origin rate.
    /// 5. Without one, a B2C digital sale into a country that taxes foreign digital sellers
    ///    uses the destination rate (always, or once the seller is above the threshold).
    ///    Anything else is zero-rated.
    ///
    /// # Arguments
    ///
    /// * `db` - The tax database
    ///
    /// # Errors
    ///
    /// Returns `ProcessingError::SellerStatusRequired` when a threshold rule applies and
    /// `seller_status` is unset, and a `ProcessingError::DatabaseError` when an agreement
    /// or country is missing from the database.
    ///
    /// # Examples
    ///
    /// ```
    /// # use world_tax::types::{Region, TaxCalculationType, TransactionType, TaxScenario};
    /// # use world_tax::provider::TaxDatabase;
    /// # let db = TaxDatabase::new().unwrap();
    /// # let scenario = TaxScenario::new(
    /// #     Region::new("FR".to_string(), None).unwrap(),
    /// #     Region::new("DE".to_string(), None).unwrap(),
    /// #     TransactionType::B2B
    /// # );
    /// let calc_type = scenario.determine_calculation_type(&db).unwrap();
    /// assert_eq!(calc_type, TaxCalculationType::ReverseCharge);
    /// ```
    pub fn determine_calculation_type(
        &self,
        db: &TaxDatabase,
    ) -> Result<TaxCalculationType, ProcessingError> {
        if self.transaction_type == TransactionType::B2B
            && db
                .get_federal_rule(&self.destination_region.country)
                .and_then(|a| a.tax_rules.internal_b2b)
                .is_some_and(|rule| rule.is_reseller(self.has_resale_certificate))
        {
            return Ok(TaxCalculationType::ZeroRated);
        }

        if self.is_same_country() && self.is_same_state() {
            return Ok(TaxCalculationType::Origin);
        }

        match self.determine_rule(db)? {
            Some(agreement) => {
                let rule = match self.transaction_type {
                    TransactionType::B2B => agreement.tax_rules.internal_b2b,
                    TransactionType::B2C => agreement.tax_rules.internal_b2c,
                };
                match rule {
                    Some(rule) => rule.resolve(self.seller_status),
                    None => Ok(TaxCalculationType::Destination),
                }
            }
            None if self.is_same_country() => Ok(TaxCalculationType::Origin),
            None => self.foreign_seller_calculation_type(db),
        }
    }

    /// Calculation type for a cross-border sale outside any trade agreement.
    fn foreign_seller_calculation_type(
        &self,
        db: &TaxDatabase,
    ) -> Result<TaxCalculationType, ProcessingError> {
        if self.transaction_type != TransactionType::B2C || !self.is_digital_product_or_service {
            return Ok(TaxCalculationType::ZeroRated);
        }
        let country = db.get_country(&self.destination_region.country)?;
        match country.foreign_seller_digital.as_ref().map(|f| &f.rule) {
            Some(ForeignSellerDigitalRule::Always) => Ok(TaxCalculationType::Destination),
            Some(ForeignSellerDigitalRule::ThresholdBased) => match self.seller_status {
                Some(SellerStatus::AboveThreshold) => Ok(TaxCalculationType::Destination),
                Some(SellerStatus::BelowThreshold) => Ok(TaxCalculationType::ZeroRated),
                None => Err(ProcessingError::SellerStatusRequired),
            },
            None => Ok(TaxCalculationType::ZeroRated),
        }
    }

    /// Gets the applicable tax rates for the scenario.
    ///
    /// `Origin` uses the seller's region, `Destination` the buyer's. `ZeroRated` gives a
    /// zero VAT line for a VAT destination and no lines otherwise.
    ///
    /// # Arguments
    ///
    /// * `db` - The tax database
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::determine_calculation_type`], and
    /// `DatabaseError::RegionNotFound` (as `ProcessingError::DatabaseError`) when a US rate
    /// is looked up without a region code.
    ///
    /// # Examples
    ///
    /// ```
    /// # use world_tax::types::{Region, TransactionType, TaxScenario};
    /// # use world_tax::provider::TaxDatabase;
    /// # let db = TaxDatabase::new().unwrap();
    /// # let scenario = TaxScenario::new(
    /// #     Region::new("FR".to_string(), None).unwrap(),
    /// #     Region::new("DE".to_string(), None).unwrap(),
    /// #     TransactionType::B2B
    /// # );
    /// let rates = scenario.get_rates(&db).unwrap();
    /// assert_eq!(rates[0].rate, 0.0);
    /// ```
    pub fn get_rates(&self, db: &TaxDatabase) -> Result<Vec<TaxRate>, ProcessingError> {
        let calculation_type = self.determine_calculation_type(db)?;
        let is_vat =
            db.get_country(&self.destination_region.country)?.tax_type == TaxSystemType::Vat;
        let vat_line = |rate| {
            vec![TaxRate {
                tax_type: TaxType::VAT(rate),
                compound: false,
                rate: 0.0,
            }]
        };

        let region = match calculation_type {
            TaxCalculationType::ZeroRated if is_vat => return Ok(vat_line(VatRate::Zero)),
            TaxCalculationType::ZeroRated => return Ok(vec![]),
            TaxCalculationType::ReverseCharge if is_vat => {
                return Ok(vat_line(VatRate::ReverseCharge));
            }
            TaxCalculationType::Exempt if is_vat => return Ok(vat_line(VatRate::Exempt)),
            TaxCalculationType::Origin => &self.source_region,
            _ => &self.destination_region,
        };

        Ok(db.get_rate(
            &region.country,
            region.region.as_deref(),
            self.vat_rate.as_ref(),
        )?)
    }

    /// Calculates the total tax amount for the scenario.
    ///
    /// # Arguments
    ///
    /// * `amount` - The transaction amount
    /// * `db` - The tax database
    ///
    /// # Returns
    ///
    /// Returns the calculated tax amount, rounded to 2 decimal places half away from zero.
    /// Negative amounts give negative tax. Returns `ProcessingError::InvalidAmount` for NaN,
    /// infinite, or out-of-range amounts.
    ///
    /// # Examples
    ///
    /// ```
    /// # use world_tax::types::{Region, TransactionType, TaxScenario};
    /// # use world_tax::provider::TaxDatabase;
    /// # let db = TaxDatabase::new().unwrap();
    /// # let scenario = TaxScenario::new(
    /// #     Region::new("FR".to_string(), None).unwrap(),
    /// #     Region::new("DE".to_string(), None).unwrap(),
    /// #     TransactionType::B2B
    /// # );
    /// let tax_amount = scenario.calculate_tax(1000.0, &db).unwrap();
    /// assert_eq!(tax_amount, 0.0);
    /// ```
    pub fn calculate_tax(&self, amount: f64, db: &TaxDatabase) -> Result<f64, ProcessingError> {
        // from_f64 drops bits beyond f64 precision, so 0.1_f64 becomes 0.1, not its binary expansion
        let amount = Decimal::from_f64(amount).ok_or(ProcessingError::InvalidAmount)?;
        self.calculate_tax_decimal(amount, db)?
            .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
            .to_f64()
            .ok_or(ProcessingError::InvalidAmount)
    }

    /// Calculates the total tax amount for the scenario, unrounded.
    pub fn calculate_tax_decimal(
        &self,
        amount: Decimal,
        db: &TaxDatabase,
    ) -> Result<Decimal, ProcessingError> {
        let rates = self.get_rates(db)?;

        let mut total_tax = Decimal::ZERO;

        for rate in rates {
            let rate_value = Decimal::from_f64(rate.rate).ok_or(ProcessingError::InvalidAmount)?;
            let base = if rate.compound {
                amount + total_tax
            } else {
                amount
            };
            total_tax = base
                .checked_mul(rate_value)
                .and_then(|tax| total_tax.checked_add(tax))
                .ok_or(ProcessingError::InvalidAmount)?;
        }

        Ok(total_tax)
    }
}
