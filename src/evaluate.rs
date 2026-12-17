//! Compares today's observation with the last recorded one and emits events.

use rust_decimal::Decimal;

use crate::config::Product;
use crate::state::HistoryEntry;

/// Today's successful result for a product.
#[derive(Debug, Clone, PartialEq)]
pub struct Observation {
    pub price: Decimal,
    pub currency: String,
    pub in_stock: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    PriceDropped {
        old: Decimal,
        new: Decimal,
        amount: Decimal,
        percent: Decimal,
    },
    PriceRaised {
        old: Decimal,
        new: Decimal,
        amount: Decimal,
        percent: Decimal,
    },
    TargetReached {
        target: Decimal,
        price: Decimal,
    },
    BackInStock,
    WentOutOfStock,
    Error(String),
}

/// Events for one product.
///
/// - `previous` is the last history entry, if any (first run: `None`).
/// - `today` is the observation, or the reason why it failed.
///
/// Decisions: a configured `alert_on_drop_percent` is a minimum threshold for
/// `PriceDropped`; `TargetReached` fires only when the price crosses to or
/// below the target; a currency change disables price comparison that day.
pub fn evaluate(
    product: &Product,
    previous: Option<&HistoryEntry>,
    today: &Result<Observation, String>,
) -> Vec<Event> {
    let obs = match today {
        Ok(o) => o,
        Err(reason) => return vec![Event::Error(reason.clone())],
    };

    let mut events = Vec::new();
    let comparable = previous.filter(|p| p.currency == obs.currency);

    if let Some(prev) = comparable {
        if obs.price < prev.price {
            let (amount, percent) = change(prev.price, obs.price);
            let meets_threshold = product
                .alert_on_drop_percent
                .is_none_or(|threshold| percent >= threshold);
            if meets_threshold {
                events.push(Event::PriceDropped {
                    old: prev.price,
                    new: obs.price,
                    amount,
                    percent,
                });
            }
        } else if obs.price > prev.price {
            let (amount, percent) = change(prev.price, obs.price);
            events.push(Event::PriceRaised {
                old: prev.price,
                new: obs.price,
                amount,
                percent,
            });
        }
    }

    if let Some(target) = product.target_price {
        let was_above = comparable.is_none_or(|p| p.price > target);
        if obs.price <= target && was_above {
            events.push(Event::TargetReached {
                target,
                price: obs.price,
            });
        }
    }

    if let Some(prev) = previous {
        if !prev.in_stock && obs.in_stock && product.alert_on_stock {
            events.push(Event::BackInStock);
        } else if prev.in_stock && !obs.in_stock {
            events.push(Event::WentOutOfStock);
        }
    }

    events
}

/// Absolute amount and percentage (2 decimals) between two prices.
fn change(old: Decimal, new: Decimal) -> (Decimal, Decimal) {
    let amount = (new - old).abs();
    let percent = if old.is_zero() {
        Decimal::ZERO
    } else {
        (amount / old * Decimal::ONE_HUNDRED).round_dp(2)
    };
    (amount, percent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn dec(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    fn product(target: Option<&str>, drop: Option<&str>, alert_stock: bool) -> Product {
        Product {
            name: "P".into(),
            url: url::Url::parse("https://example.com/p").unwrap(),
            target_price: target.map(dec),
            alert_on_drop_percent: drop.map(dec),
            alert_on_stock: alert_stock,
            price_selector: None,
            stock_selector: None,
        }
    }

    fn prev(price: &str, in_stock: bool) -> HistoryEntry {
        HistoryEntry {
            date: NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
            price: dec(price),
            currency: "CRC".into(),
            in_stock,
        }
    }

    fn today(price: &str, in_stock: bool) -> Result<Observation, String> {
        Ok(Observation {
            price: dec(price),
            currency: "CRC".into(),
            in_stock,
        })
    }

    #[test]
    fn price_drop_reports_amount_and_percent() {
        let ev = evaluate(
            &product(None, None, false),
            Some(&prev("50000", true)),
            &today("45000", true),
        );
        assert_eq!(
            ev,
            vec![Event::PriceDropped {
                old: dec("50000"),
                new: dec("45000"),
                amount: dec("5000"),
                percent: dec("10.00"),
            }]
        );
    }

    #[test]
    fn percent_is_rounded_to_two_decimals() {
        let ev = evaluate(
            &product(None, None, false),
            Some(&prev("30000", true)),
            &today("20000", true),
        );
        assert!(matches!(&ev[0], Event::PriceDropped { percent, .. } if *percent == dec("33.33")));
    }

    #[test]
    fn drop_below_threshold_is_not_reported() {
        let p = product(None, Some("10"), false);
        let small = evaluate(&p, Some(&prev("50000", true)), &today("48000", true));
        assert!(small.is_empty());
        let exact = evaluate(&p, Some(&prev("50000", true)), &today("45000", true));
        assert!(matches!(exact[0], Event::PriceDropped { .. }));
    }

    #[test]
    fn price_raise_is_reported() {
        let ev = evaluate(
            &product(None, Some("10"), false),
            Some(&prev("40000", true)),
            &today("42000", true),
        );
        assert_eq!(
            ev,
            vec![Event::PriceRaised {
                old: dec("40000"),
                new: dec("42000"),
                amount: dec("2000"),
                percent: dec("5.00"),
            }]
        );
    }

    #[test]
    fn same_price_gives_no_events() {
        let ev = evaluate(
            &product(None, None, true),
            Some(&prev("40000", true)),
            &today("40000", true),
        );
        assert!(ev.is_empty());
    }

    #[test]
    fn target_fires_on_crossing_only() {
        let p = product(Some("45000"), None, false);
        let crossing = evaluate(&p, Some(&prev("50000", true)), &today("44000", true));
        assert!(crossing.contains(&Event::TargetReached {
            target: dec("45000"),
            price: dec("44000")
        }));
        let already_below = evaluate(&p, Some(&prev("44000", true)), &today("43000", true));
        assert!(!already_below
            .iter()
            .any(|e| matches!(e, Event::TargetReached { .. })));
        let above = evaluate(&p, Some(&prev("50000", true)), &today("46000", true));
        assert!(!above
            .iter()
            .any(|e| matches!(e, Event::TargetReached { .. })));
    }

    #[test]
    fn target_fires_on_first_observation_at_or_below() {
        let ev = evaluate(
            &product(Some("45000"), None, false),
            None,
            &today("45000", true),
        );
        assert_eq!(
            ev,
            vec![Event::TargetReached {
                target: dec("45000"),
                price: dec("45000")
            }]
        );
    }

    #[test]
    fn first_observation_has_no_change_events() {
        let ev = evaluate(&product(None, None, true), None, &today("40000", false));
        assert!(ev.is_empty());
    }

    #[test]
    fn back_in_stock_requires_the_alert_flag() {
        let on = evaluate(
            &product(None, None, true),
            Some(&prev("40000", false)),
            &today("40000", true),
        );
        assert_eq!(on, vec![Event::BackInStock]);
        let off = evaluate(
            &product(None, None, false),
            Some(&prev("40000", false)),
            &today("40000", true),
        );
        assert!(off.is_empty());
    }

    #[test]
    fn went_out_of_stock_is_always_reported() {
        let ev = evaluate(
            &product(None, None, false),
            Some(&prev("40000", true)),
            &today("40000", false),
        );
        assert_eq!(ev, vec![Event::WentOutOfStock]);
    }

    #[test]
    fn currency_change_skips_price_comparison() {
        let mut old = prev("50000", true);
        old.currency = "USD".into();
        let ev = evaluate(&product(None, None, false), Some(&old), &today("100", true));
        assert!(ev.is_empty());
    }

    #[test]
    fn failures_become_error_events() {
        let ev = evaluate(
            &product(Some("1"), None, true),
            Some(&prev("40000", true)),
            &Err("HTTP 500".into()),
        );
        assert_eq!(ev, vec![Event::Error("HTTP 500".into())]);
    }
}
