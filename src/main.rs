//! pricewatch: checks product prices once and emails a daily report.

#[allow(dead_code)]
mod config;
mod evaluate;
mod extract;
mod fetch;
mod mailer;
mod report;
#[allow(dead_code)]
mod state;

fn main() {
    println!("pricewatch {}", env!("CARGO_PKG_VERSION"));
}
