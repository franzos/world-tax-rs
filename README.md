# Calculate TAX Rates Worldwide

This is meant to be used to calculate B2B/B2C rates on sales.

Every ISO 3166-1 country either has a rate, is recorded as having no VAT/GST, or is on an explicit unknown list and returns `DatabaseError::CountryNotFound`. That's 185 entries in the data (Kosovo included) and 65 unknown. Rules are in place to handle some special cases, including sales within, and from the EU, between GCC countries, Canadian provinces and US states.

## Warning

I cannot guarantee that this is 100% accurate, nor up to date.

Best practice:

- Check the rates and trade agreements (JSON)
- Run tests for your specific use case
- Ask your accountant

If something is off, I'd appreciate a PR.

## Usage

Quick preview:

```rs
// Load the database from included JSON files
let db = TaxDatabase::new()?;

// Load the database from your own JSON files
let rates_json_data = include_str!("../vat_rates.json");
let agreements_json_data = include_str!("../trade_agreements.json");
let db = TaxDatabase::from_json(rates_json_data, agreements_json_data)?;


// German B2C scenario
let scenario = TaxScenario::new(
    Region::new("DE".to_string(), None).expect("Valid German region"),
    Region::new("DE".to_string(), None).expect("Valid German region"),
    TransactionType::B2C,
);
let tax = scenario.calculate_tax(100.0, &db).expect("Tax calculation should succeed");
assert_eq!(tax, 19.0); // Germany's MWST

let rates = scenario.get_rates(&db).expect("Rates should be available");
assert_eq!(rates.len(), 1);
assert_eq!(rates[0].rate, 0.19);
assert_eq!(rates[0].tax_type, TaxType::VAT(VatRate::Standard));
assert_eq!(rates[0].compound, false);


// EU B2B scenario
let scenario = TaxScenario::new(
    Region::new("DE".to_string(), None).expect("Valid German region"),
    Region::new("FR".to_string(), None).expect("Valid French region"),
    TransactionType::B2B,
);

let tax = scenario.calculate_tax(100.0, &db).expect("Tax calculation should succeed");
assert_eq!(tax, 0.0); // EU reverse charge mechanism


// EU B2C scenario; the seller status decides between origin and destination
let scenario = TaxScenario::new(
    Region::new("DE".to_string(), None).expect("Valid German region"),
    Region::new("FR".to_string(), None).expect("Valid French region"),
    TransactionType::B2C,
);
assert!(matches!(
    scenario.calculate_tax(100.0, &db),
    Err(ProcessingError::SellerStatusRequired)
));

let below = scenario.clone().with_seller_status(SellerStatus::BelowThreshold);
assert_eq!(below.calculate_tax(100.0, &db).expect("Tax calculation should succeed"), 19.0); // German VAT

let above = scenario.with_seller_status(SellerStatus::AboveThreshold);
assert_eq!(above.calculate_tax(100.0, &db).expect("Tax calculation should succeed"), 20.0); // French VAT


// EU export
let scenario = TaxScenario::new(
    Region::new("DE".to_string(), None).expect("Valid German region"),
    Region::new("TH".to_string(), None).expect("Valid Thai region"),
    TransactionType::B2C,
);

let tax = scenario.calculate_tax(100.0, &db).expect("Tax calculation should succeed");
assert_eq!(tax, 0.0); // Export of goods from the EU to a non-EU country is zero-rated


// Digital service from the US to a German consumer
let mut scenario = TaxScenario::new(
    Region::new("US".to_string(), Some("US-CA".to_string())).expect("Valid US-CA region"),
    Region::new("DE".to_string(), None).expect("Valid German region"),
    TransactionType::B2C,
);
scenario.is_digital_product_or_service = true;

let tax = scenario.calculate_tax(100.0, &db).expect("Tax calculation should succeed");
assert_eq!(tax, 19.0); // Germany taxes foreign digital sellers from the first sale


// USA B2C scenario; seller is above Washington's economic nexus threshold
let scenario = TaxScenario::new(
    Region::new("US".to_string(), Some("US-CA".to_string())).expect("Valid US-CA region"),
    Region::new("US".to_string(), Some("US-WA".to_string())).expect("Valid US-WA region"),
    TransactionType::B2C,
)
.with_seller_status(SellerStatus::AboveThreshold);

let tax = scenario.calculate_tax(100.0, &db).expect("Tax calculation should succeed");
assert_eq!(tax, 6.5); // Washington state sales tax rate for remote sellers


// Canadian B2C scenario; domestic sales never need a seller status
let scenario = TaxScenario::new(
    Region::new("CA".to_string(), Some("CA-BC".to_string())).expect("Valid Canadian BC region"),
    Region::new("CA".to_string(), Some("CA-BC".to_string())).expect("Valid Canadian BC region"),
    TransactionType::B2C,
);

let tax = scenario.calculate_tax(100.0, &db).expect("Tax calculation should succeed");
assert_eq!(tax, 12.0); // GST (5%) + PST (7%) for British Columbia


// Canadian B2C: More options
let ca_interprovincial = TaxScenario {
    source_region: Region::new("CA".to_string(), Some("CA-BC".to_string())).expect("Country and region code is invalid"),
    destination_region: Region::new("CA".to_string(), Some("CA-ON".to_string())).expect("Country and region code is invalid"),
    transaction_type: TransactionType::B2C,
    trade_agreement_override: None,
    is_digital_product_or_service: false,
    has_resale_certificate: false,
    vat_rate: None,
    seller_status: Some(SellerStatus::AboveThreshold),
};

let tax = ca_interprovincial.calculate_tax(100.0, &db).expect("Tax calculation should succeed");
assert_eq!(tax, 13.0); // Ontario HST
```

`calculate_tax` takes an `f64` and rounds to 2 decimal places, half away from zero; it returns `ProcessingError::InvalidAmount` for NaN and infinities. Negative amounts (refunds) give negative tax. Use `calculate_tax_decimal` for the unrounded `Decimal` result.

Refer to the tests for more examples.

### Seller status

Many rules depend on how much the seller sells into a destination over a year, not on the amount of a single sale. The library can't know that, so you state it through `TaxScenario.seller_status` (or `with_seller_status`):

- `SellerStatus::AboveThreshold`: above the destination's registration threshold, or registered there
- `SellerStatus::BelowThreshold`: below the threshold and not registered there

It's `None` by default. It's required when a threshold rule applies:

- EU cross-border B2C (goods and digital services)
- US interstate sales (economic nexus), B2C and B2B without a resale certificate
- Canadian interprovincial sales (small-supplier rule)
- B2C digital sales into a country that taxes foreign sellers once they pass its own threshold

When it's required and unset, the calculation returns `ProcessingError::SellerStatusRequired`. Sales within the same country and region never need it.

The `threshold`, `threshold_currency` and `threshold_note` fields in `trade_agreements.json` document what the status refers to (for example EUR 10,000 for the EU, CAD 30,000 for Canada). The library doesn't compare them against anything.

### Calculation type

Options are:
- `TaxCalculationType::Origin`: Calculated based on the source
- `TaxCalculationType::Destination`: Calculated based on the destination
- `TaxCalculationType::ReverseCharge`: Commonly found in EU B2B transactions
- `TaxCalculationType::ZeroRated`: No tax
- `TaxCalculationType::Exempt`: Tax is exempt
- `TaxCalculationType::None`: No calculation

Lastly, this is mostly for internal use:
- `TaxCalculationType::ThresholdBased`: resolved to one of the above by the seller status

#### EU-Example

A seller established in one EU member state has a single EUR 10,000 threshold for B2C sales to other member states. It covers distance sales of goods and telecom, broadcasting and electronic services together, in the current or the preceding calendar year. Below it, the seller charges their own country's VAT (`TaxCalculationType::Origin`); above it, the buyer's (`TaxCalculationType::Destination`). The same applies with `is_digital_product_or_service` set.

#### Foreign sellers of digital services

A cross-border sale without a trade agreement is zero-rated, with one exception: a B2C digital sale into a country that makes foreign sellers charge its VAT/GST. 71 countries are flagged in the data; for some the destination rate applies from the first sale, for others only once the seller is above that country's threshold (`SellerStatus::AboveThreshold`).

#### United States

US rates are state sales tax only; county and city sales tax isn't covered. A US sale needs a state (`US-CA`, not `US`), otherwise the rate lookup returns `DatabaseError::RegionNotFound`. A B2B sale into the US with a resale certificate (`has_resale_certificate`) is zero-rated.

#### Canada

A Canadian sale needs a province or territory (`CA-ON`, not `CA`), otherwise the rate lookup returns `DatabaseError::RegionNotFound`: the tax is 5% GST alone, GST plus PST or QST, or one HST line, depending on the province.

#### Malaysia

Malaysia has no VAT. The data holds the 8% service tax, which is what applies to services including digital services from foreign sellers; goods under the 5% or 10% sales tax aren't modelled.

#### Levies

Some countries charge levies next to VAT that go on the invoice as their own lines. For those, `get_rates` returns the VAT line followed by one `TaxType::Levy(name)` line per levy, and the tax includes them. Cameroon, for example, returns 17.5% VAT and a 1.75% `CAC` line (centimes additionnels communaux), 19.25 on 100. Each line's rate is a fraction of the net price, worked out from the levy's `base`:

- `price`: the levy is charged on the net price, so the line's rate is the levy's rate (Ghana: NHIL and GETFund at 2.5% each next to 15% VAT, 20 on 100)
- `tax`: the levy is charged on the VAT, so the line's rate is the levy's rate times the VAT rate (Cameroon: 10% of 17.5%)

Levies only come with a positive VAT rate; a zero-rated, exempt or reverse-charged sale returns the single VAT line.

### Trade agreements

Trade agreements are selected automatically, but you may override them by providing a `trade_agreement_override` in the `TaxScenario`.

Options are:

- `TradeAgreementOverride::UseAgreement(String)`
- `TradeAgreementOverride::NoAgreement`

Valid trade agreements are:

- `EU` (customs union)
- `GCC` (customs union)
- `US` (federal state)
- `CA` (federal state)

There's no input validation at the moment.

### Frontend

If you have a JS/TS frontend, you can use [rust_iso3166-ts](https://github.com/franzos/rust_iso3166-ts) to access countries and subdivisions provided by `rust_iso3166` to make sure your inputs are identical.

### TypeScript Types

Generate TypeScript types using [typeshare](https://1password.github.io/typeshare/):

```bash
cargo install typeshare-cli
typeshare . --lang=typescript --output-file=types.ts
```

## Update Rates

```bash
guix shell python -- python3 get_vat_rates.py
```

`get_vat_rates.py` builds `vat_rates.json` from three layers, later layers winning:

1. [node-sales-tax](https://github.com/valeriansaliou/node-sales-tax): the base for all countries
2. The European Commission's [TEDB](https://ec.europa.eu/taxation_customs/tedb/) VAT service: the 27 EU members; the script fails if it's unreachable
3. `rate_overrides.json`: hand-kept corrections and additions

Every country and state in `vat_rates.json` carries a `source`. A CI workflow runs the script every two weeks and opens a PR naming the sources when the rates change.

To add an override, put the country (or a state under its `states`) into `countries` in `rate_overrides.json`, with the fields that differ and a `source` holding an https `url` and an `effective` date (`YYYY-MM-DD`); the script rejects entries without both. A country can carry `levies`, each with a `name`, a `rate` between 0 and 1, a `base` (`price` or `tax`) and its own `source`; an override's list replaces the country's list. The same file holds the `foreign_seller_digital` flags (`always` or `threshold_based`, also with a `source`) and the `unknown` countries, each with a `reason`. Overrides that match the upstream value are listed in `override-report.txt` and can be removed.

## Test

```bash
RUST_LOG=debug cargo test -- --nocapture
RUST_LOG=debug cargo test -- --test-threads=1 --nocapture
```

## Development

Compile and start server:

```bash
guix shell -m manifest.scm
cargo build
```

Clippy:

```bash
docker run --rm -v $(pwd):/app -w /app rust:1.82 sh \
-c "rustup component add clippy && cargo clippy \
--all-targets --all-features -- -D warnings"
```

Format:

```bash
docker run --rm -v $(pwd):/app -w /app rust:1.82 sh \
-c "rustup component add rustfmt && cargo fmt --all" 
```

## Credit

The tax rates are updated from the following sources:
- https://github.com/valeriansaliou/node-sales-tax/blob/master/res/sales_tax_rates.json
- https://ec.europa.eu/taxation_customs/tedb/ (European Commission, Taxes in Europe Database)
- The sources listed per entry in `rate_overrides.json`

Countries and states input is validated using:
- https://github.com/rust-iso/rust_iso3166
