//! Mail delivery: the `Mailer` trait and provider selection from the environment.

mod gmail;
mod resend;

use anyhow::{bail, Result};
use async_trait::async_trait;

pub use gmail::GmailMailer;
pub use resend::ResendMailer;

#[async_trait]
pub trait Mailer: Send + Sync {
    async fn send(&self, to: &str, subject: &str, html: &str, text: &str) -> Result<()>;
}

/// A ready-to-use mailer and the recipient address.
pub struct MailSetup {
    pub provider: &'static str,
    pub mailer: Box<dyn Mailer>,
    pub to: String,
}

/// Builds the mailer from the process environment.
pub fn from_env() -> Result<MailSetup> {
    from_vars(|key| std::env::var(key).ok())
}

/// Same as [`from_env`] with an injectable variable source (used by tests).
pub fn from_vars(get: impl Fn(&str) -> Option<String>) -> Result<MailSetup> {
    let need = |key: &str| -> Result<String> {
        match get(key).map(|v| v.trim().to_string()) {
            Some(v) if !v.is_empty() => Ok(v),
            _ => bail!("falta la variable de entorno {key}"),
        }
    };

    let to = need("MAIL_TO")?;
    let provider = get("MAIL_PROVIDER")
        .map(|v| v.trim().to_lowercase())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "gmail".into());

    match provider.as_str() {
        "gmail" => Ok(MailSetup {
            provider: "gmail",
            mailer: Box::new(GmailMailer::new(
                need("GMAIL_USER")?,
                need("GMAIL_APP_PASSWORD")?,
            )?),
            to,
        }),
        "resend" => Ok(MailSetup {
            provider: "resend",
            mailer: Box::new(ResendMailer::new(
                need("RESEND_API_KEY")?,
                need("MAIL_FROM")?,
            )),
            to,
        }),
        other => bail!("MAIL_PROVIDER '{other}' no es válido (usa 'gmail' o 'resend')"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |k| map.get(k).cloned()
    }

    fn err(pairs: &[(&str, &str)]) -> String {
        from_vars(vars(pairs))
            .err()
            .expect("expected an error")
            .to_string()
    }

    #[test]
    fn gmail_is_the_default_provider() {
        let s = from_vars(vars(&[
            ("MAIL_TO", "to@example.com"),
            ("GMAIL_USER", "me@example.com"),
            ("GMAIL_APP_PASSWORD", "pw"),
        ]))
        .unwrap();
        assert_eq!(s.provider, "gmail");
        assert_eq!(s.to, "to@example.com");
    }

    #[test]
    fn resend_is_selected_by_provider() {
        let s = from_vars(vars(&[
            ("MAIL_PROVIDER", " Resend "),
            ("MAIL_TO", "to@example.com"),
            ("RESEND_API_KEY", "re_key"),
            ("MAIL_FROM", "from@example.com"),
        ]))
        .unwrap();
        assert_eq!(s.provider, "resend");
    }

    #[test]
    fn missing_variables_are_named() {
        assert!(err(&[]).contains("MAIL_TO"));
        assert!(err(&[("MAIL_TO", "a@example.com")]).contains("GMAIL_USER"));
        assert!(err(&[
            ("MAIL_TO", "a@example.com"),
            ("GMAIL_USER", "u@example.com")
        ])
        .contains("GMAIL_APP_PASSWORD"));
        assert!(
            err(&[("MAIL_TO", "a@example.com"), ("MAIL_PROVIDER", "resend")])
                .contains("RESEND_API_KEY")
        );
        assert!(err(&[
            ("MAIL_TO", "a@example.com"),
            ("MAIL_PROVIDER", "resend"),
            ("RESEND_API_KEY", "k")
        ])
        .contains("MAIL_FROM"));
    }

    #[test]
    fn blank_values_count_as_missing() {
        assert!(err(&[("MAIL_TO", "  ")]).contains("MAIL_TO"));
    }

    #[test]
    fn unknown_provider_is_rejected() {
        let e = err(&[("MAIL_TO", "a@example.com"), ("MAIL_PROVIDER", "smtp2go")]);
        assert!(e.contains("smtp2go") && e.contains("gmail"));
    }

    #[test]
    fn errors_never_contain_secret_values() {
        let e = err(&[
            ("MAIL_TO", "a@example.com"),
            ("GMAIL_USER", "not an address"),
            ("GMAIL_APP_PASSWORD", "super-secret-pw"),
        ]);
        assert!(!e.contains("super-secret-pw"), "{e}");
    }
}
