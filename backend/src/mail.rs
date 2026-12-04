// SPDX-License-Identifier: Apache-2.0
//! Outgoing mail for account verification.
//!
//! The Node backends send the verification link by SMTP
//! (`mailerProvider` and friends in `configs.js`). Two
//! implementations sit behind the mailer trait: the log mailer,
//! which records messages in memory (what the contract tests
//! read the verification link from, and the fallback when no
//! SMTP provider is configured), and the SMTP mailer (lettre),
//! which delivers through the server named by the fork's
//! `mailerHost` / `mailerPort` / `mailerUser` / `mailerPassword`
//! / `mailerFromAddress` / `mailerEnvelopeFromAddress` /
//! `mailerBypassCert` settings. The register flow treats a
//! mailer error as non-fatal, matching how the development
//! environments (mailpit / log) are used.

use crate::config::Config;
use lettre::address::Envelope;
use lettre::message::{Mailbox, Message};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{SmtpTransport, Transport};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A mail message.
#[derive(Debug, Clone)]
pub struct Mail {
    /// Recipient address.
    pub to: String,
    /// Subject line.
    pub subject: String,
    /// Plain-text body.
    pub body: String,
}

/// Mail delivery used by the auth flows.
pub trait Mailer: Send + Sync {
    /// Sends (or records) one message.
    fn send(&self, mail: Mail) -> Result<(), String>;
}

/// Mailer that records every message in memory and logs it. Used
/// when no SMTP provider is configured.
#[derive(Debug, Default)]
pub struct LogMailer {
    outbox: Arc<Mutex<Vec<Mail>>>,
}

impl LogMailer {
    /// The recorded messages, oldest first.
    pub fn outbox(&self) -> Vec<Mail> {
        self.outbox
            .lock()
            .map(|box_| box_.clone())
            .unwrap_or_default()
    }
}

impl Mailer for LogMailer {
    fn send(&self, mail: Mail) -> Result<(), String> {
        eprintln!("[mail] to={} subject={}", mail.to, mail.subject);
        self.outbox
            .lock()
            .map_err(|_| "mail outbox poisoned".to_string())?
            .push(mail);
        Ok(())
    }
}

/// SMTP delivery through the configured server (lettre's
/// blocking transport). Mirrors the fork's nodemailer setup:
/// implicit TLS on port 465, opportunistic STARTTLS on other
/// ports, AUTH only when a user is configured, and separate
/// header From (`mailerFromAddress`) and envelope From
/// (`mailerEnvelopeFromAddress`) addresses. The fork's
/// `mailerService` well-known-provider shorthand is not
/// reproduced; name the host and port instead.
pub struct SmtpMailer {
    transport: SmtpTransport,
    from: Mailbox,
    envelope_from: Mailbox,
}

impl SmtpMailer {
    /// Builds the transport from the merged configuration.
    pub fn from_config(config: &Config) -> Result<SmtpMailer, String> {
        let host = config
            .get_string("mailerHost")
            .unwrap_or_else(|| "127.0.0.1".to_string());
        let port = config
            .get("mailerPort")
            .and_then(|value| {
                value
                    .as_u64()
                    .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
            })
            .unwrap_or(25) as u16;
        let from: Mailbox = config
            .get_string("mailerFromAddress")
            .unwrap_or_else(|| "noreply@example.com".to_string())
            .parse()
            .map_err(|err| format!("invalid mailerFromAddress: {err}"))?;
        let envelope_from: Mailbox = config
            .get_string("mailerEnvelopeFromAddress")
            .and_then(|text| text.parse().ok())
            .unwrap_or_else(|| from.clone());
        let tls_parameters = TlsParameters::builder(host.clone())
            .dangerous_accept_invalid_certs(config.get_bool("mailerBypassCert").unwrap_or(false))
            .build()
            .map_err(|err| format!("invalid TLS parameters: {err}"))?;
        let mut builder = SmtpTransport::builder_dangerous(&host)
            .port(port)
            .tls(if port == 465 {
                Tls::Wrapper(tls_parameters)
            } else {
                Tls::Opportunistic(tls_parameters)
            })
            .timeout(Some(Duration::from_secs(10)));
        let user = config.get_string("mailerUser").unwrap_or_default();
        if !user.is_empty() {
            builder = builder.credentials(Credentials::new(
                user,
                config.get_string("mailerPassword").unwrap_or_default(),
            ));
        }
        Ok(SmtpMailer {
            transport: builder.build(),
            from,
            envelope_from,
        })
    }
}

impl Mailer for SmtpMailer {
    fn send(&self, mail: Mail) -> Result<(), String> {
        let to: Mailbox = mail
            .to
            .parse()
            .map_err(|err| format!("invalid recipient: {err}"))?;
        let envelope = Envelope::new(
            Some(self.envelope_from.email.clone()),
            vec![to.email.clone()],
        )
        .map_err(|err| err.to_string())?;
        let message = Message::builder()
            .from(self.from.clone())
            .to(to)
            .subject(mail.subject)
            .envelope(envelope)
            .body(mail.body)
            .map_err(|err| err.to_string())?;
        self.transport
            .send(&message)
            .map_err(|err| err.to_string())?;
        Ok(())
    }
}

/// Picks the mailer for a configuration: SMTP when the
/// provider is `smtp` (the log mailer if that configuration
/// is unusable), the log mailer otherwise.
pub fn mailer_from_config(config: &Config) -> Arc<dyn Mailer> {
    if config.get_string("mailerProvider").as_deref() == Some("smtp") {
        match SmtpMailer::from_config(config) {
            Ok(mailer) => return Arc::new(mailer),
            Err(err) => {
                eprintln!("[mail] SMTP configuration invalid ({err}); using the log mailer");
            }
        }
    }
    Arc::new(LogMailer::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    /// A minimal SMTP server on a thread: records the
    /// envelope sender and the message data, speaks just
    /// enough protocol for one delivery.
    fn fake_smtp_server() -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let transcript = Arc::new(Mutex::new(Vec::new()));
        let captured = transcript.clone();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut writer = stream;
            let send = |writer: &mut std::net::TcpStream, line: &str| {
                writer.write_all(line.as_bytes()).unwrap();
            };
            send(&mut writer, "220 fake ESMTP\r\n");
            let mut in_data = false;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                let trimmed = line.trim_end().to_string();
                if in_data {
                    if trimmed == "." {
                        in_data = false;
                        send(&mut writer, "250 queued\r\n");
                    } else {
                        captured.lock().unwrap().push(trimmed);
                    }
                    continue;
                }
                let command = trimmed.split(' ').next().unwrap_or("").to_uppercase();
                match command.as_str() {
                    "EHLO" | "HELO" => send(&mut writer, "250-fake\r\n250 AUTH PLAIN LOGIN\r\n"),
                    "MAIL" => {
                        captured.lock().unwrap().push(trimmed.clone());
                        send(&mut writer, "250 ok\r\n");
                    }
                    "RCPT" => send(&mut writer, "250 ok\r\n"),
                    "DATA" => {
                        in_data = true;
                        send(&mut writer, "354 go ahead\r\n");
                    }
                    "QUIT" => {
                        send(&mut writer, "221 bye\r\n");
                        break;
                    }
                    _ => send(&mut writer, "250 ok\r\n"),
                }
            }
        });
        (port, transcript)
    }

    #[test]
    fn smtp_mailer_delivers_with_the_forks_addresses() {
        let (port, transcript) = fake_smtp_server();
        let env: HashMap<String, String> = [
            ("MAILER_HOST".to_string(), "127.0.0.1".to_string()),
            ("MAILER_PORT".to_string(), port.to_string()),
            (
                "MAILER_FROM_ADDRESS".to_string(),
                "sender@example.com".to_string(),
            ),
            (
                "MAILER_ENVELOPE_FROM_ADDRESS".to_string(),
                "Reflexion <bounce@example.com>".to_string(),
            ),
        ]
        .into_iter()
        .collect();
        let config = Config::from_sources(None, &env);
        let mailer = SmtpMailer::from_config(&config).unwrap();
        mailer
            .send(Mail {
                to: "user@example.com".to_string(),
                subject: "Verify your account".to_string(),
                body: "open the link".to_string(),
            })
            .unwrap();
        let lines = transcript.lock().unwrap().clone();
        assert!(
            lines
                .iter()
                .any(|line| line == "MAIL FROM:<bounce@example.com>"),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("From: sender@example.com")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("To: user@example.com")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line == "Subject: Verify your account"),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|line| line == "open the link"),
            "{lines:?}"
        );
    }
}
