//! Persistent state: price history per product and the daily-report guard.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, Context, Result};
use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_HISTORY: usize = 365;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub schema_version: u32,
    pub last_report_date: Option<NaiveDate>,
    pub products: BTreeMap<String, ProductState>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            last_report_date: None,
            products: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProductState {
    pub url: String,
    pub name: String,
    pub history: Vec<HistoryEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub date: NaiveDate,
    #[serde(with = "rust_decimal::serde::str")]
    pub price: Decimal,
    pub currency: String,
    pub in_stock: bool,
}

/// Stable product id derived from the URL (FNV-1a 64 over the normalized URL).
///
/// A hand-rolled hash is used on purpose: `DefaultHasher` is not guaranteed to
/// stay stable across Rust versions, and ids are persisted.
pub fn product_id(url: &str) -> String {
    let normalized = match url::Url::parse(url) {
        Ok(mut u) => {
            u.set_fragment(None);
            u.to_string()
        }
        Err(_) => url.trim().to_string(),
    };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in normalized.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

impl State {
    /// Loads the state, returning an empty one if the file does not exist.
    pub fn load(path: &Path) -> Result<Self> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => {
                return Err(e).with_context(|| format!("cannot read state {}", path.display()))
            }
        };
        let state: State = serde_json::from_str(&text)
            .with_context(|| format!("invalid state file {}", path.display()))?;
        if state.schema_version != SCHEMA_VERSION {
            bail!(
                "unsupported state schema_version {} (expected {SCHEMA_VERSION})",
                state.schema_version
            );
        }
        Ok(state)
    }

    /// Writes the state atomically: temp file in the same directory, then rename.
    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self).context("cannot serialize state")?;
        let mut tmp_name = path
            .file_name()
            .context("state path has no file name")?
            .to_os_string();
        tmp_name.push(".tmp");
        let tmp = path.with_file_name(tmp_name);
        std::fs::write(&tmp, json).with_context(|| format!("cannot write {}", tmp.display()))?;
        std::fs::rename(&tmp, path)
            .with_context(|| format!("cannot replace {}", path.display()))?;
        Ok(())
    }

    /// Adds an entry to a product's history, creating the product if needed.
    /// An entry on the same date replaces the previous one; history is capped.
    pub fn record(&mut self, url: &str, name: &str, entry: HistoryEntry) {
        let p = self
            .products
            .entry(product_id(url))
            .or_insert_with(|| ProductState {
                url: url.to_string(),
                name: name.to_string(),
                history: Vec::new(),
            });
        p.url = url.to_string();
        p.name = name.to_string();
        p.history.retain(|e| e.date != entry.date);
        p.history.push(entry);
        p.history.sort_by_key(|e| e.date);
        if p.history.len() > MAX_HISTORY {
            let excess = p.history.len() - MAX_HISTORY;
            p.history.drain(..excess);
        }
    }

    /// True if no report has been sent on `today` yet.
    pub fn can_report(&self, today: NaiveDate) -> bool {
        self.last_report_date != Some(today)
    }

    pub fn mark_reported(&mut self, today: NaiveDate) {
        self.last_report_date = Some(today);
    }
}

impl ProductState {
    pub fn last(&self) -> Option<&HistoryEntry> {
        self.history.last()
    }

    /// Lowest price in the retained history.
    pub fn min_price(&self) -> Option<Decimal> {
        self.history.iter().map(|e| e.price).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://example.com/p/1";

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 1, 1).unwrap() + chrono::Days::new(u64::from(d))
    }

    fn entry(d: u32, price: &str) -> HistoryEntry {
        HistoryEntry {
            date: day(d),
            price: price.parse().unwrap(),
            currency: "CRC".into(),
            in_stock: true,
        }
    }

    fn tmp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pricewatch-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn product_id_is_stable_and_ignores_fragment() {
        assert_eq!(product_id(URL), product_id(URL));
        assert_eq!(
            product_id(URL),
            product_id("https://example.com/p/1#reviews")
        );
        assert_ne!(product_id(URL), product_id("https://example.com/p/2"));
        assert_eq!(product_id(URL).len(), 16);
        // Pinned value: ids are persisted, so the algorithm must never change.
        assert_eq!(product_id("https://example.com/p/1"), "a28fed3316ae75b8");
    }

    #[test]
    fn json_matches_documented_schema() {
        let mut s = State::default();
        s.record(URL, "Thing", entry(0, "42000.00"));
        let v: serde_json::Value = serde_json::to_value(&s).unwrap();
        assert_eq!(v["schema_version"], 1);
        let p = &v["products"][product_id(URL)];
        assert_eq!(p["history"][0]["price"], "42000.00");
        assert_eq!(p["history"][0]["date"], "2026-01-01");
        assert_eq!(p["history"][0]["currency"], "CRC");
    }

    #[test]
    fn missing_file_gives_empty_state() {
        let dir = tmp_dir("missing");
        let s = State::load(&dir.join("nope.json")).unwrap();
        assert_eq!(s, State::default());
    }

    #[test]
    fn save_then_load_roundtrips_and_leaves_no_temp_file() {
        let dir = tmp_dir("roundtrip");
        let path = dir.join("state.json");
        let mut s = State::default();
        s.record(URL, "Thing", entry(0, "19.99"));
        s.mark_reported(day(0));
        s.save(&path).unwrap();
        s.save(&path).unwrap(); // overwrite must work too
        assert_eq!(State::load(&path).unwrap(), s);
        assert!(!dir.join("state.json.tmp").exists());
    }

    #[test]
    fn unknown_schema_version_is_rejected() {
        let dir = tmp_dir("schema");
        let path = dir.join("state.json");
        std::fs::write(
            &path,
            r#"{"schema_version":99,"last_report_date":null,"products":{}}"#,
        )
        .unwrap();
        let e = State::load(&path).unwrap_err().to_string();
        assert!(e.contains("schema_version"), "{e}");
    }

    #[test]
    fn corrupt_file_is_an_error() {
        let dir = tmp_dir("corrupt");
        let path = dir.join("state.json");
        std::fs::write(&path, "{not json").unwrap();
        assert!(State::load(&path).is_err());
    }

    #[test]
    fn history_is_pruned_to_365_keeping_newest() {
        let mut s = State::default();
        for d in 0..400 {
            s.record(URL, "Thing", entry(d, "10"));
        }
        let p = &s.products[&product_id(URL)];
        assert_eq!(p.history.len(), MAX_HISTORY);
        assert_eq!(p.history.first().unwrap().date, day(35));
        assert_eq!(p.history.last().unwrap().date, day(399));
    }

    #[test]
    fn same_date_replaces_entry() {
        let mut s = State::default();
        s.record(URL, "Thing", entry(0, "10"));
        s.record(URL, "Thing", entry(0, "12"));
        let p = &s.products[&product_id(URL)];
        assert_eq!(p.history.len(), 1);
        assert_eq!(p.last().unwrap().price, "12".parse().unwrap());
    }

    #[test]
    fn daily_report_guard() {
        let mut s = State::default();
        assert!(s.can_report(day(0)));
        s.mark_reported(day(0));
        assert!(!s.can_report(day(0)));
        assert!(s.can_report(day(1)));
    }

    #[test]
    fn min_price_and_last() {
        let mut s = State::default();
        s.record(URL, "Thing", entry(0, "30"));
        s.record(URL, "Thing", entry(1, "20"));
        s.record(URL, "Thing", entry(2, "25"));
        let p = &s.products[&product_id(URL)];
        assert_eq!(p.min_price(), Some("20".parse().unwrap()));
        assert_eq!(p.last().unwrap().date, day(2));
    }
}
