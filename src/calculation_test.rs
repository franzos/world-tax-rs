#[cfg(test)]
mod tests {
    use crate::{
        DatabaseError, ProcessingError, Region, SellerStatus, TaxCalculationType, TaxDatabase,
        TaxScenario, TaxType, TradeAgreementOverride, TransactionType, VatRate,
    };
    use rust_decimal_macros::dec;

    fn setup() -> TaxDatabase {
        let _ = env_logger::builder()
            .is_test(true)
            .filter_level(log::LevelFilter::Debug) // Set to Debug level
            .try_init();
        TaxDatabase::from_files("vat_rates.json", "trade_agreements.json")
            .expect("Tax database should load")
    }

    fn region(country: &str, region: Option<&str>) -> Region {
        Region::new(country.to_string(), region.map(str::to_string)).expect("Valid region")
    }

    const SELLER_STATUSES: [Option<SellerStatus>; 3] = [
        None,
        Some(SellerStatus::AboveThreshold),
        Some(SellerStatus::BelowThreshold),
    ];

    fn tax_with(scenario: &TaxScenario, status: Option<SellerStatus>, db: &TaxDatabase) -> f64 {
        let mut scenario = scenario.clone();
        scenario.seller_status = status;
        scenario
            .calculate_tax(100.0, db)
            .expect("Tax calculation should succeed")
    }

    fn assert_seller_status_required(scenario: &TaxScenario, db: &TaxDatabase) {
        assert!(scenario.seller_status.is_none());
        assert!(matches!(
            scenario.calculate_tax(100.0, db),
            Err(ProcessingError::SellerStatusRequired)
        ));
    }

    #[test]
    fn test_german_vat_calculation() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("DE".to_string(), None).expect("Valid German region"),
            Region::new("DE".to_string(), None).expect("Valid German region"),
            TransactionType::B2C,
        );
        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 19.0); // Germany's actual VAT rate

        let rates = scenario.get_rates(&db).expect("Rates should be found");
        assert_eq!(rates.len(), 1);
        assert_eq!(rates[0].rate, 0.19);
        assert_eq!(rates[0].tax_type, TaxType::VAT(VatRate::Standard));
        assert!(!rates[0].compound);
    }

    #[test]
    fn test_canadian_bc_in_province_any_seller_status() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("CA".to_string(), Some("CA-BC".to_string()))
                .expect("Valid Canadian BC region"),
            Region::new("CA".to_string(), Some("CA-BC".to_string()))
                .expect("Valid Canadian BC region"),
            TransactionType::B2C,
        );

        for status in SELLER_STATUSES {
            // GST (5%) + PST (7%) for British Columbia
            assert_eq!(tax_with(&scenario, status, &db), 12.00, "{status:?}");
        }
    }

    #[test]
    fn test_canadian_bc_in_province_large_amount() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("CA".to_string(), Some("CA-BC".to_string()))
                .expect("Valid Canadian BC region"),
            Region::new("CA".to_string(), Some("CA-BC".to_string()))
                .expect("Valid Canadian BC region"),
            TransactionType::B2C,
        );

        let tax = scenario
            .calculate_tax(100000.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 12000.0); // GST (5%) + PST (7%) for British Columbia
    }

    #[test]
    fn test_eu_cross_border_b2b() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("DE".to_string(), None).expect("Valid German region"),
            Region::new("FR".to_string(), None).expect("Valid French region"),
            TransactionType::B2B,
        );

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 0.0); // EU reverse charge mechanism
    }

    #[test]
    fn test_eu_cross_border_b2c_digital() {
        let db = setup();
        let mut scenario = TaxScenario::new(
            Region::new("DE".to_string(), None).expect("Valid German region"),
            Region::new("FR".to_string(), None).expect("Valid French region"),
            TransactionType::B2C,
        );
        scenario.is_digital_product_or_service = true;

        assert_seller_status_required(&scenario, &db);
        // Below the EU threshold: German VAT; above: French VAT
        assert_eq!(
            tax_with(&scenario, Some(SellerStatus::BelowThreshold), &db),
            19.00
        );
        assert_eq!(
            tax_with(&scenario, Some(SellerStatus::AboveThreshold), &db),
            20.00
        );
    }

    #[test]
    fn test_eu_cross_border_b2c() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("DE".to_string(), None).expect("Valid German region"),
            Region::new("FR".to_string(), None).expect("Valid French region"),
            TransactionType::B2C,
        );

        assert_seller_status_required(&scenario, &db);
        // Below the EU threshold: German VAT; above: French VAT
        assert_eq!(
            tax_with(&scenario, Some(SellerStatus::BelowThreshold), &db),
            19.00
        );
        assert_eq!(
            tax_with(&scenario, Some(SellerStatus::AboveThreshold), &db),
            20.00
        );
    }

    #[test]
    fn test_french_reduced_vat() {
        let db = setup();
        let mut scenario = TaxScenario::new(
            Region::new("FR".to_string(), None).expect("Valid French region"),
            Region::new("FR".to_string(), None).expect("Valid French region"),
            TransactionType::B2C,
        );
        scenario.vat_rate = Some(VatRate::ReducedAlt);

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 5.5); // France's actual reduced VAT rate
    }

    #[test]
    fn test_german_domestic_b2b() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("DE".to_string(), None).expect("Valid German region"),
            Region::new("DE".to_string(), None).expect("Valid German region"),
            TransactionType::B2B,
        );

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 19.0); // German domestic B2B VAT rate
    }

    #[test]
    fn test_germany_thailand_b2b() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("DE".to_string(), None).expect("Valid German region"),
            Region::new("TH".to_string(), None).expect("Valid Thai region"),
            TransactionType::B2B,
        );

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 0.0); // Export from EU is zero-rated
    }

    #[test]
    fn test_germany_thailand_b2c() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("DE".to_string(), None).expect("Valid German region"),
            Region::new("TH".to_string(), None).expect("Valid Thai region"),
            TransactionType::B2C,
        );

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 0.0); // Export from EU to non-EU country is zero-rated for B2C too
    }

    #[test]
    fn test_us_interstate_b2c_below_threshold() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("US".to_string(), Some("US-CA".to_string())).expect("Valid US-CA region"),
            Region::new("US".to_string(), Some("US-WA".to_string())).expect("Valid US-WA region"),
            TransactionType::B2C,
        )
        .with_seller_status(SellerStatus::BelowThreshold);

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 0.0); // No nexus in Washington
    }

    #[test]
    fn test_us_interstate_b2c_above_threshold() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("US".to_string(), Some("US-CA".to_string())).expect("Valid US-CA region"),
            Region::new("US".to_string(), Some("US-WA".to_string())).expect("Valid US-WA region"),
            TransactionType::B2C,
        )
        .with_seller_status(SellerStatus::AboveThreshold);

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 6.5); // Washington state sales tax rate for remote sellers
    }

    #[test]
    fn test_us_interstate_b2c_requires_seller_status() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("US".to_string(), Some("US-CA".to_string())).expect("Valid US-CA region"),
            Region::new("US".to_string(), Some("US-WA".to_string())).expect("Valid US-WA region"),
            TransactionType::B2C,
        );

        assert_seller_status_required(&scenario, &db);
    }

    #[test]
    fn test_us_interstate_b2b() {
        let db = setup();
        let mut scenario = TaxScenario::new(
            Region::new("US".to_string(), Some("US-TX".to_string())).expect("Valid US-TX region"),
            Region::new("US".to_string(), Some("US-WA".to_string())).expect("Valid US-WA region"),
            TransactionType::B2B,
        );
        scenario.has_resale_certificate = true;

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 0.0);
    }

    #[test]
    fn test_us_interstate_b2b_reseller() {
        let db = setup();
        let mut scenario = TaxScenario::new(
            Region::new("US".to_string(), Some("US-WA".to_string())).expect("Valid US-WA region"),
            Region::new("US".to_string(), Some("US-TX".to_string())).expect("Valid US-TX region"),
            TransactionType::B2B,
        );
        scenario.has_resale_certificate = true;

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 0.0);
    }

    #[test]
    fn test_gcc_cross_border_b2b() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("AE".to_string(), None).expect("Valid UAE region"),
            Region::new("QA".to_string(), None).expect("Valid Qatar region"),
            TransactionType::B2B,
        );

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 0.0); // Qatar has not implemented VAT
    }

    #[test]
    fn test_gcc_cross_border_b2b_reverse_charge() {
        let db = setup();
        let scenario =
            TaxScenario::new(region("AE", None), region("SA", None), TransactionType::B2B);

        assert_eq!(
            scenario.determine_calculation_type(&db).unwrap(),
            TaxCalculationType::ReverseCharge
        );
        let rates = scenario.get_rates(&db).expect("Rates should be found");
        assert_eq!(rates.len(), 1);
        assert_eq!(rates[0].tax_type, TaxType::VAT(VatRate::ReverseCharge));
        assert_eq!(rates[0].rate, 0.0);
    }

    #[test]
    fn test_overflowing_amount_is_invalid() {
        let db = TaxDatabase::from_json(
            r#"{"DE": {"type": "vat", "currency": "EUR", "standard_rate": 5.0}}"#,
            "{}",
        )
        .expect("Tax database should load");
        let scenario =
            TaxScenario::new(region("DE", None), region("DE", None), TransactionType::B2C);

        assert!(matches!(
            scenario.calculate_tax_decimal(rust_decimal::Decimal::MAX, &db),
            Err(ProcessingError::InvalidAmount)
        ));
    }

    #[test]
    fn test_gcc_cross_border_b2c() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("AE".to_string(), None).expect("Valid UAE region"),
            Region::new("QA".to_string(), None).expect("Valid Qatar region"),
            TransactionType::B2C,
        );

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 0.0); // Qatar has not implemented VAT
    }

    #[test]
    fn test_gcc_cross_border_b2c_manual() {
        let db = setup();
        let scenario = TaxScenario {
            source_region: Region::new("AE".to_string(), None).expect("Valid UAE region"),
            destination_region: Region::new("QA".to_string(), None).expect("Valid Qatar region"),
            transaction_type: TransactionType::B2C,
            trade_agreement_override: None,
            is_digital_product_or_service: false,
            has_resale_certificate: false,
            vat_rate: None,
            seller_status: None,
        };

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 0.0); // Qatar has not implemented VAT
    }

    #[test]
    fn test_gcc_cross_border_b2c_manual_no_agreement() {
        let db = setup();
        let scenario = TaxScenario {
            source_region: Region::new("AE".to_string(), None).expect("Valid UAE region"),
            destination_region: Region::new("QA".to_string(), None).expect("Valid Qatar region"),
            transaction_type: TransactionType::B2C,
            trade_agreement_override: Some(TradeAgreementOverride::NoAgreement),
            is_digital_product_or_service: false,
            has_resale_certificate: false,
            vat_rate: None,
            seller_status: None,
        };

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 0.0); // Qatar has not implemented VAT
    }

    #[test]
    fn test_canadian_quebec_gst_qst() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("CA".to_string(), Some("CA-QC".to_string()))
                .expect("Valid Canadian QC region"),
            Region::new("CA".to_string(), Some("CA-QC".to_string()))
                .expect("Valid Canadian QC region"),
            TransactionType::B2C,
        );

        let rates = scenario.get_rates(&db).expect("Rates should be found");
        assert_eq!(rates.len(), 2); // Should have both GST and QST

        let gst_rate = rates
            .iter()
            .find(|r| matches!(r.tax_type, TaxType::GST))
            .expect("Should have GST");
        assert_eq!(gst_rate.rate, 0.05); // 5% GST

        let qst_rate = rates
            .iter()
            .find(|r| matches!(r.tax_type, TaxType::QST))
            .expect("Should have QST");
        assert_eq!(qst_rate.rate, 0.09975); // 9.975% QST
        assert!(!qst_rate.compound); // QST applies to the price before GST
    }

    #[test]
    fn test_canadian_nova_scotia_hst() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("CA".to_string(), Some("CA-NS".to_string()))
                .expect("Valid Canadian NS region"),
            Region::new("CA".to_string(), Some("CA-NS".to_string()))
                .expect("Valid Canadian NS region"),
            TransactionType::B2C,
        );

        let rates = scenario.get_rates(&db).expect("Rates should be found");
        assert_eq!(rates.len(), 1); // Should only have HST
        assert_eq!(rates[0].tax_type, TaxType::HST);
        assert_eq!(rates[0].rate, 0.14); // Nova Scotia HST, 14% combined since 1 April 2025
        assert!(!rates[0].compound); // HST should not compound
    }

    #[test]
    fn test_canadian_ontario_hst() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("CA".to_string(), Some("CA-ON".to_string()))
                .expect("Valid Canadian ON region"),
            Region::new("CA".to_string(), Some("CA-ON".to_string()))
                .expect("Valid Canadian ON region"),
            TransactionType::B2C,
        );

        let tax = scenario
            .calculate_tax_decimal(dec!(100.00), &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, dec!(13.00)); // Ontario HST 13%
    }

    #[test]
    fn test_canadian_alberta_gst() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("CA".to_string(), Some("CA-AB".to_string()))
                .expect("Valid Canadian AB region"),
            Region::new("CA".to_string(), Some("CA-AB".to_string()))
                .expect("Valid Canadian AB region"),
            TransactionType::B2C,
        );

        let tax = scenario
            .calculate_tax_decimal(dec!(100.00), &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, dec!(5.00)); // GST 5%, no provincial tax
    }

    #[test]
    fn test_canadian_provinces_in_province() {
        let db = setup();
        let cases = [
            ("CA-QC", 14.98),
            ("CA-SK", 11.00),
            ("CA-MB", 12.00),
            ("CA-NS", 14.00),
            ("CA-YT", 5.00),
        ];
        for (province, expected) in cases {
            let region = Region::new("CA".to_string(), Some(province.to_string()))
                .expect("Valid Canadian region");
            let scenario = TaxScenario::new(region.clone(), region, TransactionType::B2C);

            let tax = scenario
                .calculate_tax(100.0, &db)
                .expect("Tax calculation should succeed");
            assert_eq!(tax, expected, "{province}");
        }
    }

    #[test]
    fn test_canadian_quebec_decimal() {
        let db = setup();
        let region = Region::new("CA".to_string(), Some("CA-QC".to_string()))
            .expect("Valid Canadian QC region");
        let scenario = TaxScenario::new(region.clone(), region, TransactionType::B2C);

        let tax = scenario
            .calculate_tax_decimal(dec!(100.00), &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, dec!(14.975)); // GST 5% + QST 9.975%, both on the price
    }

    #[test]
    fn test_eu_zero_rate() {
        let db = setup();
        let mut scenario = TaxScenario::new(
            Region::new("IE".to_string(), None).expect("Valid Irish region"),
            Region::new("IE".to_string(), None).expect("Valid Irish region"),
            TransactionType::B2C,
        );
        scenario.vat_rate = Some(VatRate::Zero);

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 0.0); // Zero-rated goods in Ireland
    }

    #[test]
    fn test_multiple_tax_rates() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("CA".to_string(), Some("CA-BC".to_string()))
                .expect("Valid Canadian BC region"),
            Region::new("CA".to_string(), Some("CA-BC".to_string()))
                .expect("Valid Canadian BC region"),
            TransactionType::B2C,
        );

        let rates = scenario.get_rates(&db).expect("Rates should be found");
        assert_eq!(rates.len(), 2); // Should have both GST and PST
        assert!(rates.iter().any(|r| matches!(r.tax_type, TaxType::GST)));
        assert!(rates.iter().any(|r| matches!(r.tax_type, TaxType::PST)));
    }

    #[test]
    fn test_reverse_charge_vat() {
        let db = setup();
        let mut scenario = TaxScenario::new(
            Region::new("DE".to_string(), None).expect("Valid German region"),
            Region::new("FR".to_string(), None).expect("Valid French region"),
            TransactionType::B2B,
        );
        scenario.vat_rate = Some(VatRate::ReverseCharge);

        let rates = scenario.get_rates(&db).expect("Rates should be found");
        assert_eq!(rates.len(), 1);
        assert_eq!(rates[0].rate, 0.0);
        assert!(matches!(
            rates[0].tax_type,
            TaxType::VAT(VatRate::ReverseCharge)
        ));
    }

    #[test]
    fn test_us_state_no_sales_tax() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("US".to_string(), Some("US-OR".to_string())).expect("Valid US-OR region"),
            Region::new("US".to_string(), Some("US-OR".to_string())).expect("Valid US-OR region"),
            TransactionType::B2C,
        );

        let tax = scenario
            .calculate_tax(100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, 0.0); // Oregon has no sales tax
    }

    #[test]
    fn test_us_states_get_rates() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("US".to_string(), Some("US-AS".to_string())).expect("Valid US-AS region"),
            Region::new("US".to_string(), Some("US-CA".to_string())).expect("Valid US-CA region"),
            TransactionType::B2C,
        )
        .with_seller_status(SellerStatus::AboveThreshold);

        let rates = scenario.get_rates(&db).expect("Rates should be found");
        assert_eq!(rates.len(), 1);
        assert_eq!(rates[0].rate, 0.0725); // California sales tax rate
    }

    #[test]
    fn test_specific_trade_agreement() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("DE".to_string(), Some("DE-BY".to_string())).expect("Valid DE-BY region"),
            Region::new("DE".to_string(), Some("DE-BE".to_string())).expect("Valid DE-BE region"),
            TransactionType::B2C,
        )
        .with_trade_agreement_override(TradeAgreementOverride::UseAgreement("EU".to_string()));

        // The EU B2C rule replaces the same-country origin default
        assert!(matches!(
            scenario.determine_calculation_type(&db),
            Err(ProcessingError::SellerStatusRequired)
        ));
        let above = scenario
            .clone()
            .with_seller_status(SellerStatus::AboveThreshold);
        assert_eq!(
            above.determine_calculation_type(&db).ok(),
            Some(TaxCalculationType::Destination)
        );
    }

    #[test]
    fn test_exempt_vat_rate() {
        let db = setup();
        let mut scenario = TaxScenario::new(
            Region::new("GB".to_string(), None).expect("Valid UK region"),
            Region::new("GB".to_string(), None).expect("Valid UK region"),
            TransactionType::B2C,
        );
        scenario.vat_rate = Some(VatRate::Exempt);

        let rates = scenario.get_rates(&db).expect("Rates should be found");
        assert_eq!(rates.len(), 1);
        assert_eq!(rates[0].rate, 0.0);
        assert!(matches!(rates[0].tax_type, TaxType::VAT(VatRate::Exempt)));
    }

    #[test]
    fn test_decimal_german_vat_calculation() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("DE".to_string(), None).expect("Valid German region"),
            Region::new("DE".to_string(), None).expect("Valid German region"),
            TransactionType::B2C,
        );

        let tax = scenario
            .calculate_tax_decimal(dec!(100.00), &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, dec!(19.00)); // Germany's VAT rate with precise decimal calculation
    }

    #[test]
    fn test_decimal_quebec_gst_qst_large_amount() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("CA".to_string(), Some("CA-QC".to_string()))
                .expect("Valid Canadian QC region"),
            Region::new("CA".to_string(), Some("CA-QC".to_string()))
                .expect("Valid Canadian QC region"),
            TransactionType::B2C,
        );

        let amount = dec!(7999999.99);
        let decimal_tax = scenario
            .calculate_tax_decimal(amount, &db)
            .expect("Decimal tax calculation should succeed");
        let float_tax = scenario
            .calculate_tax(7999999.99, &db)
            .expect("Float tax calculation should succeed");

        // 7999999.99 * (0.05 + 0.09975)
        assert_eq!(decimal_tax, dec!(1197999.9985025));
        assert_eq!(float_tax, 1198000.0);
    }

    #[test]
    fn test_negative_amount_gives_negative_tax() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("DE".to_string(), None).expect("Valid German region"),
            Region::new("DE".to_string(), None).expect("Valid German region"),
            TransactionType::B2C,
        );

        let tax = scenario
            .calculate_tax(-100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, -19.0);
    }

    #[test]
    fn test_negative_amount_quebec() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("CA".to_string(), Some("CA-QC".to_string()))
                .expect("Valid Canadian QC region"),
            Region::new("CA".to_string(), Some("CA-QC".to_string()))
                .expect("Valid Canadian QC region"),
            TransactionType::B2C,
        );

        // GST -5.00, QST -100.00 * 0.09975 = -9.975
        let decimal_tax = scenario
            .calculate_tax_decimal(dec!(-100.00), &db)
            .expect("Tax calculation should succeed");
        assert_eq!(decimal_tax, dec!(-14.975));

        let tax = scenario
            .calculate_tax(-100.0, &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, -14.98);
    }

    #[test]
    fn test_non_finite_amount_is_invalid() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("DE".to_string(), None).expect("Valid German region"),
            Region::new("DE".to_string(), None).expect("Valid German region"),
            TransactionType::B2C,
        );

        for amount in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(
                scenario.calculate_tax(amount, &db),
                Err(ProcessingError::InvalidAmount)
            ));
        }
    }

    #[test]
    fn test_rounding_half_away_from_zero() {
        let db = setup();
        let scenario = TaxScenario::new(
            Region::new("CA".to_string(), Some("CA-AB".to_string()))
                .expect("Valid Canadian AB region"),
            Region::new("CA".to_string(), Some("CA-AB".to_string()))
                .expect("Valid Canadian AB region"),
            TransactionType::B2C,
        );

        // GST 5%: 0.50 -> 0.025, 20.10 -> 1.005
        let cases = [(0.50, 0.03), (-0.50, -0.03), (20.10, 1.01), (-20.10, -1.01)];
        for (amount, expected) in cases {
            let tax = scenario
                .calculate_tax(amount, &db)
                .expect("Tax calculation should succeed");
            assert_eq!(tax, expected, "amount {amount}");
        }

        let decimal_tax = scenario
            .calculate_tax_decimal(dec!(-20.10), &db)
            .expect("Tax calculation should succeed");
        assert_eq!(decimal_tax, dec!(-1.005));
    }

    #[test]
    fn test_us_resale_certificate_zero_rated_any_seller_status() {
        let db = setup();
        for destination in ["US-CA", "US-NY"] {
            let mut scenario = TaxScenario::new(
                region("US", Some("US-CA")),
                region("US", Some(destination)),
                TransactionType::B2B,
            );
            scenario.has_resale_certificate = true;
            for status in SELLER_STATUSES {
                assert_eq!(
                    tax_with(&scenario, status, &db),
                    0.0,
                    "{destination} {status:?}"
                );
            }
            assert_eq!(
                scenario.determine_calculation_type(&db).ok(),
                Some(TaxCalculationType::ZeroRated)
            );
        }
    }

    #[test]
    fn test_california_in_state_b2c_any_seller_status() {
        let db = setup();
        let scenario = TaxScenario::new(
            region("US", Some("US-CA")),
            region("US", Some("US-CA")),
            TransactionType::B2C,
        );
        assert_eq!(
            scenario.determine_calculation_type(&db).ok(),
            Some(TaxCalculationType::Origin)
        );
        for status in SELLER_STATUSES {
            // California statewide rate: 7.25%
            assert_eq!(tax_with(&scenario, status, &db), 7.25, "{status:?}");
        }
    }

    #[test]
    fn test_us_interstate_b2b_without_certificate_by_seller_status() {
        let db = setup();
        let scenario = TaxScenario::new(
            region("US", Some("US-CA")),
            region("US", Some("US-WA")),
            TransactionType::B2B,
        );
        assert_seller_status_required(&scenario, &db);
        assert_eq!(
            tax_with(&scenario, Some(SellerStatus::AboveThreshold), &db),
            6.50
        );
        assert_eq!(
            tax_with(&scenario, Some(SellerStatus::BelowThreshold), &db),
            0.0
        );
    }

    #[test]
    fn test_canadian_interprovincial_by_seller_status() {
        let db = setup();
        for transaction_type in [TransactionType::B2C, TransactionType::B2B] {
            let scenario = TaxScenario::new(
                region("CA", Some("CA-BC")),
                region("CA", Some("CA-ON")),
                transaction_type,
            );
            assert_seller_status_required(&scenario, &db);
            // Ontario HST 13%
            assert_eq!(
                tax_with(&scenario, Some(SellerStatus::AboveThreshold), &db),
                13.00
            );
            assert_eq!(
                tax_with(&scenario, Some(SellerStatus::BelowThreshold), &db),
                0.0
            );
        }
    }

    #[test]
    fn test_german_interregional_is_origin() {
        let db = setup();
        let scenario = TaxScenario::new(
            region("DE", Some("DE-BY")),
            region("DE", Some("DE-BE")),
            TransactionType::B2C,
        );
        assert_eq!(
            scenario.determine_calculation_type(&db).ok(),
            Some(TaxCalculationType::Origin)
        );
        assert_eq!(tax_with(&scenario, None, &db), 19.00);
    }

    #[test]
    fn test_same_country_no_agreement_override_is_origin() {
        let db = setup();
        let scenario = TaxScenario::new(
            region("US", Some("US-CA")),
            region("US", Some("US-WA")),
            TransactionType::B2C,
        )
        .with_trade_agreement_override(TradeAgreementOverride::NoAgreement);
        assert_eq!(
            scenario.determine_calculation_type(&db).ok(),
            Some(TaxCalculationType::Origin)
        );
        // California rate
        assert_eq!(tax_with(&scenario, None, &db), 7.25);
    }

    #[test]
    fn test_eu_cross_border_b2b_needs_no_seller_status() {
        let db = setup();
        let scenario =
            TaxScenario::new(region("DE", None), region("FR", None), TransactionType::B2B);
        assert_eq!(
            scenario.determine_calculation_type(&db).ok(),
            Some(TaxCalculationType::ReverseCharge)
        );
        assert_eq!(tax_with(&scenario, None, &db), 0.0);
    }

    #[test]
    fn test_gcc_cross_border_b2c_destination_without_seller_status() {
        let db = setup();
        let scenario =
            TaxScenario::new(region("AE", None), region("SA", None), TransactionType::B2C);
        // Saudi VAT 15%
        assert_eq!(tax_with(&scenario, None, &db), 15.00);
    }

    #[test]
    fn test_foreign_seller_digital_always_flagged_destination() {
        let db = setup();
        let mut scenario =
            TaxScenario::new(region("TH", None), region("DE", None), TransactionType::B2C);
        scenario.is_digital_product_or_service = true;
        // German VAT 19%
        assert_eq!(tax_with(&scenario, None, &db), 19.00);
    }

    #[test]
    fn test_foreign_seller_non_digital_or_b2b_zero_rated() {
        let db = setup();
        let goods = TaxScenario::new(region("TH", None), region("DE", None), TransactionType::B2C);
        assert_eq!(tax_with(&goods, None, &db), 0.0);

        let mut b2b_digital =
            TaxScenario::new(region("TH", None), region("DE", None), TransactionType::B2B);
        b2b_digital.is_digital_product_or_service = true;
        assert_eq!(tax_with(&b2b_digital, None, &db), 0.0);
    }

    #[test]
    fn test_foreign_seller_digital_threshold_flagged_by_seller_status() {
        let db = setup();
        let mut scenario =
            TaxScenario::new(region("DE", None), region("NO", None), TransactionType::B2C);
        scenario.is_digital_product_or_service = true;
        assert_seller_status_required(&scenario, &db);
        // Norwegian VAT 25%
        assert_eq!(
            tax_with(&scenario, Some(SellerStatus::AboveThreshold), &db),
            25.00
        );
        assert_eq!(
            tax_with(&scenario, Some(SellerStatus::BelowThreshold), &db),
            0.0
        );
    }

    #[test]
    fn test_foreign_seller_digital_unflagged_zero_rated() {
        let db = setup();
        let mut scenario =
            TaxScenario::new(region("DE", None), region("AR", None), TransactionType::B2C);
        scenario.is_digital_product_or_service = true;
        assert_eq!(tax_with(&scenario, None, &db), 0.0);
    }

    #[test]
    fn test_us_destination_without_region_is_region_not_found() {
        let db = setup();
        let domestic =
            TaxScenario::new(region("US", None), region("US", None), TransactionType::B2C);
        let interstate = TaxScenario::new(
            region("US", Some("US-CA")),
            region("US", None),
            TransactionType::B2C,
        )
        .with_seller_status(SellerStatus::AboveThreshold);
        for scenario in [domestic, interstate] {
            assert!(matches!(
                scenario.get_rates(&db),
                Err(ProcessingError::DatabaseError(
                    DatabaseError::RegionNotFound(_)
                ))
            ));
        }
    }

    #[test]
    fn test_canadian_destination_without_province_is_region_not_found() {
        let db = setup();
        let domestic =
            TaxScenario::new(region("CA", None), region("CA", None), TransactionType::B2C);
        let mut foreign_digital =
            TaxScenario::new(region("TH", None), region("CA", None), TransactionType::B2C)
                .with_seller_status(SellerStatus::AboveThreshold);
        foreign_digital.is_digital_product_or_service = true;
        for scenario in [domestic, foreign_digital] {
            assert!(matches!(
                scenario.get_rates(&db),
                Err(ProcessingError::DatabaseError(
                    DatabaseError::RegionNotFound(_)
                ))
            ));
        }
    }

    #[test]
    fn test_gst_country_without_regions_needs_no_region() {
        let db = setup();
        let scenario =
            TaxScenario::new(region("AU", None), region("AU", None), TransactionType::B2C);
        // Australia: 10% GST
        assert_eq!(tax_with(&scenario, None, &db), 10.0);
    }

    #[test]
    fn test_region_validation() {
        assert!(Region::new("XK".to_string(), None).is_ok());
        assert!(Region::new("XK".to_string(), Some("XK-01".to_string())).is_err());
        assert!(Region::new("US".to_string(), Some("US-CA".to_string())).is_ok());
        assert!(Region::new("US".to_string(), Some("CA-ON".to_string())).is_err());
    }

    #[test]
    fn test_zero_rated_rate_lines() {
        let db = setup();

        let vat_destination =
            TaxScenario::new(region("TH", None), region("DE", None), TransactionType::B2C);
        let rates = vat_destination
            .get_rates(&db)
            .expect("Rates should be found");
        assert_eq!(rates.len(), 1);
        assert_eq!(rates[0].tax_type, TaxType::VAT(VatRate::Zero));
        assert_eq!(rates[0].rate, 0.0);

        let non_vat_destination = TaxScenario::new(
            region("CA", Some("CA-BC")),
            region("CA", Some("CA-ON")),
            TransactionType::B2C,
        )
        .with_seller_status(SellerStatus::BelowThreshold);
        let rates = non_vat_destination
            .get_rates(&db)
            .expect("Rates should be found");
        assert!(rates.is_empty());
    }

    fn domestic(country: &str) -> TaxScenario {
        TaxScenario::new(
            region(country, None),
            region(country, None),
            TransactionType::B2C,
        )
    }

    fn lines(scenario: &TaxScenario, db: &TaxDatabase) -> Vec<(TaxType, f64)> {
        scenario
            .get_rates(db)
            .expect("Rates should be found")
            .into_iter()
            .map(|r| {
                assert!(!r.compound);
                (r.tax_type, r.rate)
            })
            .collect()
    }

    #[test]
    fn test_cameroon_vat_with_cac_levy() {
        let db = setup();
        let scenario = domestic("CM");
        assert_eq!(
            lines(&scenario, &db),
            vec![
                (TaxType::VAT(VatRate::Standard), 0.175),
                (TaxType::Levy("CAC".to_string()), 0.0175),
            ]
        );
        let tax = scenario
            .calculate_tax_decimal(dec!(100), &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, dec!(19.25));
    }

    #[test]
    fn test_congo_vat_with_centimes_additionnels() {
        let db = setup();
        let scenario = domestic("CG");
        assert_eq!(
            lines(&scenario, &db),
            vec![
                (TaxType::VAT(VatRate::Standard), 0.18),
                (TaxType::Levy("Centimes additionnels".to_string()), 0.009),
            ]
        );
        let tax = scenario
            .calculate_tax_decimal(dec!(100), &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, dec!(18.9));
    }

    #[test]
    fn test_congo_reduced_rate_levy_follows_reduced_vat() {
        let db = setup();
        let mut scenario = domestic("CG");
        scenario.vat_rate = Some(VatRate::Reduced);
        assert_eq!(
            lines(&scenario, &db),
            vec![
                (TaxType::VAT(VatRate::Reduced), 0.05),
                (TaxType::Levy("Centimes additionnels".to_string()), 0.0025),
            ]
        );
        let tax = scenario
            .calculate_tax_decimal(dec!(100), &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, dec!(5.25));
    }

    #[test]
    fn test_zero_exempt_and_reverse_charge_have_no_levies() {
        let db = setup();

        let export = TaxScenario::new(region("DE", None), region("CM", None), TransactionType::B2C);
        assert_eq!(
            lines(&export, &db),
            vec![(TaxType::VAT(VatRate::Zero), 0.0)]
        );
        assert_eq!(tax_with(&export, None, &db), 0.0);

        for vat_rate in [VatRate::Zero, VatRate::Exempt, VatRate::ReverseCharge] {
            let mut scenario = domestic("CG");
            scenario.vat_rate = Some(vat_rate.clone());
            assert_eq!(
                lines(&scenario, &db),
                vec![(TaxType::VAT(vat_rate.clone()), 0.0)]
            );
            assert_eq!(tax_with(&scenario, None, &db), 0.0, "{vat_rate:?}");
        }
    }

    #[test]
    fn test_price_based_levies() {
        let countries = r#"{"GH": {
            "type": "vat", "currency": "GHS", "standard_rate": 0.15,
            "levies": [
                {"name": "NHIL", "rate": 0.025, "base": "price", "source": {"url": "https://example.org"}},
                {"name": "GETFund", "rate": 0.025, "base": "price"}
            ]
        }}"#;
        let db = TaxDatabase::from_json(countries, "{}").expect("Test data should load");
        let scenario = domestic("GH");
        assert_eq!(
            lines(&scenario, &db),
            vec![
                (TaxType::VAT(VatRate::Standard), 0.15),
                (TaxType::Levy("NHIL".to_string()), 0.025),
                (TaxType::Levy("GETFund".to_string()), 0.025),
            ]
        );
        let tax = scenario
            .calculate_tax_decimal(dec!(100), &db)
            .expect("Tax calculation should succeed");
        assert_eq!(tax, dec!(20));
    }

    #[test]
    fn test_levy_tax_type_serde_round_trip() {
        let levy = TaxType::Levy("CAC".to_string());
        let json = serde_json::to_string(&levy).expect("TaxType should serialize");
        assert_eq!(json, r#"{"type":"levy","content":"CAC"}"#);
        let back: TaxType = serde_json::from_str(&json).expect("TaxType should deserialize");
        assert_eq!(back, levy);
    }

    #[test]
    fn load_included_db() {
        let _ = TaxDatabase::new();
    }
}
