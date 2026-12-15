import datetime
import json
import os
import re
import tempfile
import urllib.error
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET

BASE_URL = "https://github.com/valeriansaliou/node-sales-tax/raw/master/res/sales_tax_rates.json"
TEDB_URL = os.environ.get("TEDB_URL", "https://ec.europa.eu/taxation_customs/tedb/ws/")
TEDB_SOURCE_URL = "https://ec.europa.eu/taxation_customs/tedb/ws/VatRetrievalService.wsdl"
OVERRIDES_FILE = "rate_overrides.json"
OUTPUT_FILE = "vat_rates.json"
REPORT_FILE = "override-report.txt"
TIMEOUT = 120

TAX_TYPES = {"vat", "gst", "pst", "hst", "qst", "none"}
RATE_KEYS = {"standard_rate", "reduced_rate", "reduced_rate_alt", "super_reduced_rate", "parking_rate"}
COUNTRY_KEYS = RATE_KEYS | {"type", "currency", "vat_name", "vat_abbr", "states", "levies", "source"}
LEVY_KEYS = {"name", "rate", "base", "source"}
LEVY_BASES = {"price", "tax"}
STATE_KEYS = {"standard_rate", "type", "source"}
REQUIRED_NEW_COUNTRY = {"type", "currency", "standard_rate"}
REQUIRED_NEW_STATE = {"standard_rate", "type"}
DIGITAL_RULES = {"always", "threshold_based"}
COUNTRY_CODE = re.compile(r"[A-Z]{2}")
ISO_DATE = re.compile(r"\d{4}-\d{2}-\d{2}")

EU_MEMBERS = [
    "AT", "BE", "BG", "CY", "CZ", "DE", "DK", "EE", "EL", "ES", "FI", "FR", "HR", "HU",
    "IE", "IT", "LT", "LU", "LV", "MT", "NL", "PL", "PT", "RO", "SE", "SI", "SK",
]
TEDB_TO_ISO = {"EL": "GR"}

SOAP_NS = "{http://schemas.xmlsoap.org/soap/envelope/}"
TYPES = "urn:ec.europa.eu:taxud:tedb:services:v1:IVatRetrievalService:types"
T = "{" + TYPES + "}"
RATE_FIELDS = {
    "DEFAULT": "standard_rate",
    "REDUCED_RATE": "reduced",
    "SUPER_REDUCED_RATE": "super_reduced_rate",
    "PARKING_RATE": "parking_rate",
}
# Regional rates, Article 105a(2) carry-overs, and fossil fuel rates that end in 2030.
EXCLUDED_CATEGORIES = {"REGION", "TEMPORARY_EXEMPTION_RATE", "FOSSIL_FUEL"}


def fetch_json(url: str) -> dict:
    with urllib.request.urlopen(url, timeout=TIMEOUT) as response:
        if response.status != 200:
            raise ValueError(f"{url} returned HTTP {response.status}")
        return json.load(response)


def convert_base(data: dict) -> dict:
    source = {"url": BASE_URL}
    result = {}
    for country_code, country_data in data.items():
        converted = {
            "type": country_data.get("type", "none"),
            "currency": country_data.get("currency", ""),
            "standard_rate": country_data.get("rate", 0),
            "source": source,
        }
        if "states" in country_data:
            converted["states"] = {
                f"{country_code}-{state_code}": {
                    "standard_rate": state_data.get("rate", 0),
                    "type": state_data.get("type", "none"),
                    "source": source,
                }
                for state_code, state_data in country_data["states"].items()
            }
        result[country_code] = converted
    return result


def soap_fault(root: ET.Element) -> str | None:
    fault = root.find(f"{SOAP_NS}Body/{SOAP_NS}Fault")
    if fault is None:
        return None
    return fault.findtext("faultstring") or "unknown SOAP fault"


def fetch_tedb(situation_on: datetime.date) -> ET.Element:
    members = "".join(f"<t:isoCode>{m}</t:isoCode>" for m in EU_MEMBERS)
    envelope = (
        '<soapenv:Envelope xmlns:soapenv="http://schemas.xmlsoap.org/soap/envelope/"'
        ' xmlns:m="urn:ec.europa.eu:taxud:tedb:services:v1:IVatRetrievalService"'
        f' xmlns:t="{TYPES}"><soapenv:Body><m:retrieveVatRatesReqMsg>'
        f"<t:memberStates>{members}</t:memberStates>"
        f"<t:situationOn>{situation_on.isoformat()}</t:situationOn>"
        "</m:retrieveVatRatesReqMsg></soapenv:Body></soapenv:Envelope>"
    )
    request = urllib.request.Request(
        TEDB_URL,
        data=envelope.encode(),
        headers={
            "Content-Type": "text/xml; charset=utf-8",
            "SOAPAction": '"urn:ec.europa.eu:taxud:tedb:services:v1:VatRetrievalService/RetrieveVatRates"',
        },
    )
    try:
        with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
            status, body = response.status, response.read()
    except urllib.error.HTTPError as e:
        status, body = e.code, e.read()
    try:
        root = ET.fromstring(body)
    except ET.ParseError as e:
        raise ValueError(f"TEDB returned HTTP {status} with unparseable XML: {e}") from e
    fault = soap_fault(root)
    if fault is not None:
        raise ValueError(f"TEDB SOAP fault (HTTP {status}): {fault}")
    if status != 200:
        raise ValueError(f"TEDB returned HTTP {status}")
    return root


def single(member: str, field: str, values: set) -> float:
    if len(values) != 1:
        raise ValueError(f"{member}: expected one {field}, got {sorted(values)}")
    return next(iter(values))


def tedb_rates(root: ET.Element) -> dict:
    found = {}
    for result in root.iter(f"{T}vatRateResults"):
        # "VAT - Import - " and "VAT - Canary Islands - " mark schemes other than domestic VAT.
        if (result.findtext(f"{T}comment") or "").startswith("VAT - "):
            continue
        category = result.findtext(f"{T}category/{T}identifier")
        if category in EXCLUDED_CATEGORIES:
            continue
        field = RATE_FIELDS.get(result.findtext(f"{T}rate/{T}type"))
        if field is None:
            continue
        if field == "standard_rate" and any(
            result.find(f"{T}{tag}") is not None for tag in ("category", "cnCodes", "cpaCodes")
        ):
            continue
        member = result.findtext(f"{T}memberState")
        value = result.findtext(f"{T}rate/{T}value")
        if value is None:
            raise ValueError(f"{member}: {field} without a value")
        value = float(value)
        found.setdefault(member, {}).setdefault(field, set()).add(value)

    rates = {}
    for member in EU_MEMBERS:
        values = found.get(member, {})
        fields = {"standard_rate": single(member, "standard rate", values.get("standard_rate", set()))}
        reduced = sorted(values.get("reduced", ()), reverse=True)
        if len(reduced) > 2:
            raise ValueError(f"{member}: more than two reduced rates: {reduced}")
        fields.update(zip(("reduced_rate", "reduced_rate_alt"), reduced))
        for field in ("super_reduced_rate", "parking_rate"):
            if field in values:
                fields[field] = single(member, field, values[field])
        rates[TEDB_TO_ISO.get(member, member)] = {k: round(v / 100, 6) for k, v in fields.items()}
    return rates


def apply_tedb(countries: dict, rates: dict) -> None:
    for code, fields in rates.items():
        if code not in countries:
            raise ValueError(f"{code} missing from base data")
        countries[code].update(fields, source={"url": TEDB_SOURCE_URL})
        # Base-layer states of members are rate deltas (Canary Islands, Ceuta, Melilla), not rates.
        countries[code].pop("states", None)


def check_source(where: str, entry: dict) -> None:
    source = entry.get("source")
    if not isinstance(source, dict) or set(source) != {"url", "effective"}:
        raise ValueError(f"{where}: source must be an object with exactly url and effective")
    url, effective = source["url"], source["effective"]
    parts = urllib.parse.urlsplit(url) if isinstance(url, str) else None
    if parts is None or parts.scheme != "https" or not parts.netloc:
        raise ValueError(f"{where}: source.url must be an https URL, got {url!r}")
    if not isinstance(effective, str) or not ISO_DATE.fullmatch(effective):
        raise ValueError(f"{where}: source.effective must be YYYY-MM-DD, got {effective!r}")
    try:
        datetime.date.fromisoformat(effective)
    except ValueError:
        raise ValueError(f"{where}: source.effective is not a valid date: {effective!r}") from None


def check_fields(where: str, entry: dict, allowed: set) -> None:
    if not isinstance(entry, dict):
        raise ValueError(f"{where}: must be an object")
    unknown = set(entry) - allowed
    if unknown:
        raise ValueError(f"{where}: unknown fields {sorted(unknown)}")
    if set(entry) != {"states"}:
        check_source(where, entry)
    for key, value in entry.items():
        if key in RATE_KEYS:
            if isinstance(value, bool) or not isinstance(value, (int, float)) or not 0 <= value < 1:
                raise ValueError(f"{where}: {key} must be a number in [0, 1), got {value!r}")
        elif key == "type" and value not in TAX_TYPES:
            raise ValueError(f"{where}: type must be one of {sorted(TAX_TYPES)}, got {value!r}")
        elif key == "currency" and not (isinstance(value, str) and re.fullmatch(r"[A-Z]{3}", value)):
            raise ValueError(f"{where}: currency must be an ISO 4217 code, got {value!r}")
        elif key in ("vat_name", "vat_abbr") and not (isinstance(value, str) and value):
            raise ValueError(f"{where}: {key} must be a non-empty string")
        elif key == "levies":
            check_levies(f"{where}.levies", value)


def check_levies(where: str, levies: list) -> None:
    if not isinstance(levies, list):
        raise ValueError(f"{where}: must be a list")
    names = set()
    for i, levy in enumerate(levies):
        at = f"{where}[{i}]"
        if not isinstance(levy, dict) or set(levy) != LEVY_KEYS:
            raise ValueError(f"{at}: must be an object with exactly {sorted(LEVY_KEYS)}")
        name, rate = levy["name"], levy["rate"]
        if not isinstance(name, str) or not name.strip():
            raise ValueError(f"{at}: name must be a non-empty string")
        if name in names:
            raise ValueError(f"{at}: duplicate name {name!r}")
        names.add(name)
        if isinstance(rate, bool) or not isinstance(rate, (int, float)) or not 0 < rate < 1:
            raise ValueError(f"{at}: rate must be a number in (0, 1), got {rate!r}")
        if levy["base"] not in LEVY_BASES:
            raise ValueError(f"{at}: base must be one of {sorted(LEVY_BASES)}, got {levy['base']!r}")
        check_source(at, levy)


def check_country_code(where: str, code: str) -> None:
    if not COUNTRY_CODE.fullmatch(code):
        raise ValueError(f"{where}: {code!r} is not an ISO 3166-1 alpha-2 code")


def load_overrides(path: str) -> dict:
    with open(path) as f:
        overrides = json.load(f)
    if not isinstance(overrides, dict) or set(overrides) != {"countries", "foreign_seller_digital", "unknown"}:
        raise ValueError(f"{path}: top level must have exactly countries, foreign_seller_digital, unknown")
    if not all(isinstance(v, dict) for v in overrides.values()):
        raise ValueError(f"{path}: countries, foreign_seller_digital and unknown must be objects")

    for code, entry in overrides["countries"].items():
        where = f"countries.{code}"
        check_country_code(where, code)
        check_fields(where, entry, COUNTRY_KEYS)
        states = entry.get("states", {})
        if not isinstance(states, dict):
            raise ValueError(f"{where}.states: must be an object")
        for state_code, state in states.items():
            if not re.fullmatch(rf"{code}-[A-Z0-9]{{1,3}}", state_code):
                raise ValueError(f"{where}.states: {state_code!r} is not an ISO 3166-2 code of {code}")
            check_fields(f"{where}.states.{state_code}", state, STATE_KEYS)

    for code, flag in overrides["foreign_seller_digital"].items():
        where = f"foreign_seller_digital.{code}"
        check_country_code(where, code)
        if not isinstance(flag, dict) or not set(flag) <= {"rule", "threshold", "source"}:
            raise ValueError(f"{where}: allowed fields are rule, threshold, source")
        check_source(where, flag)
        if flag.get("rule") not in DIGITAL_RULES:
            raise ValueError(f"{where}: rule must be one of {sorted(DIGITAL_RULES)}")
        threshold = flag.get("threshold")
        if threshold is not None and (isinstance(threshold, bool) or not isinstance(threshold, (int, float, str))):
            raise ValueError(f"{where}: threshold must be a number or a string")

    for code, entry in overrides["unknown"].items():
        where = f"unknown.{code}"
        check_country_code(where, code)
        if not isinstance(entry, dict) or set(entry) != {"reason"} or not isinstance(entry["reason"], str) or not entry["reason"]:
            raise ValueError(f"{where}: must be an object with a non-empty reason")
        for section in ("countries", "foreign_seller_digital"):
            if code in overrides[section]:
                raise ValueError(f"{where}: also listed in {section}")
    return overrides


def merge_fields(where: str, target: dict, entry: dict, stale: list) -> None:
    for key, value in entry.items():
        if key in ("states", "source"):
            continue
        if key in target and target[key] == value:
            stale.append(f"{where}.{key} = {json.dumps(value)}")
        target[key] = value
    if "source" in entry:
        target["source"] = entry["source"]


def apply_overrides(countries: dict, overrides: dict) -> list:
    stale = []
    for code, entry in overrides["countries"].items():
        if code not in countries:
            missing = REQUIRED_NEW_COUNTRY - set(entry)
            if missing:
                raise ValueError(f"countries.{code}: not in lower layers, missing {sorted(missing)}")
        country = countries.setdefault(code, {})
        merge_fields(code, country, entry, stale)
        if country.get("levies") and country.get("type") != "vat":
            raise ValueError(f"countries.{code}: levies need type vat, got {country.get('type')!r}")
        for state_code, state_entry in entry.get("states", {}).items():
            states = country.setdefault("states", {})
            if state_code not in states:
                missing = REQUIRED_NEW_STATE - set(state_entry)
                if missing:
                    raise ValueError(f"countries.{code}.states.{state_code}: not in lower layers, missing {sorted(missing)}")
            merge_fields(f"{code}.states.{state_code}", states.setdefault(state_code, {}), state_entry, stale)

    for code, flag in overrides["foreign_seller_digital"].items():
        if code not in countries:
            raise ValueError(f"foreign_seller_digital.{code}: country not in data")
        countries[code]["foreign_seller_digital"] = flag

    for code in overrides["unknown"]:
        countries.pop(code, None)
    return sorted(stale)


def write_atomic(path: str, text: str) -> None:
    fd, tmp = tempfile.mkstemp(dir=os.path.dirname(os.path.abspath(path)), suffix=".tmp")
    try:
        with os.fdopen(fd, "w") as f:
            f.write(text)
        os.chmod(tmp, 0o644)
        os.replace(tmp, path)
    except BaseException:
        os.unlink(tmp)
        raise


def main():
    overrides = load_overrides(OVERRIDES_FILE)
    countries = convert_base(fetch_json(BASE_URL))
    apply_tedb(countries, tedb_rates(fetch_tedb(datetime.date.today())))
    stale = apply_overrides(countries, overrides)
    write_atomic(REPORT_FILE, "".join(f"{line}\n" for line in stale))
    write_atomic(OUTPUT_FILE, json.dumps(countries, indent=2, sort_keys=True) + "\n")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as e:
        raise SystemExit(f"error: {e}")
