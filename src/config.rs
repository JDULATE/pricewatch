//! Loads and validates `productos.toml`.

use std::path::Path;

use anyhow::{bail, Context, Result};
use rust_decimal::Decimal;
use serde::Deserialize;
use toml::Spanned;

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub settings: Settings,
    pub products: Vec<Product>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub timezone: String,
    pub currency_default: String,
    pub send_only_if_changes: bool,
    pub min_seconds_per_domain: u64,
    pub max_requests_per_domain: u32,
    pub user_agent: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            timezone: "America/Costa_Rica".into(),
            currency_default: "CRC".into(),
            send_only_if_changes: false,
            min_seconds_per_domain: 10,
            max_requests_per_domain: 5,
            user_agent: "pricewatch/0.1".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Product {
    pub name: String,
    pub url: url::Url,
    pub target_price: Option<Decimal>,
    pub alert_on_drop_percent: Option<Decimal>,
    pub alert_on_stock: bool,
    pub price_selector: Option<String>,
    pub stock_selector: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default)]
    settings: Settings,
    #[serde(default)]
    product: Vec<RawProduct>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProduct {
    name: Spanned<String>,
    url: Spanned<String>,
    target_price: Option<Spanned<Decimal>>,
    alert_on_drop_percent: Option<Spanned<Decimal>>,
    #[serde(default)]
    alert_on_stock: bool,
    price_selector: Option<String>,
    stock_selector: Option<String>,
}

/// Reads and validates the configuration file at `path`.
pub fn load(path: &Path) -> Result<Config> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("cannot read config file {}", path.display()))?;
    parse(&text)
}

/// Parses and validates configuration text.
pub fn parse(text: &str) -> Result<Config> {
    let raw: RawConfig = toml::from_str(text).map_err(|e| {
        let line = e.span().map(|s| line_of(text, s.start));
        match line {
            Some(l) => anyhow::anyhow!("invalid configuration at line {l}: {}", e.message()),
            None => anyhow::anyhow!("invalid configuration: {}", e.message()),
        }
    })?;

    validate_settings(&raw.settings)?;

    let mut products = Vec::with_capacity(raw.product.len());
    for p in raw.product {
        products.push(validate_product(text, p)?);
    }
    Ok(Config {
        settings: raw.settings,
        products,
    })
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())].matches('\n').count() + 1
}

fn validate_settings(s: &Settings) -> Result<()> {
    if s.timezone.parse::<chrono_tz::Tz>().is_err() {
        bail!("[settings] unknown timezone '{}'", s.timezone);
    }
    if s.currency_default.trim().is_empty() {
        bail!("[settings] currency_default must not be empty");
    }
    if s.max_requests_per_domain == 0 {
        bail!("[settings] max_requests_per_domain must be greater than 0");
    }
    if s.user_agent.trim().is_empty() {
        bail!("[settings] user_agent must not be empty");
    }
    Ok(())
}

fn validate_product(text: &str, p: RawProduct) -> Result<Product> {
    let line = line_of(text, p.name.span().start);
    let name = p.name.into_inner();
    let ctx = |msg: &str| anyhow::anyhow!("product '{name}' (line {line}): {msg}");

    if name.trim().is_empty() {
        bail!("product at line {line}: name must not be empty");
    }

    let raw_url = p.url.into_inner();
    let url =
        url::Url::parse(&raw_url).map_err(|e| ctx(&format!("invalid url '{raw_url}': {e}")))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(ctx(&format!("url '{raw_url}' must be http(s) with a host")));
    }

    let target_price = match p.target_price {
        Some(v) => {
            let v = v.into_inner();
            if v <= Decimal::ZERO {
                return Err(ctx("target_price must be greater than 0"));
            }
            Some(v)
        }
        None => None,
    };

    let alert_on_drop_percent = match p.alert_on_drop_percent {
        Some(v) => {
            let v = v.into_inner();
            if v <= Decimal::ZERO || v > Decimal::ONE_HUNDRED {
                return Err(ctx("alert_on_drop_percent must be in (0, 100]"));
            }
            Some(v)
        }
        None => None,
    };

    for (field, sel) in [
        ("price_selector", &p.price_selector),
        ("stock_selector", &p.stock_selector),
    ] {
        if let Some(s) = sel {
            if scraper::Selector::parse(s).is_err() {
                return Err(ctx(&format!("{field} '{s}' is not a valid CSS selector")));
            }
        }
    }

    Ok(Product {
        name,
        url,
        target_price,
        alert_on_drop_percent,
        alert_on_stock: p.alert_on_stock,
        price_selector: p.price_selector,
        stock_selector: p.stock_selector,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    #[test]
    fn example_file_is_valid() {
        let text = include_str!("../productos.example.toml");
        let cfg = parse(text).unwrap();
        assert_eq!(cfg.products.len(), 1);
        assert_eq!(cfg.products[0].target_price, Some(dec("45000")));
        assert_eq!(cfg.settings.min_seconds_per_domain, 10);
    }

    #[test]
    fn defaults_apply_without_settings() {
        let cfg = parse("[[product]]\nname = \"A\"\nurl = \"https://x.com/a\"\n").unwrap();
        assert_eq!(cfg.settings, Settings::default());
        assert!(!cfg.products[0].alert_on_stock);
    }

    #[test]
    fn decimal_prices_keep_precision() {
        let cfg =
            parse("[[product]]\nname = \"A\"\nurl = \"https://x.com/a\"\ntarget_price = 19.99\n")
                .unwrap();
        assert_eq!(cfg.products[0].target_price, Some(dec("19.99")));
    }

    fn err(text: &str) -> String {
        parse(text).unwrap_err().to_string()
    }

    #[test]
    fn invalid_url_names_product_and_line() {
        let e = err("[[product]]\nname = \"Bad\"\nurl = \"not a url\"\n");
        assert!(e.contains("'Bad'") && e.contains("line 2"), "{e}");
    }

    #[test]
    fn non_http_scheme_is_rejected() {
        let e = err("[[product]]\nname = \"A\"\nurl = \"ftp://x.com/a\"\n");
        assert!(e.contains("http(s)"), "{e}");
    }

    #[test]
    fn empty_name_is_rejected() {
        let e = err("[[product]]\nname = \" \"\nurl = \"https://x.com/a\"\n");
        assert!(e.contains("name must not be empty"), "{e}");
    }

    #[test]
    fn non_positive_target_price_is_rejected() {
        let e = err("[[product]]\nname = \"A\"\nurl = \"https://x.com/a\"\ntarget_price = 0\n");
        assert!(e.contains("target_price"), "{e}");
    }

    #[test]
    fn drop_percent_out_of_range_is_rejected() {
        let e = err(
            "[[product]]\nname = \"A\"\nurl = \"https://x.com/a\"\nalert_on_drop_percent = 150\n",
        );
        assert!(e.contains("alert_on_drop_percent"), "{e}");
    }

    #[test]
    fn unknown_timezone_is_rejected() {
        let e = err("[settings]\ntimezone = \"Mars/Base\"\n");
        assert!(e.contains("timezone"), "{e}");
    }

    #[test]
    fn zero_request_cap_is_rejected() {
        let e = err("[settings]\nmax_requests_per_domain = 0\n");
        assert!(e.contains("max_requests_per_domain"), "{e}");
    }

    #[test]
    fn invalid_css_selector_is_rejected() {
        let e = err(
            "[[product]]\nname = \"A\"\nurl = \"https://x.com/a\"\nprice_selector = \"div[\"\n",
        );
        assert!(e.contains("price_selector"), "{e}");
    }

    #[test]
    fn unknown_field_and_syntax_errors_report_line() {
        let e = err("[[product]]\nname = \"A\"\nurl = \"https://x.com/a\"\nbogus = 1\n");
        assert!(e.contains("line 4"), "{e}");
    }

    #[test]
    fn missing_file_reports_path() {
        let e = load(Path::new("definitely-missing.toml"))
            .unwrap_err()
            .to_string();
        assert!(e.contains("definitely-missing.toml"));
    }
}
