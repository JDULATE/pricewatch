//! Price, currency and availability extraction.
//!
//! Order (see CLAUDE.md): JSON-LD `Product` first, CSS selectors second.
//! A price is never invented: when nothing valid is found the caller gets `None`.

use std::str::FromStr;

use rust_decimal::Decimal;
use scraper::{Html, Selector};
use serde_json::Value;

/// How a price was obtained; shown in the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    JsonLd,
    Selectors,
}

impl Method {
    pub fn label(self) -> &'static str {
        match self {
            Method::JsonLd => "JSON-LD",
            Method::Selectors => "selectores CSS",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Extracted {
    pub price: Decimal,
    pub currency: Option<String>,
    /// `None` when the page does not say.
    pub in_stock: Option<bool>,
    pub method: Method,
}

/// Parses a price written in common formats: `1.234,56`, `1,234.56`, `45.000`,
/// `19,99`, `₡ 45 000`, `$19.99`. Returns the first number found.
pub fn parse_price(raw: &str) -> Option<Decimal> {
    let chars: Vec<char> = raw.chars().collect();
    let start = chars.iter().position(|c| c.is_ascii_digit())?;

    let mut token = String::new();
    let mut i = start;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() || c == '.' || c == ',' {
            token.push(c);
            i += 1;
        } else if matches!(c, ' ' | '\u{a0}' | '\u{202f}')
            && !token.contains(['.', ','])
            && is_space_thousands(&chars, i + 1)
        {
            // "1 234" style thousands separator
            i += 1;
        } else {
            break;
        }
    }

    let token = token.trim_matches(['.', ',']);
    if token.is_empty() {
        return None;
    }
    let normalized = normalize_number(token)?;
    Decimal::from_str(&normalized).ok()
}

/// True if `chars[from..]` starts with exactly three digits not followed by a digit.
fn is_space_thousands(chars: &[char], from: usize) -> bool {
    let digits = chars[from.min(chars.len())..]
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .count();
    digits == 3
}

fn normalize_number(token: &str) -> Option<String> {
    let last_dot = token.rfind('.');
    let last_comma = token.rfind(',');
    match (last_dot, last_comma) {
        (Some(d), Some(c)) => {
            let (dec, thou) = if d > c { ('.', ',') } else { (',', '.') };
            let cleaned: String = token.chars().filter(|&ch| ch != thou).collect();
            Some(cleaned.replace(dec, "."))
        }
        (Some(_), None) => Some(single_separator(token, '.')),
        (None, Some(_)) => Some(single_separator(token, ',')),
        (None, None) => Some(token.to_string()),
    }
}

fn single_separator(token: &str, sep: char) -> String {
    let count = token.matches(sep).count();
    let (before, after) = token.rsplit_once(sep).unwrap_or((token, ""));
    // Several separators, or exactly three digits after one (and a non-zero
    // integer part), mean thousands: "1.234", "1,234,567".
    let thousands = count > 1 || (after.len() == 3 && before != "0");
    if thousands {
        token.chars().filter(|&c| c != sep).collect()
    } else {
        token.replace(sep, ".")
    }
}

/// Extracts price data from `application/ld+json` blocks.
#[cfg(test)]
pub fn extract_json_ld(html: &str) -> Option<Extracted> {
    json_ld_in(&Html::parse_document(html))
}

fn json_ld_in(doc: &Html) -> Option<Extracted> {
    let selector = Selector::parse(r#"script[type="application/ld+json" i]"#).ok()?;
    for script in doc.select(&selector) {
        let text: String = script.text().collect();
        let Ok(value) = serde_json::from_str::<Value>(text.trim()) else {
            continue;
        };
        let mut products = Vec::new();
        collect_products(&value, &mut products);
        if let Some(found) = products.into_iter().find_map(from_product) {
            return Some(found);
        }
    }
    None
}

fn collect_products<'a>(value: &'a Value, out: &mut Vec<&'a Value>) {
    match value {
        Value::Array(items) => items.iter().for_each(|v| collect_products(v, out)),
        Value::Object(map) => {
            if is_product(value) {
                out.push(value);
            }
            if let Some(graph) = map.get("@graph") {
                collect_products(graph, out);
            }
        }
        _ => {}
    }
}

fn is_product(value: &Value) -> bool {
    match value.get("@type") {
        Some(Value::String(t)) => t == "Product",
        Some(Value::Array(ts)) => ts.iter().any(|t| t.as_str() == Some("Product")),
        _ => false,
    }
}

fn from_product(product: &Value) -> Option<Extracted> {
    let mut offers = Vec::new();
    collect_offers(product.get("offers")?, &mut offers);
    offers.into_iter().find_map(|(offer, inherited)| {
        let price = offer_price(offer).filter(|p| *p > Decimal::ZERO)?;
        let currency = offer
            .get("priceCurrency")
            .or_else(|| offer.get("priceSpecification")?.get("priceCurrency"))
            .and_then(Value::as_str)
            .map(|s| s.trim().to_uppercase())
            .filter(|s| !s.is_empty());
        let availability = offer.get("availability").and_then(Value::as_str);
        let in_stock = availability.and_then(map_availability).or(inherited);
        Some(Extracted {
            price,
            currency,
            in_stock,
            method: Method::JsonLd,
        })
    })
}

/// Flattens `offers` into (offer, availability inherited from its parent).
/// Children of an `AggregateOffer` come before the aggregate itself, because
/// concrete offers carry the real availability.
fn collect_offers<'a>(value: &'a Value, out: &mut Vec<(&'a Value, Option<bool>)>) {
    match value {
        Value::Array(items) => items.iter().for_each(|v| collect_offers(v, out)),
        Value::Object(_) => {
            let inherited = value
                .get("availability")
                .and_then(Value::as_str)
                .and_then(map_availability);
            if let Some(children) = value.get("offers") {
                let mut nested = Vec::new();
                collect_offers(children, &mut nested);
                out.extend(nested.into_iter().map(|(o, a)| (o, a.or(inherited))));
            }
            out.push((value, inherited));
        }
        _ => {}
    }
}

fn offer_price(offer: &Value) -> Option<Decimal> {
    for key in ["price", "lowPrice"] {
        if let Some(p) = offer.get(key).and_then(value_to_price) {
            return Some(p);
        }
    }
    match offer.get("priceSpecification")? {
        Value::Array(specs) => specs
            .iter()
            .find_map(|s| s.get("price").and_then(value_to_price)),
        spec => spec.get("price").and_then(value_to_price),
    }
}

fn value_to_price(value: &Value) -> Option<Decimal> {
    match value {
        Value::String(s) => parse_price(s),
        // JSON numbers are exact decimal literals: no thousands heuristic.
        Value::Number(n) => Decimal::from_str(&n.to_string()).ok(),
        _ => None,
    }
}

fn map_availability(raw: &str) -> Option<bool> {
    let name = raw.rsplit(['/', '#']).next().unwrap_or(raw).trim();
    match name.to_ascii_lowercase().as_str() {
        "instock" | "limitedavailability" | "onlineonly" | "instoreonly" => Some(true),
        "outofstock" | "soldout" | "discontinued" | "preorder" | "presale" | "backorder" => {
            Some(false)
        }
        _ => None,
    }
}

/// Why no price could be extracted. Messages are shown in the report.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ExtractError {
    #[error("la página no tiene JSON-LD con precio y el producto no define price_selector")]
    NoPriceSource,
    #[error("el selector '{0}' no es válido")]
    InvalidSelector(String),
    #[error("el selector '{0}' no coincide con ningún elemento de la página")]
    SelectorNoMatch(String),
    #[error("el selector '{selector}' devolvió '{text}', que no es un precio válido")]
    BadPriceText { selector: String, text: String },
}

/// Full extraction: JSON-LD first, then the configured CSS selectors.
pub fn extract(
    html: &str,
    price_selector: Option<&str>,
    stock_selector: Option<&str>,
) -> Result<Extracted, ExtractError> {
    let doc = Html::parse_document(html);

    if let Some(mut found) = json_ld_in(&doc) {
        if found.in_stock.is_none() {
            if let Some(sel) = stock_selector {
                found.in_stock = stock_from_selector(&doc, sel)?;
            }
        }
        return Ok(found);
    }

    let sel = price_selector.ok_or(ExtractError::NoPriceSource)?;
    let (price, currency) = price_from_selector(&doc, sel)?;
    let in_stock = match stock_selector {
        Some(s) => stock_from_selector(&doc, s)?,
        None => None,
    };
    Ok(Extracted {
        price,
        currency,
        in_stock,
        method: Method::Selectors,
    })
}

fn parse_selector(sel: &str) -> Result<Selector, ExtractError> {
    Selector::parse(sel).map_err(|_| ExtractError::InvalidSelector(sel.to_string()))
}

fn element_text(el: scraper::ElementRef) -> String {
    el.text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn price_from_selector(doc: &Html, sel: &str) -> Result<(Decimal, Option<String>), ExtractError> {
    let selector = parse_selector(sel)?;
    let el = doc
        .select(&selector)
        .next()
        .ok_or_else(|| ExtractError::SelectorNoMatch(sel.to_string()))?;

    let text = element_text(el);
    let candidates = [
        el.value().attr("content").map(str::to_string),
        el.value().attr("data-price").map(str::to_string),
        Some(text.clone()),
    ];
    for candidate in candidates.into_iter().flatten() {
        if let Some(price) = parse_price(&candidate).filter(|p| *p > Decimal::ZERO) {
            return Ok((price, detect_currency(&candidate)));
        }
    }
    Err(ExtractError::BadPriceText {
        selector: sel.to_string(),
        text,
    })
}

fn detect_currency(text: &str) -> Option<String> {
    let upper = text.to_uppercase();
    if upper.contains("US$") || upper.contains("USD") {
        Some("USD".into())
    } else if upper.contains('₡') || upper.contains("CRC") {
        Some("CRC".into())
    } else if upper.contains('€') || upper.contains("EUR") {
        Some("EUR".into())
    } else {
        None
    }
}

/// `Ok(None)` when the selector matches nothing (availability unknown).
fn stock_from_selector(doc: &Html, sel: &str) -> Result<Option<bool>, ExtractError> {
    const OUT_OF_STOCK: [&str; 7] = [
        "agotado",
        "sin stock",
        "sin existencias",
        "no disponible",
        "out of stock",
        "sold out",
        "unavailable",
    ];
    let selector = parse_selector(sel)?;
    let Some(el) = doc.select(&selector).next() else {
        return Ok(None);
    };
    if el.value().attr("disabled").is_some() {
        return Ok(Some(false));
    }
    let text = element_text(el).to_lowercase();
    Ok(Some(!OUT_OF_STOCK.iter().any(|w| text.contains(w))))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEL_PRICE: &str = include_str!("../tests/fixtures/selectors_price.html");
    const SEL_ATTR: &str = include_str!("../tests/fixtures/selectors_attr_outofstock.html");
    const SEL_BAD: &str = include_str!("../tests/fixtures/selectors_bad_price.html");

    #[test]
    fn selectors_read_text_and_stock() {
        let e = extract(SEL_PRICE, Some(".precio"), Some(".stock")).unwrap();
        assert_eq!(e.price, "45000".parse().unwrap());
        assert_eq!(e.currency.as_deref(), Some("CRC"));
        assert_eq!(e.in_stock, Some(true));
        assert_eq!(e.method, Method::Selectors);
    }

    #[test]
    fn selectors_prefer_data_attributes_over_text() {
        let e = extract(SEL_ATTR, Some("#p"), None).unwrap();
        assert_eq!(e.price, "1299.99".parse().unwrap());
        assert_eq!(e.in_stock, None);
    }

    #[test]
    fn selectors_detect_currency_from_content_attribute() {
        let e = extract(SEL_ATTR, Some("meta.p2"), Some(".stock")).unwrap();
        assert_eq!(e.price, "1299.99".parse().unwrap());
        assert_eq!(e.currency.as_deref(), Some("USD"));
        assert_eq!(e.in_stock, Some(false));
    }

    #[test]
    fn disabled_element_means_out_of_stock() {
        let e = extract(SEL_ATTR, Some("#p"), Some("button.buy")).unwrap();
        assert_eq!(e.in_stock, Some(false));
    }

    #[test]
    fn stock_selector_without_match_is_unknown() {
        let e = extract(SEL_PRICE, Some(".precio"), Some(".nope")).unwrap();
        assert_eq!(e.in_stock, None);
    }

    #[test]
    fn json_ld_wins_over_selectors() {
        let html = include_str!("../tests/fixtures/jsonld_simple.html");
        let e = extract(html, Some(".precio"), None).unwrap();
        assert_eq!(e.method, Method::JsonLd);
    }

    #[test]
    fn stock_selector_fills_missing_json_ld_availability() {
        let html = r#"<script type="application/ld+json">
            {"@type":"Product","offers":{"price":"100","priceCurrency":"CRC"}}</script>
            <p class="s">Agotado</p>"#;
        let e = extract(html, None, Some(".s")).unwrap();
        assert_eq!(e.method, Method::JsonLd);
        assert_eq!(e.in_stock, Some(false));
    }

    #[test]
    fn errors_explain_what_failed() {
        assert_eq!(
            extract(SEL_PRICE, None, None),
            Err(ExtractError::NoPriceSource)
        );
        assert_eq!(
            extract(SEL_PRICE, Some(".nope"), None),
            Err(ExtractError::SelectorNoMatch(".nope".into()))
        );
        assert_eq!(
            extract(SEL_BAD, Some(".precio"), None),
            Err(ExtractError::BadPriceText {
                selector: ".precio".into(),
                text: "Consultar precio".into()
            })
        );
        assert_eq!(
            extract(SEL_PRICE, Some("div["), None),
            Err(ExtractError::InvalidSelector("div[".into()))
        );
    }

    fn dec(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    #[test]
    fn price_formats() {
        let cases = [
            ("45000", "45000"),
            ("45.000", "45000"),
            ("45.000,50", "45000.50"),
            ("1,234.56", "1234.56"),
            ("1.234.567,50", "1234567.50"),
            ("1,234,567", "1234567"),
            ("19,99", "19.99"),
            ("19.99", "19.99"),
            ("$19.99", "19.99"),
            ("₡ 45 000", "45000"),
            ("₡45.000,00 IVA incluido.", "45000.00"),
            ("1 234,56 €", "1234.56"),
            ("US$ 1,299.00", "1299.00"),
            ("0.123", "0.123"),
            ("10 - 20", "10"),
            ("Desde 19.99 100 unidades", "19.99"),
        ];
        for (raw, expected) in cases {
            assert_eq!(parse_price(raw), Some(dec(expected)), "input: {raw}");
        }
    }

    #[test]
    fn price_garbage_is_none() {
        for raw in ["", "agotado", "₡", ".,", "Consultar precio"] {
            assert_eq!(parse_price(raw), None, "input: {raw}");
        }
    }

    #[test]
    fn simple_product() {
        let e = extract_json_ld(include_str!("../tests/fixtures/jsonld_simple.html")).unwrap();
        assert_eq!(e.price, dec("42000"));
        assert_eq!(e.currency.as_deref(), Some("CRC"));
        assert_eq!(e.in_stock, Some(true));
        assert_eq!(e.method, Method::JsonLd);
    }

    #[test]
    fn graph_with_type_array_comma_price_and_out_of_stock() {
        let e = extract_json_ld(include_str!(
            "../tests/fixtures/jsonld_graph_outofstock.html"
        ))
        .unwrap();
        assert_eq!(e.price, dec("1234567.50"));
        assert_eq!(e.currency.as_deref(), Some("CRC"));
        assert_eq!(e.in_stock, Some(false));
    }

    #[test]
    fn array_with_aggregate_offer_and_price_specification() {
        let e = extract_json_ld(include_str!(
            "../tests/fixtures/jsonld_array_aggregate.html"
        ))
        .unwrap();
        assert_eq!(e.price, dec("19.99"));
        assert_eq!(e.currency.as_deref(), Some("USD"));
        assert_eq!(e.in_stock, Some(true));
    }

    #[test]
    fn invalid_json_and_missing_offers_give_none() {
        let html = include_str!("../tests/fixtures/jsonld_none.html");
        assert_eq!(extract_json_ld(html), None);
    }

    #[test]
    fn page_without_json_ld_gives_none() {
        assert_eq!(extract_json_ld("<html><body>hola</body></html>"), None);
    }

    #[test]
    fn zero_price_is_not_accepted() {
        let html = r#"<script type="application/ld+json">
            {"@type":"Product","offers":{"price":"0","priceCurrency":"CRC"}}</script>"#;
        assert_eq!(extract_json_ld(html), None);
    }

    #[test]
    fn availability_names() {
        assert_eq!(map_availability("https://schema.org/InStock"), Some(true));
        assert_eq!(map_availability("SoldOut"), Some(false));
        assert_eq!(
            map_availability("http://schema.org/Discontinued"),
            Some(false)
        );
        assert_eq!(map_availability("Whatever"), None);
    }
}
