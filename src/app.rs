//! Pipeline pieces shared by the CLI commands: offline fixtures and report building.

use std::path::Path;

use chrono::NaiveDate;
use url::Url;

use crate::config::Config;
use crate::evaluate::{evaluate, Observation};
use crate::extract;
use crate::fetch::FetchOutcome;
use crate::report::{ProductReport, Report};
use crate::state::{product_id, HistoryEntry, State};

/// Reads pages from `dir` instead of the network. The file is named after the
/// last path segment of the URL: `https://x.com/p/teclado-x` reads `teclado-x.html`.
pub fn offline_fetch(urls: &[Url], dir: &Path) -> Vec<FetchOutcome> {
    urls.iter()
        .map(|url| {
            let name = url
                .path_segments()
                .and_then(|mut segments| segments.rfind(|s| !s.is_empty()))
                .unwrap_or("index");
            let safe = name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                && !name.contains("..");
            if !safe {
                return FetchOutcome::Failed(format!("nombre de fixture no válido: '{name}'"));
            }
            let path = dir.join(format!("{name}.html"));
            match std::fs::read_to_string(&path) {
                Ok(html) => FetchOutcome::Page(html),
                Err(_) => FetchOutcome::Failed(format!(
                    "no existe el fixture {} (modo offline)",
                    path.display()
                )),
            }
        })
        .collect()
}

/// Extracts, evaluates and records every product, returning the report.
///
/// `outcomes` must hold one entry per configured product, in order. The state
/// is updated in memory only; the caller decides whether to save it.
pub fn build_report(
    cfg: &Config,
    state: &mut State,
    outcomes: &[FetchOutcome],
    today: NaiveDate,
) -> Report {
    debug_assert_eq!(cfg.products.len(), outcomes.len());
    let mut products = Vec::with_capacity(cfg.products.len());

    for (product, outcome) in cfg.products.iter().zip(outcomes) {
        let url = product.url.to_string();
        let id = product_id(&url);

        // Compare against an earlier day, so re-running the same day is harmless.
        let (previous, last_known) = match state.products.get(&id) {
            Some(p) => (
                p.history.iter().rev().find(|e| e.date < today).cloned(),
                p.last().cloned(),
            ),
            None => (None, None),
        };

        let extraction: Result<extract::Extracted, String> = match outcome {
            FetchOutcome::Page(html) => extract::extract(
                html,
                product.price_selector.as_deref(),
                product.stock_selector.as_deref(),
            )
            .map_err(|e| e.to_string()),
            FetchOutcome::BlockedByRobots => Err("bloqueado por robots.txt".into()),
            FetchOutcome::Failed(why) | FetchOutcome::Skipped(why) => Err(why.clone()),
        };

        let observation = extraction
            .as_ref()
            .map_err(Clone::clone)
            .map(|e| Observation {
                price: e.price,
                currency: e
                    .currency
                    .clone()
                    .unwrap_or_else(|| cfg.settings.currency_default.clone()),
                // Unknown availability keeps the last known value (in stock at first).
                in_stock: e
                    .in_stock
                    .or(previous.as_ref().map(|p| p.in_stock))
                    .unwrap_or(true),
            });

        let events = evaluate(product, previous.as_ref(), &observation);

        if let Ok(obs) = &observation {
            state.record(
                &url,
                &product.name,
                HistoryEntry {
                    date: today,
                    price: obs.price,
                    currency: obs.currency.clone(),
                    in_stock: obs.in_stock,
                },
            );
        }

        let shown_previous = previous.as_ref().or(last_known.as_ref());
        products.push(ProductReport {
            name: product.name.clone(),
            url,
            currency: observation
                .as_ref()
                .map(|o| o.currency.clone())
                .ok()
                .or_else(|| shown_previous.map(|p| p.currency.clone()))
                .unwrap_or_else(|| cfg.settings.currency_default.clone()),
            price: observation.as_ref().ok().map(|o| o.price),
            previous: shown_previous.map(|p| p.price),
            min_price: state.products.get(&id).and_then(|p| p.min_price()),
            method: extraction.ok().map(|e| e.method.label().to_string()),
            events,
        });
    }

    Report {
        date: today,
        products,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evaluate::Event;
    use crate::state::product_id;

    const CONFIG: &str = r#"
[settings]
currency_default = "CRC"

[[product]]
name = "Teclado"
url = "https://ejemplo.com/producto/teclado-x"
target_price = 40000
alert_on_stock = true

[[product]]
name = "Selector"
url = "https://ejemplo.com/producto/otro"
price_selector = ".precio"
stock_selector = ".stock"
"#;

    fn cfg() -> Config {
        crate::config::parse(CONFIG).unwrap()
    }

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    fn jsonld(price: &str, availability: &str) -> FetchOutcome {
        FetchOutcome::Page(format!(
            r#"<script type="application/ld+json">{{"@type":"Product","offers":
            {{"price":"{price}","priceCurrency":"CRC","availability":"{availability}"}}}}</script>"#
        ))
    }

    fn selector_page(price: &str, stock: &str) -> FetchOutcome {
        FetchOutcome::Page(format!(
            r#"<span class="precio">{price}</span><p class="stock">{stock}</p>"#
        ))
    }

    fn events_of<'a>(r: &'a Report, name: &str) -> &'a [Event] {
        &r.products.iter().find(|p| p.name == name).unwrap().events
    }

    #[test]
    fn first_run_records_history_and_reports_target_only() {
        let mut state = State::default();
        let outcomes = [
            jsonld("39000", "InStock"),
            selector_page("₡ 20.000", "Disponible"),
        ];
        let r = build_report(&cfg(), &mut state, &outcomes, day(16));

        assert!(matches!(
            events_of(&r, "Teclado"),
            [Event::TargetReached { .. }]
        ));
        assert!(events_of(&r, "Selector").is_empty());
        assert_eq!(state.products.len(), 2);
        assert_eq!(r.products[0].method.as_deref(), Some("JSON-LD"));
        assert_eq!(r.products[1].method.as_deref(), Some("selectores CSS"));
    }

    #[test]
    fn next_day_detects_drop_and_keeps_min_price() {
        let mut state = State::default();
        let c = cfg();
        build_report(
            &c,
            &mut state,
            &[jsonld("50000", "InStock"), selector_page("20.000", "ok")],
            day(16),
        );
        let r = build_report(
            &c,
            &mut state,
            &[jsonld("45000", "InStock"), selector_page("20.000", "ok")],
            day(17),
        );
        assert!(matches!(
            events_of(&r, "Teclado"),
            [Event::PriceDropped { .. }]
        ));
        let p = &r.products[0];
        assert_eq!(p.price, Some("45000".parse().unwrap()));
        assert_eq!(p.previous, Some("50000".parse().unwrap()));
        assert_eq!(p.min_price, Some("45000".parse().unwrap()));
    }

    #[test]
    fn rerunning_the_same_day_does_not_compare_against_itself() {
        let mut state = State::default();
        let c = cfg();
        let outcomes = [jsonld("50000", "InStock"), selector_page("20.000", "ok")];
        build_report(&c, &mut state, &outcomes, day(16));
        let again = build_report(&c, &mut state, &outcomes, day(17));
        let same_day = build_report(&c, &mut state, &outcomes, day(17));
        assert_eq!(again.products[0].events, same_day.products[0].events);
        let id = product_id(c.products[0].url.as_str());
        assert_eq!(state.products[&id].history.len(), 2);
    }

    #[test]
    fn failures_become_errors_and_do_not_touch_history() {
        let mut state = State::default();
        let c = cfg();
        build_report(
            &c,
            &mut state,
            &[jsonld("50000", "InStock"), selector_page("20.000", "ok")],
            day(16),
        );
        let outcomes = [
            FetchOutcome::BlockedByRobots,
            FetchOutcome::Failed("HTTP 500".into()),
        ];
        let r = build_report(&c, &mut state, &outcomes, day(17));
        assert_eq!(
            events_of(&r, "Teclado"),
            &[Event::Error("bloqueado por robots.txt".into())]
        );
        assert_eq!(
            events_of(&r, "Selector"),
            &[Event::Error("HTTP 500".into())]
        );
        assert_eq!(r.products[0].price, None);
        assert_eq!(r.products[0].previous, Some("50000".parse().unwrap()));
        let id = product_id(c.products[0].url.as_str());
        assert_eq!(state.products[&id].history.len(), 1);
    }

    #[test]
    fn extraction_failure_is_reported_with_its_reason() {
        let mut state = State::default();
        let outcomes = [
            FetchOutcome::Page("<html></html>".into()),
            FetchOutcome::Skipped("límite de 5 peticiones por dominio alcanzado".into()),
        ];
        let r = build_report(&cfg(), &mut state, &outcomes, day(16));
        assert!(
            matches!(&events_of(&r, "Teclado")[0], Event::Error(m) if m.contains("price_selector"))
        );
        assert!(matches!(&events_of(&r, "Selector")[0], Event::Error(m) if m.contains("límite")));
        assert!(state.products.is_empty());
    }

    #[test]
    fn stock_change_events_use_last_known_availability() {
        let mut state = State::default();
        let c = cfg();
        build_report(
            &c,
            &mut state,
            &[jsonld("50000", "OutOfStock"), selector_page("20.000", "ok")],
            day(16),
        );
        let r = build_report(
            &c,
            &mut state,
            &[jsonld("50000", "InStock"), selector_page("20.000", "ok")],
            day(17),
        );
        assert!(events_of(&r, "Teclado").contains(&Event::BackInStock));
    }

    #[test]
    fn offline_fetch_reads_fixture_by_last_path_segment() {
        let urls = [
            Url::parse("https://ejemplo.com/producto/teclado-x").unwrap(),
            Url::parse("https://ejemplo.com/producto/no-existe").unwrap(),
            Url::parse("https://ejemplo.com/a/%2e%2e").unwrap(),
        ];
        let out = offline_fetch(&urls, Path::new("tests/fixtures"));
        assert!(matches!(&out[0], FetchOutcome::Page(h) if h.contains("Teclado mecánico X")));
        assert!(matches!(&out[1], FetchOutcome::Failed(m) if m.contains("no-existe.html")));
        assert!(matches!(&out[2], FetchOutcome::Failed(_)));
    }
}
