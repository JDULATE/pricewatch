//! Builds the daily report: Gmail-compatible HTML (inline styles) and plain text.

use chrono::{Datelike, NaiveDate};
use rust_decimal::Decimal;

use crate::evaluate::Event;

/// Everything the report needs to know about one product.
#[derive(Debug, Clone, PartialEq)]
pub struct ProductReport {
    pub name: String,
    pub url: String,
    pub currency: String,
    pub price: Option<Decimal>,
    pub previous: Option<Decimal>,
    pub min_price: Option<Decimal>,
    /// Label of the extraction method (see `extract::Method::label`).
    pub method: Option<String>,
    pub events: Vec<Event>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub date: NaiveDate,
    pub products: Vec<ProductReport>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Dropped,
    Target,
    BackInStock,
    OutOfStock,
    Raised,
    Unchanged,
    Errors,
}

const SECTIONS: [Section; 7] = [
    Section::Dropped,
    Section::Target,
    Section::BackInStock,
    Section::OutOfStock,
    Section::Raised,
    Section::Unchanged,
    Section::Errors,
];

impl Section {
    fn title(self) -> &'static str {
        match self {
            Section::Dropped => "Bajaron de precio",
            Section::Target => "Metas cumplidas",
            Section::BackInStock => "Volvieron a stock",
            Section::OutOfStock => "Agotados",
            Section::Raised => "Subieron de precio",
            Section::Unchanged => "Sin cambios",
            Section::Errors => "Errores",
        }
    }

    fn color(self) -> &'static str {
        match self {
            Section::Dropped | Section::Target => "#1a7f37",
            Section::BackInStock => "#0969da",
            Section::OutOfStock | Section::Errors => "#cf222e",
            Section::Raised => "#9a6700",
            Section::Unchanged => "#57606a",
        }
    }

    /// Description line of `product` in this section, or `None` if it does not belong.
    fn describe(self, product: &ProductReport) -> Option<String> {
        if self == Section::Unchanged {
            return product.events.is_empty().then(String::new);
        }
        product.events.iter().find_map(|e| {
            let matches = matches!(
                (self, e),
                (Section::Dropped, Event::PriceDropped { .. })
                    | (Section::Target, Event::TargetReached { .. })
                    | (Section::BackInStock, Event::BackInStock)
                    | (Section::OutOfStock, Event::WentOutOfStock)
                    | (Section::Raised, Event::PriceRaised { .. })
                    | (Section::Errors, Event::Error(_))
            );
            matches.then(|| describe_event(e, &product.currency))
        })
    }
}

fn describe_event(event: &Event, currency: &str) -> String {
    match event {
        Event::PriceDropped {
            amount, percent, ..
        } => format!(
            "Bajó {} ({} %)",
            money(*amount, currency),
            fmt_decimal(*percent)
        ),
        Event::PriceRaised {
            amount, percent, ..
        } => format!(
            "Subió {} ({} %)",
            money(*amount, currency),
            fmt_decimal(*percent)
        ),
        Event::TargetReached { target, .. } => {
            format!("Alcanzó tu meta de {}", money(*target, currency))
        }
        Event::BackInStock => "Volvió a estar en stock".into(),
        Event::WentOutOfStock => "Se agotó".into(),
        Event::Error(reason) => format!("Error: {reason}"),
    }
}

impl Report {
    pub fn has_events(&self) -> bool {
        self.products.iter().any(|p| !p.events.is_empty())
    }

    fn changed(&self) -> usize {
        self.products
            .iter()
            .filter(|p| p.events.iter().any(|e| !matches!(e, Event::Error(_))))
            .count()
    }

    fn errors(&self) -> usize {
        self.products
            .iter()
            .filter(|p| p.events.iter().any(|e| matches!(e, Event::Error(_))))
            .count()
    }

    pub fn title(&self) -> String {
        format!("Informe de precios – {}", short_date(self.date))
    }

    /// One-line summary: checked, with changes, with errors.
    pub fn summary(&self) -> String {
        let n = self.products.len();
        let (c, e) = (self.changed(), self.errors());
        format!(
            "{n} {} revisado{}, {c} con cambios, {e} con errores",
            if n == 1 { "producto" } else { "productos" },
            if n == 1 { "" } else { "s" },
        )
    }

    pub fn subject(&self) -> String {
        format!("{}: {}", self.title(), self.summary())
    }

    fn entries(&self, section: Section) -> Vec<(&ProductReport, String)> {
        self.products
            .iter()
            .filter_map(|p| section.describe(p).map(|d| (p, d)))
            .collect()
    }

    pub fn html(&self) -> String {
        let mut out = String::new();
        out.push_str(
            "<div style=\"font-family:-apple-system,Segoe UI,Roboto,Arial,sans-serif;\
             max-width:640px;margin:0 auto;color:#24292f\">",
        );
        out.push_str(&format!(
            "<h1 style=\"font-size:22px;margin:0 0 8px\">{}</h1>",
            escape(&self.title())
        ));
        out.push_str(&format!(
            "<p style=\"margin:0 0 20px;color:#57606a\">{}</p>",
            escape(&self.summary())
        ));

        for section in SECTIONS {
            let entries = self.entries(section);
            if entries.is_empty() {
                continue;
            }
            let heading = format!(
                "<span style=\"color:{}\">{} ({})</span>",
                section.color(),
                section.title(),
                entries.len()
            );
            let rows: String = entries
                .iter()
                .map(|(p, desc)| html_row(p, desc, section))
                .collect();
            let table =
                format!("<table width=\"100%\" cellpadding=\"0\" cellspacing=\"0\">{rows}</table>");
            if section == Section::Unchanged {
                out.push_str(&format!(
                    "<details style=\"margin:0 0 20px\"><summary style=\"cursor:pointer;\
                     font-size:16px;font-weight:600\">{heading}</summary>{table}</details>"
                ));
            } else {
                out.push_str(&format!(
                    "<h2 style=\"font-size:16px;margin:0 0 6px\">{heading}</h2>\
                     <div style=\"margin:0 0 20px\">{table}</div>"
                ));
            }
        }
        out.push_str("</div>");
        out
    }

    pub fn text(&self) -> String {
        let mut out = format!("{}\n{}\n", self.title(), self.summary());
        for section in SECTIONS {
            let entries = self.entries(section);
            if entries.is_empty() {
                continue;
            }
            out.push_str(&format!(
                "\n{} ({})\n",
                section.title().to_uppercase(),
                entries.len()
            ));
            for (p, desc) in entries {
                out.push_str(&format!("- {}", p.name));
                if !desc.is_empty() {
                    out.push_str(&format!(": {desc}"));
                }
                out.push('\n');
                let details = price_details(p);
                if !details.is_empty() {
                    out.push_str(&format!("  {details}\n"));
                }
                out.push_str(&format!("  {}\n", p.url));
            }
        }
        out
    }
}

fn html_row(p: &ProductReport, desc: &str, section: Section) -> String {
    let mut cell = format!(
        "<a href=\"{}\" style=\"color:#0969da;text-decoration:none;font-weight:600\">{}</a>",
        escape(&p.url),
        escape(&p.name)
    );
    if !desc.is_empty() {
        cell.push_str(&format!(
            "<br><span style=\"color:{}\">{}</span>",
            section.color(),
            escape(desc)
        ));
    }
    let details = price_details(p);
    if !details.is_empty() {
        cell.push_str(&format!(
            "<br><span style=\"color:#57606a;font-size:13px\">{}</span>",
            escape(&details)
        ));
    }
    format!("<tr><td style=\"padding:8px 0;border-bottom:1px solid #eaeef2\">{cell}</td></tr>")
}

/// "Precio actual: … · Anterior: … · Mínimo histórico: … · Método: …"
fn price_details(p: &ProductReport) -> String {
    let mut parts = Vec::new();
    if let Some(v) = p.price {
        parts.push(format!("Precio actual: {}", money(v, &p.currency)));
    }
    if let Some(v) = p.previous {
        parts.push(format!("Anterior: {}", money(v, &p.currency)));
    }
    if let Some(v) = p.min_price {
        parts.push(format!("Mínimo histórico: {}", money(v, &p.currency)));
    }
    if let Some(m) = &p.method {
        parts.push(format!("Método: {m}"));
    }
    parts.join(" · ")
}

/// "17 dic 2026"
fn short_date(date: NaiveDate) -> String {
    const MONTHS: [&str; 12] = [
        "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
    ];
    format!(
        "{} {} {}",
        date.day(),
        MONTHS[date.month0() as usize],
        date.year()
    )
}

/// Spanish-style number: `45.000`, `19,99`. Cents are shown only when non-zero.
fn fmt_decimal(value: Decimal) -> String {
    let rounded = value.round_dp(2);
    let negative = rounded.is_sign_negative() && !rounded.is_zero();
    let plain = rounded.abs().to_string();
    let (int_part, frac) = plain.split_once('.').unwrap_or((plain.as_str(), ""));
    let mut grouped = String::new();
    for (i, ch) in int_part.chars().enumerate() {
        if i > 0 && (int_part.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    let frac = frac.trim_end_matches('0');
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(&grouped);
    if !frac.is_empty() {
        out.push(',');
        out.push_str(&format!("{frac:0<2}"));
    }
    out
}

fn money(value: Decimal, currency: &str) -> String {
    let symbol = match currency {
        "CRC" => "₡".to_string(),
        "USD" => "US$".to_string(),
        "EUR" => "€".to_string(),
        other => format!("{other} "),
    };
    format!("{symbol}{}", fmt_decimal(value))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn product(name: &str, events: Vec<Event>) -> ProductReport {
        ProductReport {
            name: name.into(),
            url: format!("https://example.com/{name}"),
            currency: "CRC".into(),
            price: Some(dec("45000")),
            previous: Some(dec("50000")),
            min_price: Some(dec("44000")),
            method: Some("JSON-LD".into()),
            events,
        }
    }

    fn drop_event() -> Event {
        Event::PriceDropped {
            old: dec("50000"),
            new: dec("45000"),
            amount: dec("5000"),
            percent: dec("10.00"),
        }
    }

    fn report(products: Vec<ProductReport>) -> Report {
        Report {
            date: NaiveDate::from_ymd_opt(2026, 12, 17).unwrap(),
            products,
        }
    }

    #[test]
    fn title_uses_spanish_short_date() {
        assert_eq!(report(vec![]).title(), "Informe de precios – 17 dic 2026");
    }

    #[test]
    fn number_and_money_formatting() {
        assert_eq!(fmt_decimal(dec("45000")), "45.000");
        assert_eq!(fmt_decimal(dec("1234567.5")), "1.234.567,50");
        assert_eq!(fmt_decimal(dec("19.99")), "19,99");
        assert_eq!(fmt_decimal(dec("10.00")), "10");
        assert_eq!(fmt_decimal(dec("0.5")), "0,50");
        assert_eq!(money(dec("45000"), "CRC"), "₡45.000");
        assert_eq!(money(dec("19.99"), "USD"), "US$19,99");
        assert_eq!(money(dec("5"), "GBP"), "GBP 5");
    }

    #[test]
    fn summary_counts_checked_changed_and_errors() {
        let r = report(vec![
            product("a", vec![drop_event()]),
            product("b", vec![]),
            product("c", vec![Event::Error("HTTP 500".into())]),
        ]);
        assert_eq!(
            r.summary(),
            "3 productos revisados, 1 con cambios, 1 con errores"
        );
        assert_eq!(
            report(vec![product("a", vec![])]).summary(),
            "1 producto revisado, 0 con cambios, 0 con errores"
        );
    }

    #[test]
    fn sections_appear_in_order_and_empty_ones_are_omitted() {
        let r = report(vec![
            product("err", vec![Event::Error("boom".into())]),
            product("drop", vec![drop_event()]),
            product("same", vec![]),
        ]);
        let html = r.html();
        let drop = html.find("Bajaron de precio (1)").unwrap();
        let same = html.find("Sin cambios (1)").unwrap();
        let err = html.find("Errores (1)").unwrap();
        assert!(drop < same && same < err);
        assert!(!html.contains("Agotados"));
        assert!(!html.contains("Metas cumplidas"));
        assert!(html.contains("<details"));
    }

    #[test]
    fn product_with_several_events_appears_in_each_section() {
        let r = report(vec![product(
            "multi",
            vec![
                drop_event(),
                Event::TargetReached {
                    target: dec("45000"),
                    price: dec("45000"),
                },
            ],
        )]);
        let html = r.html();
        assert!(html.contains("Bajaron de precio (1)"));
        assert!(html.contains("Metas cumplidas (1)"));
        assert!(html.contains("Alcanzó tu meta de ₡45.000"));
    }

    #[test]
    fn product_row_shows_prices_link_and_method() {
        let r = report(vec![product("teclado", vec![drop_event()])]);
        let html = r.html();
        assert!(html.contains("href=\"https://example.com/teclado\""));
        assert!(html.contains("Bajó ₡5.000 (10 %)"));
        assert!(html.contains("Precio actual: ₡45.000"));
        assert!(html.contains("Anterior: ₡50.000"));
        assert!(html.contains("Mínimo histórico: ₡44.000"));
        assert!(html.contains("Método: JSON-LD"));
    }

    #[test]
    fn dynamic_text_is_escaped() {
        let mut p = product("x", vec![Event::Error("<b>\"bad\" & worse</b>".into())]);
        p.name = "<script>alert(1)</script>".into();
        p.url = "https://example.com/?a=1&b=\"2\"".into();
        let html = report(vec![p]).html();
        assert!(!html.contains("<script>"));
        assert!(!html.contains("<b>"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("&amp;b=&quot;2&quot;"));
    }

    #[test]
    fn plain_text_version_lists_sections_and_urls() {
        let r = report(vec![
            product("drop", vec![drop_event()]),
            product("err", vec![Event::Error("HTTP 500".into())]),
        ]);
        let text = r.text();
        assert!(text.starts_with("Informe de precios – 17 dic 2026\n"));
        assert!(text.contains("BAJARON DE PRECIO (1)"));
        assert!(text.contains("- drop: Bajó ₡5.000 (10 %)"));
        assert!(text.contains("ERRORES (1)"));
        assert!(text.contains("- err: Error: HTTP 500"));
        assert!(text.contains("https://example.com/drop"));
        assert!(!text.contains('<'));
    }

    #[test]
    fn has_events_tells_whether_anything_happened() {
        assert!(!report(vec![product("a", vec![])]).has_events());
        assert!(report(vec![product("a", vec![Event::BackInStock])]).has_events());
        assert!(report(vec![product("a", vec![Event::Error("x".into())])]).has_events());
        assert!(!report(vec![]).has_events());
    }

    #[test]
    fn subject_combines_title_and_summary() {
        let s = report(vec![product("a", vec![drop_event()])]).subject();
        assert_eq!(
            s,
            "Informe de precios – 17 dic 2026: 1 producto revisado, 1 con cambios, 0 con errores"
        );
    }
}
