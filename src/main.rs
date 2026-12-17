//! pricewatch: checks product prices once and emails a daily report.

#[allow(dead_code)]
mod config;
#[allow(dead_code)]
mod evaluate;
#[allow(dead_code)]
mod extract;
#[allow(dead_code)]
mod fetch;
#[allow(dead_code)]
mod mailer;
#[allow(dead_code)]
mod report;
#[allow(dead_code)]
mod state;

fn main() {
    println!("pricewatch {}", env!("CARGO_PKG_VERSION"));
}
