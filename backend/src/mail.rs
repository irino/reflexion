//! Outgoing mail for account verification.
//!
//! The Node backends send the verification link by SMTP
//! (`mailerProvider` and friends in `configs.js`). This slice ships
//! the mailer trait plus a log mailer that records messages in
//! memory — the development default, and what the contract tests
//! read the verification link from. An SMTP implementation behind
//! the same trait is a follow-up; the register flow treats a mailer
//! error as non-fatal only for the log mailer, matching how the
//! development environments (mailpit / log) are used.

use std::sync::{Arc, Mutex};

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
