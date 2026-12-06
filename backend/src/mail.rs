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

/// How the connection to the SMTP server is protected,
/// mirroring nodemailer's `secure` / `requireTLS` /
/// `ignoreTLS` preset flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TlsMode {
    /// Implicit TLS from the connect (`secure: true`).
    Implicit,
    /// Cleartext start, STARTTLS when offered.
    StartTls,
    /// Cleartext start, STARTTLS mandatory (`requireTLS`).
    StartTlsRequired,
    /// No TLS at all (`ignoreTLS`).
    None,
}

/// One nodemailer well-known service preset (the fork's
/// `mailerService` shorthand): the provider's own host, port
/// and TLS behaviour, which replace `mailerHost` /
/// `mailerPort` wholesale when a service is named.
#[derive(Debug, Clone, Copy)]
struct ServicePreset {
    host: &'static str,
    /// `None` keeps nodemailer's default (587, or 465 when
    /// implicit TLS applies).
    port: Option<u16>,
    tls: TlsMode,
    /// The preset forces the LOGIN authentication mechanism.
    auth_login: bool,
    /// Amazon SES presets: the region the host is built from
    /// (`email-smtp.<region>.amazonaws.com`); `host` is empty
    /// for these.
    ses_region: Option<&'static str>,
}

impl ServicePreset {
    const fn new(host: &'static str, port: u16, tls: TlsMode) -> ServicePreset {
        ServicePreset {
            host,
            port: Some(port),
            tls,
            auth_login: false,
            ses_region: Option::None,
        }
    }
    const fn login(mut self) -> ServicePreset {
        self.auth_login = true;
        self
    }
}

/// Normalizes a service name the way nodemailer's resolver
/// does: case-insensitive, spaces and punctuation ignored.
fn normalize_service_name(raw: &str) -> String {
    raw.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

/// Resolves a `mailerService` value to its preset, following
/// nodemailer's well-known services list (the fork pins
/// nodemailer 10.5.0): canonical names, aliases, provider
/// domains, and a full e-mail address (resolved by domain).
/// `None` for a name nodemailer does not know.
fn well_known_service(raw: &str) -> Option<ServicePreset> {
    use TlsMode::{Implicit, None as NoTls, StartTls, StartTlsRequired};
    let name = if raw.contains('@') {
        // A full address resolves by its domain.
        let domain = raw.rsplit('@').next().unwrap_or("");
        match normalize_service_name(domain).as_str() {
            "gmailcom" | "googlemailcom" => "gmail".to_string(),
            "yahoocom" => "yahoo".to_string(),
            "mecom" | "maccom" => "icloud".to_string(),
            _ => return Option::None,
        }
    } else {
        normalize_service_name(raw)
    };
    // Amazon SES regions share one host pattern.
    if let Some(region) = name.strip_prefix("ses") {
        const SES_REGIONS: &[(&str, &str)] = &[
            ("apnortheast1", "ap-northeast-1"),
            ("apnortheast2", "ap-northeast-2"),
            ("apnortheast3", "ap-northeast-3"),
            ("apsouth1", "ap-south-1"),
            ("apsoutheast1", "ap-southeast-1"),
            ("apsoutheast2", "ap-southeast-2"),
            ("cacentral1", "ca-central-1"),
            ("eucentral1", "eu-central-1"),
            ("eunorth1", "eu-north-1"),
            ("euwest1", "eu-west-1"),
            ("euwest2", "eu-west-2"),
            ("euwest3", "eu-west-3"),
            ("saeast1", "sa-east-1"),
            ("useast1", "us-east-1"),
            ("useast2", "us-east-2"),
            ("usgoveast1", "us-gov-east-1"),
            ("usgovwest1", "us-gov-west-1"),
            ("uswest1", "us-west-1"),
            ("uswest2", "us-west-2"),
        ];
        let dashed = if region.is_empty() {
            Some("us-east-1")
        } else {
            SES_REGIONS
                .iter()
                .find(|(flat, _)| *flat == region)
                .map(|(_, dashed)| *dashed)
        };
        return dashed.map(|region| ServicePreset {
            host: "",
            port: Some(465),
            tls: Implicit,
            auth_login: false,
            ses_region: Some(region),
        });
    }
    let preset = match name.as_str() {
        "126" => ServicePreset::new("smtp.126.com", 465, Implicit),
        "163" => ServicePreset::new("smtp.163.com", 465, Implicit),
        "1und1" => ServicePreset::new("smtp.1und1.de", 465, Implicit).login(),
        "aliyun" => ServicePreset::new("smtp.aliyun.com", 465, Implicit),
        "aliyunqiye" => ServicePreset::new("smtp.qiye.aliyun.com", 465, Implicit),
        "aol" => ServicePreset::new("smtp.aol.com", 587, StartTls),
        "aruba" => ServicePreset::new("smtps.aruba.it", 465, Implicit).login(),
        "bluewin" => ServicePreset::new("smtpauths.bluewin.ch", 465, Implicit),
        "bol" => ServicePreset::new("smtp.bol.com.br", 587, StartTlsRequired),
        "debugmail" => ServicePreset::new("debugmail.io", 25, StartTls),
        "disroot" => ServicePreset::new("disroot.org", 587, StartTls).login(),
        "dynect" | "dynectemail" => ServicePreset::new("smtp.dynect.net", 25, StartTls),
        "elasticemail" => ServicePreset::new("smtp.elasticemail.com", 465, Implicit),
        "ethereal" => ServicePreset::new("smtp.ethereal.email", 587, StartTls),
        "fastmail" => ServicePreset::new("smtp.fastmail.com", 465, Implicit),
        "feishumail" => ServicePreset::new("smtp.feishu.cn", 465, Implicit),
        "fe" | "forwardemail" => ServicePreset::new("smtp.forwardemail.net", 465, Implicit),
        "gandi" | "gandimail" => ServicePreset::new("mail.gandi.net", 587, StartTls),
        "gmail" | "googlemail" => ServicePreset::new("smtp.gmail.com", 465, Implicit),
        "gmailworkspace" => ServicePreset::new("smtp-relay.gmail.com", 465, Implicit),
        "gmx" => ServicePreset::new("mail.gmx.com", 587, StartTls),
        "godaddy" => ServicePreset::new("smtpout.secureserver.net", 25, StartTls),
        "godaddyasia" => ServicePreset::new("smtp.asia.secureserver.net", 25, StartTls),
        "godaddyeurope" => ServicePreset::new("smtp.europe.secureserver.net", 25, StartTls),
        "hotee" => ServicePreset {
            host: "mail.hot.ee",
            port: Option::None,
            tls: StartTls,
            auth_login: false,
            ses_region: Option::None,
        },
        "hotmail" | "outlook" | "outlookcom" => {
            ServicePreset::new("smtp-mail.outlook.com", 587, StartTls)
        }
        "icloud" | "me" | "mac" => ServicePreset::new("smtp.mail.me.com", 587, StartTls),
        "infomaniak" => ServicePreset::new("mail.infomaniak.com", 587, StartTls),
        "kolabnow" => ServicePreset::new("smtp.kolabnow.com", 465, Implicit).login(),
        "loopia" => ServicePreset::new("mailcluster.loopia.se", 465, Implicit),
        "loops" => ServicePreset::new("smtp.loops.so", 587, StartTls),
        "mailee" => ServicePreset {
            host: "smtp.mail.ee",
            port: Option::None,
            tls: StartTls,
            auth_login: false,
            ses_region: Option::None,
        },
        "mailru" => ServicePreset::new("smtp.mail.ru", 465, Implicit),
        "mailcatchapp" => ServicePreset::new("sandbox-smtp.mailcatch.app", 2525, StartTls),
        "maildev" => ServicePreset::new("localhost", 1025, NoTls),
        "mailersend" => ServicePreset::new("smtp.mailersend.net", 587, StartTls),
        "mailgun" => ServicePreset::new("smtp.mailgun.org", 465, Implicit),
        "mailjet" => ServicePreset::new("in.mailjet.com", 587, StartTls),
        "mailosaur" => ServicePreset::new("mailosaur.io", 25, StartTls),
        "mailtrap" => ServicePreset::new("live.smtp.mailtrap.io", 587, StartTls),
        "mandrill" => ServicePreset::new("smtp.mandrillapp.com", 587, StartTls),
        "naver" => ServicePreset::new("smtp.naver.com", 587, StartTls),
        "ohmysmtp" => ServicePreset::new("smtp.ohmysmtp.com", 587, StartTls),
        "one" => ServicePreset::new("send.one.com", 465, Implicit),
        "omb" | "openmailbox" => ServicePreset::new("smtp.openmailbox.org", 465, Implicit),
        "outlook365" => ServicePreset::new("smtp.office365.com", 587, StartTls),
        "postmark" | "postmarkapp" => ServicePreset::new("smtp.postmarkapp.com", 2525, StartTls),
        "proton" => ServicePreset::new("smtp.protonmail.ch", 587, StartTlsRequired),
        "qiyealiyun" => ServicePreset::new("smtp.mxhichina.com", 465, Implicit),
        "qq" => ServicePreset::new("smtp.qq.com", 465, Implicit),
        "qqex" | "qqenterprise" => ServicePreset::new("smtp.exmail.qq.com", 465, Implicit),
        "resend" => ServicePreset::new("smtp.resend.com", 465, Implicit),
        "runbox" => ServicePreset::new("smtp.runbox.com", 465, Implicit),
        "sendcloud" => ServicePreset::new("smtp.sendcloud.net", 2525, StartTls),
        "sendgrid" => ServicePreset::new("smtp.sendgrid.net", 587, StartTls),
        "brevo" | "sendinblue" => ServicePreset::new("smtp-relay.brevo.com", 587, StartTls),
        "sendpulse" => ServicePreset::new("smtp-pulse.com", 465, Implicit),
        "seznam" => ServicePreset::new("smtp.seznam.cz", 465, Implicit),
        "smtp2go" => ServicePreset::new("mail.smtp2go.com", 2525, StartTls),
        "sparkpost" | "sparkpostmail" => {
            ServicePreset::new("smtp.sparkpostmail.com", 587, StartTls)
        }
        "tipimail" => ServicePreset::new("smtp.tipimail.com", 587, StartTls),
        "turbosmtp" => ServicePreset::new("pro.turbo-smtp.com", 465, Implicit),
        "turbosmtpeu" => ServicePreset::new("pro.eu.turbo-smtp.com", 465, Implicit),
        "tutanota" => ServicePreset::new("smtp.tutanota.com", 465, Implicit),
        "yahoo" => ServicePreset::new("smtp.mail.yahoo.com", 465, Implicit),
        "yandex" => ServicePreset::new("smtp.yandex.ru", 465, Implicit),
        "zimbra" => ServicePreset::new("smtp.zimbra.com", 587, StartTlsRequired),
        "zoho" => ServicePreset::new("smtp.zoho.com", 465, Implicit).login(),
        _ => return Option::None,
    };
    Some(preset)
}

/// The effective connection settings for a configuration:
/// host, port, TLS mode and the LOGIN-mechanism restriction.
///
/// A non-empty `mailerService` replaces `mailerHost` /
/// `mailerPort` with the well-known preset, exactly as the
/// fork's nodemailer setup does (the host/port settings never
/// reach the transport in that case). An unknown service name
/// is not validated by the fork either: nodemailer then runs
/// with its own defaults (localhost:587), and the configured
/// host/port are still not consulted — mirrored here, with a
/// warning on stderr. Without a service, the host/port
/// settings apply, with implicit TLS on port 465 and
/// opportunistic STARTTLS elsewhere.
#[derive(Debug, PartialEq, Eq)]
struct SmtpSettings {
    host: String,
    port: u16,
    tls: TlsMode,
    auth_login: bool,
}

fn smtp_settings(config: &Config) -> SmtpSettings {
    let service = config.get_string("mailerService").unwrap_or_default();
    if !service.is_empty() {
        if let Some(preset) = well_known_service(&service) {
            let host = match preset.ses_region {
                Some(region) => format!("email-smtp.{region}.amazonaws.com"),
                Option::None => preset.host.to_string(),
            };
            let port = preset.port.unwrap_or(if preset.tls == TlsMode::Implicit {
                465
            } else {
                587
            });
            return SmtpSettings {
                host,
                port,
                tls: preset.tls,
                auth_login: preset.auth_login,
            };
        }
        eprintln!("[mail] unknown mailerService {service:?}; using nodemailer's defaults");
        return SmtpSettings {
            host: "localhost".to_string(),
            port: 587,
            tls: TlsMode::StartTls,
            auth_login: false,
        };
    }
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
    SmtpSettings {
        host,
        port,
        tls: if port == 465 {
            TlsMode::Implicit
        } else {
            TlsMode::StartTls
        },
        auth_login: false,
    }
}

/// The configured SMTP credentials. The fork adds `auth`
/// only when *both* the user and the password are non-empty;
/// one without the other means no authentication at all.
fn smtp_credentials(config: &Config) -> Option<(String, String)> {
    let user = config.get_string("mailerUser").unwrap_or_default();
    let pass = config.get_string("mailerPassword").unwrap_or_default();
    if user.is_empty() || pass.is_empty() {
        Option::None
    } else {
        Some((user, pass))
    }
}

/// SMTP delivery through the configured server (lettre's
/// blocking transport). Mirrors the fork's nodemailer setup:
/// a `mailerService` well-known provider supplies its own
/// host/port/TLS settings when named; otherwise implicit TLS
/// on port 465 and opportunistic STARTTLS on other ports.
/// AUTH only when both a user and a password are configured,
/// and separate header From (`mailerFromAddress`) and
/// envelope From (`mailerEnvelopeFromAddress`) addresses.
pub struct SmtpMailer {
    transport: SmtpTransport,
    from: Mailbox,
    envelope_from: Mailbox,
}

impl SmtpMailer {
    /// Builds the transport from the merged configuration.
    pub fn from_config(config: &Config) -> Result<SmtpMailer, String> {
        let settings = smtp_settings(config);
        let host = settings.host.clone();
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
        let tls = match settings.tls {
            TlsMode::Implicit => Tls::Wrapper(tls_parameters),
            TlsMode::StartTls => Tls::Opportunistic(tls_parameters),
            TlsMode::StartTlsRequired => Tls::Required(tls_parameters),
            TlsMode::None => Tls::None,
        };
        let mut builder = SmtpTransport::builder_dangerous(&host)
            .port(settings.port)
            .tls(tls)
            .timeout(Some(Duration::from_secs(10)));
        if settings.auth_login {
            builder = builder.authentication(vec![
                lettre::transport::smtp::authentication::Mechanism::Login,
            ]);
        }
        if let Some((user, password)) = smtp_credentials(config) {
            builder = builder.credentials(Credentials::new(user, password));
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

    fn config_with(pairs: &[(&str, &str)]) -> Config {
        let env: HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        Config::from_sources(None, &env)
    }

    #[test]
    fn well_known_services_resolve_like_nodemailer() {
        let gmail = well_known_service("gmail").unwrap();
        assert_eq!(gmail.host, "smtp.gmail.com");
        assert_eq!(gmail.port, Some(465));
        assert_eq!(gmail.tls, TlsMode::Implicit);
        // Aliases, case and punctuation are ignored, and a
        // full address resolves by domain.
        assert_eq!(
            well_known_service("Google Mail").unwrap().host,
            "smtp.gmail.com"
        );
        assert_eq!(
            well_known_service("someone@googlemail.com").unwrap().host,
            "smtp.gmail.com"
        );
        assert_eq!(
            well_known_service("Outlook").unwrap().host,
            "smtp-mail.outlook.com"
        );
        assert_eq!(
            well_known_service("Outlook365").unwrap().host,
            "smtp.office365.com"
        );
        assert_eq!(
            well_known_service("iCloud").unwrap().host,
            "smtp.mail.me.com"
        );
        assert_eq!(
            well_known_service("Yahoo").unwrap().host,
            "smtp.mail.yahoo.com"
        );
        // LOGIN-forcing presets.
        assert!(well_known_service("Zoho").unwrap().auth_login);
        // requireTLS and ignoreTLS presets.
        assert_eq!(
            well_known_service("Proton").unwrap().tls,
            TlsMode::StartTlsRequired
        );
        let maildev = well_known_service("Maildev").unwrap();
        assert_eq!(maildev.host, "localhost");
        assert_eq!(maildev.tls, TlsMode::None);
        // SES, generic and by region.
        assert_eq!(
            well_known_service("SES").unwrap().ses_region,
            Some("us-east-1")
        );
        assert_eq!(
            well_known_service("SES-EU-WEST-1").unwrap().ses_region,
            Some("eu-west-1")
        );
        assert!(well_known_service("SES-MARS-1").is_none());
        assert!(well_known_service("no-such-provider").is_none());
    }

    #[test]
    fn mailer_service_replaces_host_and_port() {
        let config = config_with(&[
            ("MAILER_SERVICE", "gmail"),
            ("MAILER_HOST", "mail.internal.example"),
            ("MAILER_PORT", "2525"),
        ]);
        let settings = smtp_settings(&config);
        assert_eq!(settings.host, "smtp.gmail.com");
        assert_eq!(settings.port, 465);
        assert_eq!(settings.tls, TlsMode::Implicit);

        // No service: the configured host/port apply, with
        // the port-465 implicit-TLS rule.
        let config = config_with(&[("MAILER_HOST", "mail.internal.example")]);
        let settings = smtp_settings(&config);
        assert_eq!(settings.host, "mail.internal.example");
        assert_eq!(settings.port, 25);
        assert_eq!(settings.tls, TlsMode::StartTls);

        // An unknown service does not fall back to the
        // configured host/port (the fork validates nothing);
        // nodemailer's own defaults apply.
        let config = config_with(&[
            ("MAILER_SERVICE", "no-such-provider"),
            ("MAILER_HOST", "mail.internal.example"),
        ]);
        let settings = smtp_settings(&config);
        assert_eq!(settings.host, "localhost");
        assert_eq!(settings.port, 587);
    }

    #[test]
    fn smtp_credentials_need_both_user_and_password() {
        assert!(smtp_credentials(&config_with(&[])).is_none());
        assert!(smtp_credentials(&config_with(&[("MAILER_USER", "u")])).is_none());
        assert!(smtp_credentials(&config_with(&[("MAILER_PASSWORD", "p")])).is_none());
        assert_eq!(
            smtp_credentials(&config_with(&[
                ("MAILER_USER", "u"),
                ("MAILER_PASSWORD", "p")
            ])),
            Some(("u".to_string(), "p".to_string()))
        );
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
