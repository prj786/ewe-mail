//! Sending over SMTP with lettre (docs/PLAN.md §4.3): 465 with TLS from the
//! first byte, or 587 with STARTTLS; plain only to loopback with
//! `EWE_MAIL_INSECURE=1` (the tests' stand-in). The password is used for
//! AUTH and nowhere else.

use std::time::Duration;

use lettre::address::Envelope;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};

use crate::accounts::ImapRecord;

pub const SEND_LIMIT: Duration = Duration::from_secs(120);

/// Loopback without TLS is for the tests only (the CLI's rule).
pub fn insecure_ok(host: &str) -> bool {
    std::env::var("EWE_MAIL_INSECURE").is_ok_and(|v| v == "1")
        && ["127.0.0.1", "localhost", "::1"].contains(&host)
}

/// Hosts that file sent mail themselves: no APPEND to Sent after sending.
pub fn files_sent_itself(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    [
        "gmail.com",
        "googlemail.com",
        "google.com",
        "outlook.com",
        "hotmail.com",
        "live.com",
        "office365.com",
    ]
    .iter()
    .any(|d| h == *d || h.ends_with(&format!(".{d}")))
}

/// Send `raw` as `from` to `rcpts` (the envelope: To, Cc and Bcc).
pub async fn send(
    rec: &ImapRecord,
    password: &str,
    from: &str,
    rcpts: &[String],
    raw: &[u8],
) -> Result<(), String> {
    let host = rec.smtp_host.as_str();
    if host.is_empty() {
        return Err("This account has no outgoing server — add it in ewe Sync.".into());
    }
    let tls_params = || {
        TlsParameters::new(host.to_string())
            .map_err(|e| format!("The outgoing server's TLS could not be set up: {e}"))
    };
    let tls = if insecure_ok(host) && rec.smtp_security != "starttls" {
        Tls::None
    } else if rec.smtp_security == "starttls" {
        if insecure_ok(host) {
            Tls::None
        } else {
            Tls::Required(tls_params()?)
        }
    } else {
        Tls::Wrapper(tls_params()?)
    };
    let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
        .port(rec.smtp_port)
        .tls(tls)
        .credentials(Credentials::new(
            rec.smtp_user.clone(),
            password.to_string(),
        ))
        .authentication(vec![Mechanism::Plain, Mechanism::Login])
        .timeout(Some(SEND_LIMIT))
        .build();
    let sender: lettre::Address = from
        .parse()
        .map_err(|_| format!("\"{from}\" is not a valid email address."))?;
    let mut to: Vec<lettre::Address> = Vec::new();
    for r in rcpts {
        to.push(
            r.parse()
                .map_err(|_| format!("\"{r}\" is not a valid email address."))?,
        );
    }
    let envelope = Envelope::new(Some(sender), to)
        .map_err(|e| format!("The message has nobody to go to: {e}"))?;
    let email = rec.from_email();
    match tokio::time::timeout(SEND_LIMIT, transport.send_raw(&envelope, raw)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) => Err(sentence(&e, &email, host)),
        Err(_) => Err(format!(
            "The outgoing server {host} did not answer in time."
        )),
    }
}

fn sentence(e: &lettre::transport::smtp::Error, email: &str, host: &str) -> String {
    let text = e.to_string();
    let code = e.status().map(|c| format!("{c}")).unwrap_or_default();
    if code.starts_with("535") || code.starts_with("534") || text.contains("535") {
        return format!("The outgoing server rejected the password for {email}.");
    }
    if e.is_permanent() {
        return format!("The outgoing server {host} refused the message ({code}).")
            .replace(" ()", "");
    }
    if e.is_transient() {
        return format!("The outgoing server {host} is busy — try again in a moment.");
    }
    if e.is_tls() {
        return format!("The connection to {host} could not be secured.");
    }
    format!("Could not reach the outgoing server {host}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_that_file_their_own_sent_mail() {
        assert!(files_sent_itself("smtp.gmail.com"));
        assert!(files_sent_itself("smtp-mail.outlook.com"));
        assert!(files_sent_itself("smtp.office365.com"));
        assert!(!files_sent_itself("smtp.example.org"));
        assert!(!files_sent_itself("gmail.com.example.org"));
    }
}
