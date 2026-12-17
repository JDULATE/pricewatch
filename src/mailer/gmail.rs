//! Gmail over SMTP (implicit TLS, port 465) with an app password.

use anyhow::{Context, Result};
use async_trait::async_trait;
use lettre::message::{Mailbox, MultiPart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use super::Mailer;

pub struct GmailMailer {
    from: Mailbox,
    transport: AsyncSmtpTransport<Tokio1Executor>,
}

impl std::fmt::Debug for GmailMailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GmailMailer")
            .field("password", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl GmailMailer {
    pub fn new(user: String, app_password: String) -> Result<Self> {
        let from: Mailbox = user
            .parse()
            .context("GMAIL_USER no es una dirección de correo válida")?;
        let transport = AsyncSmtpTransport::<Tokio1Executor>::relay("smtp.gmail.com")
            .context("no se pudo configurar el transporte SMTP de Gmail")?
            .credentials(Credentials::new(user, app_password))
            .build();
        Ok(Self { from, transport })
    }
}

/// Builds the multipart (plain text + HTML) message.
fn build_message(
    from: &Mailbox,
    to: &str,
    subject: &str,
    html: &str,
    text: &str,
) -> Result<Message> {
    let to: Mailbox = to
        .parse()
        .context("MAIL_TO no es una dirección de correo válida")?;
    Message::builder()
        .from(from.clone())
        .to(to)
        .subject(subject)
        .multipart(MultiPart::alternative_plain_html(
            text.to_string(),
            html.to_string(),
        ))
        .context("no se pudo construir el mensaje")
}

#[async_trait]
impl Mailer for GmailMailer {
    async fn send(&self, to: &str, subject: &str, html: &str, text: &str) -> Result<()> {
        let message = build_message(&self.from, to, subject, html, text)?;
        self.transport
            .send(message)
            .await
            .context("Gmail rechazó el envío (revisa GMAIL_USER y GMAIL_APP_PASSWORD)")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from() -> Mailbox {
        "Pricewatch <sender@example.com>".parse().unwrap()
    }

    #[test]
    fn message_has_both_parts_and_headers() {
        let msg =
            build_message(&from(), "to@example.com", "Asunto", "<b>hola</b>", "hola").unwrap();
        let raw = String::from_utf8(msg.formatted()).unwrap();
        assert!(raw.contains("Subject: Asunto"));
        assert!(raw.contains("To: to@example.com"));
        assert!(raw.contains("multipart/alternative"));
        assert!(raw.contains("text/plain"));
        assert!(raw.contains("text/html"));
    }

    #[test]
    fn non_ascii_subject_is_encoded() {
        let msg = build_message(
            &from(),
            "to@example.com",
            "Informe de precios – 17 dic",
            "h",
            "t",
        )
        .unwrap();
        let raw = String::from_utf8(msg.formatted()).unwrap();
        let headers = raw.split("\r\n\r\n").next().unwrap();
        assert!(headers.is_ascii(), "{headers}");
        assert!(headers.contains("=?utf-8?"), "{headers}");
    }

    #[test]
    fn invalid_recipient_is_an_error() {
        assert!(build_message(&from(), "not an address", "s", "h", "t").is_err());
    }

    #[tokio::test]
    async fn invalid_sender_is_rejected_without_leaking_the_password() {
        let e =
            GmailMailer::new("nope".into(), "top-secret".into()).expect_err("expected an error");
        assert!(!format!("{e:#}").contains("top-secret"));
    }

    #[tokio::test]
    async fn debug_output_redacts_the_password() {
        let m = GmailMailer::new("sender@example.com".into(), "top-secret".into()).unwrap();
        let dbg = format!("{m:?}");
        assert!(!dbg.contains("top-secret"));
        assert!(dbg.contains("redacted"));
    }
}
