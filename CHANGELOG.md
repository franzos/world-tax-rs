# Change Log

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](http://keepachangelog.com/)

## [0.6.1] - 2026-12-15

### Fixed

- Rate data loads when `serde_json` is built with `arbitrary_precision`

## [0.6.0] - 2026-12-15

### Added

- `SellerStatus` (`AboveThreshold`, `BelowThreshold`), `TaxScenario.seller_status` and `with_seller_status`
- `ProcessingError::SellerStatusRequired` when a threshold rule applies and the seller status is unset
- Destination tax on B2C digital sales into 71 countries flagged as taxing foreign sellers (`Country.foreign_seller_digital`); countries without an official source for the rule stay unflagged
- Every ISO 3166-1 country has a rate, no VAT/GST, or is listed as unknown (`CountryNotFound`)
- `TaxDatabase::country_codes()`
- `source` on every country and state in `vat_rates.json`
- `rate_overrides.json` for hand-kept rates, each with a source URL and effective date
- `threshold_currency` and `threshold_note` on `TaxRuleConfig`
- Reference cases from official sources, data coverage tests and a test over all country and region pairs
- `TaxType::Levy`, `Levy`, `LevyBase` and `Country.levies`: levies charged next to VAT come back as their own lines
- Levy lines for Ghana (NHIL, GETFund), Cameroon (CAC) and Congo (centimes additionnels)

### Changed

- Breaking: `ignore_threshold` replaced by `seller_status`; thresholds describe the seller's annual sales and aren't compared against the amount
- Breaking: `get_rates(db)` and `determine_calculation_type(db)` no longer take `amount`
- Breaking: `TaxRuleConfig::resolve` replaces `by_threshold`, `by_digital_product_threshold` and `by_threshold_or_digital_product_threshold`
- Breaking: removed the digital threshold fields on `TaxRuleConfig`, `AppliesTo`, `TradeAgreement.default_applicable`, `TradeAgreement.applies_to` and `TaxRules.external_export`
- Breaking: a US rate lookup without a state, or a Canadian one without a province, returns `DatabaseError::RegionNotFound`
- Breaking: `Region::new` rejects a region that belongs to another country (`US` with `CA-ON`) and accepts Kosovo (`XK`)
- `calculate_tax` computes in `Decimal` and rounds to 2 decimal places, half away from zero
- EU rates come from the European Commission's TEDB instead of `eu-vat-rates`; `vat_name` and `vat_abbr` are empty for EU members
- Breaking: an EU rate a member doesn't have is absent instead of 0, so asking for it returns `VatRateNotFound` (for example `VatRate::SuperReduced` for Germany)
- Breaking: with two reduced EU rates, `reduced_rate` is the higher one and `reduced_rate_alt` the lower (Austria: 13% and 10%, were 10% and 13%)
- Breaking: `TaxType` has a `Levy(String)` variant, so exhaustive matches need an arm for it
- Cameroon is 17.5% VAT plus CAC of 10% of the VAT, total unchanged at 19.25% (was one 19.25% VAT line)
- Ireland's 4.8% super-reduced rate and the parking rates of Austria and Ireland are gone (not in TEDB)
- Upstream rate changes: Bahrain 10%, Ecuador 15%, Kazakhstan 16%, Russia 22%
- Rate update PR names the sources and stale overrides

Migration:

- `scenario.ignore_threshold = true` becomes `scenario.with_seller_status(SellerStatus::AboveThreshold)`; set `BelowThreshold` for a seller under the threshold and not registered in the destination
- Struct literals of `TaxScenario` drop `ignore_threshold` and add `seller_status`
- `get_rates(amount, &db)` becomes `get_rates(&db)`, `determine_calculation_type(&db, amount)` becomes `determine_calculation_type(&db)`
- Canadian HST provinces return one HST line with the combined rate (Ontario 13%, was 8%)
- Canadian PST and QST apply to the price before GST (British Columbia 12.00 on 100, was 12.35)
- Thailand is 7% (was 10%); Qatar and Kuwait have no VAT (were 5%)

### Fixed

- EU B2C digital services follow the EUR 10,000 threshold shared with goods, instead of always using the destination rate
- Ontario 13%, New Brunswick, Newfoundland and Labrador, Prince Edward Island 15%, Nova Scotia 14% (HST)
- Alberta, Yukon, Northwest Territories and Nunavut charge 5% GST (were 0)
- Quebec 14.975%, British Columbia 12% (no compounding on GST)
- Thailand 7%, Qatar and Kuwait 0% (no VAT)
- US state rates checked against the state tax authorities: California 7.25%, Arizona 5.6%, Arkansas 6.5%, Connecticut 6.35%, Louisiana 5%, Maine 5.5%, New Jersey 6.625%, New Mexico 4.875%, North Carolina 4.75%, Ohio 5.75%, South Dakota 4.2%, Utah 6.1%, Virginia 5.3%
- Sri Lanka 18%, Pakistan 18%, Zimbabwe 15.5%, Bolivia 13%, Bahamas 10%, Suriname 10%, Liechtenstein 8.1%, Malaysia 8% (service tax), Aruba 7%
- Congo 18.9% with centimes additionnels of 5% of the VAT (was 18%), 5.25% at the reduced rate (was 5%)
- Ghana 20% in total: 15% VAT plus NHIL and GETFund at 2.5% each on the price (was 15%)
- Jersey and Papua New Guinea return GST instead of VAT
- Brazil and Eritrea have no single official rate and return `CountryNotFound`
- `calculate_tax` returns `InvalidAmount` for NaN and infinities; negative amounts (refunds) give negative tax

## [0.5.2] - 2026-07-02

### Added

- CI workflow to check tax rates every two weeks and open a PR on change

### Changed

- Update dependencies (rust_iso3166 0.2, strum 0.28)
- Apply clippy suggestions

### Fixed

- Update tax rates (EE, FI, RO, SK, CZ, LT, IL, Nova Scotia, Kansas)

## [0.5.1]

### Changed

- Apply some clippy suggestions
- Update dependencies

## [0.5.0]

### Added

- Typeshare to generate TypeScript, Go and other types
- CI automation to publish to crates.io

## [0.4.0]

### Changed

- Use ISO 3166-2 for regions (US, California: 'CA' -> 'US-CA')

## [0.3.1]

### Added

- `calculate_tax_decimal` function to calculate tax for decimal numbers

## [0.3.0]

### Changed

- Bump depdenencies
- More comments to improve usability
- Cleanup exports: All important types are now re-exported in `lib.rs`

### Removed

- `TaxScenario.calculation_type`: Unnecessary
- `TaxType::CompoundTax`: Unnecessary

### Fixed

- Calculation of rates for Quebec (CA), B2C

## [0.2.1]

### Changed

- Improve handling when used as part of an API (snake_case, lowercase serialization)

## [0.2.0]

### Added

- More explicit when something couldn't be found or matched
- Error handling: ProcessingError, DatabaseError

## [0.1.4]

### Changed

- TaxType, VatRate, TaxRate: Macro to Serialize and Deserialize

## [0.1.3]

### Added

- Helper to load database with included rates `TaxDatabase::new()`

## [0.1.2]

### Added

- new `get_rates` function to access the rates directly

### Changed

- Removed unnecessary `main.rs` file
- Refactor tests to satisfy compiler warnings

## [0.1.1]

### Added

- Input validation for countries and regions (states)