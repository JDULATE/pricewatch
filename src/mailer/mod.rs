//! Mail delivery: the `Mailer` trait and provider selection.

mod gmail;
mod resend;

use async_trait::async_trait;

#[async_trait]
#[allow(dead_code)]
pub trait Mailer {
    async fn send(&self, to: &str, subject: &str, html: &str, text: &str) -> anyhow::Result<()>;
}
