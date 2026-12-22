// SPDX-License-Identifier: Apache-2.0
//! Configuration loading compatible with the Node backends'
//! `configs.js` (both the aikonlee fork and the official v6.3.37).
//!
//! Compatibility contract (Phase 3 design decision, 2026-11-29):
//!
//! - The same key names are used (`httpPort`, `captchaEnforced`,
//!   `userTokenSecretKey`, ...). Defaults are the union of both
//!   versions' defaults, with the fork's values winning where they
//!   differ, because the fork is the project's reference version.
//! - Environment variables override values exactly as the Node
//!   backends do: a set of dedicated names (`USER_SECRET_KEY` for
//!   `userTokenSecretKey`, `DEVICE_SECRET_KEY` for
//!   `deviceTokenSecretKey`, `AGENT_BROKER_URL` for `agentBroker`,
//!   `REST_SERVER_URL`, `UI_SERVER_URL`, `MONGO_URL`, `REDIS_URL`,
//!   `HTTP_PORT`, `HTTPS_PORT`, `MAILER_PROVIDER`) plus the fork's
//!   generic rule — any key may be overridden by its UPPER_SNAKE_CASE
//!   form (`userTokenExpiration` → `USER_TOKEN_EXPIRATION`).
//! - An optional JSON overlay file carries the same key names,
//!   either flat or nested per profile (`default`, `development`,
//!   `testing`, `production`, `hosted`, `manage`), mirroring the
//!   `configs.js` structure. The active profile is chosen by
//!   `NODE_ENV`, as in the Node backends. `configs.js` itself is
//!   JavaScript and cannot be parsed; the overlay is its JSON twin.
//! - Unknown keys are accepted and ignored (both versions define
//!   keys the other lacks, and this backend does not implement every
//!   subsystem yet); missing keys fall back to the defaults. Legacy
//!   keys that have no Rust counterpart yet (`mongoUrl`, `redisUrl`,
//!   billing keys, ...) parse without error.
//! - Rust-specific keys use the same conventions: `databaseUrl`
//!   (env `DATABASE_URL`) selects the store — a `postgres://` URL
//!   for PostgreSQL + JSONB, or a `sqlite:` URL for the embedded
//!   single-binary form.
//!
//! The effective captcha policy mirrors the fork's
//! `getClientConfig()`: captcha counts as enforced when the profile
//! is production *or* `captchaEnforced` is set.
//!
//! Token secrets (`userTokenSecretKey` / `deviceTokenSecretKey`)
//! keep the Node backends' placeholder defaults at this layer so
//! the loader stays a faithful `configs.js` twin, but the binary
//! never serves with them: `secrets::resolve` runs at startup
//! (OP-06) and refuses an explicitly configured placeholder,
//! generates and persists a strong secret for an unset one, and
//! honours the previous-key slots
//! (`userTokenSecretKeyPrevious` / `deviceTokenSecretKeyPrevious`)
//! that rotation verifies against. Which keys the operator set
//! explicitly (overlay file or environment) is therefore tracked
//! alongside the merged values.

use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// Dedicated environment variable names that do not follow the
/// generic UPPER_SNAKE_CASE rule, taken from both `configs.js`
/// versions.
const ENV_ALIASES: &[(&str, &str)] = &[
    ("userTokenSecretKey", "USER_SECRET_KEY"),
    ("deviceTokenSecretKey", "DEVICE_SECRET_KEY"),
    ("userTokenSecretKeyPrevious", "USER_SECRET_KEY_PREVIOUS"),
    ("deviceTokenSecretKeyPrevious", "DEVICE_SECRET_KEY_PREVIOUS"),
    ("secretsFile", "REFLEXION_SECRETS_FILE"),
    ("agentBroker", "AGENT_BROKER_URL"),
    ("corsWhiteList", "CORS_WHITELIST"),
    ("restServerUrl", "REST_SERVER_URL"),
    ("uiServerUrl", "UI_SERVER_URL"),
    ("mongoUrl", "MONGO_URL"),
    ("mongoAnalyticsUrl", "MONGO_ANALYTICS_URL"),
    ("redisUrl", "REDIS_URL"),
    ("httpPort", "HTTP_PORT"),
    ("httpsPort", "HTTPS_PORT"),
    ("httpsCert", "HTTPS_CERT"),
    ("httpsCertKey", "HTTPS_CERT_KEY"),
    ("mailerProvider", "MAILER_PROVIDER"),
];

/// Converts a camelCase config key to its generic UPPER_SNAKE_CASE
/// environment variable name (`userTokenExpiration` →
/// `USER_TOKEN_EXPIRATION`).
fn generic_env_name(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    for ch in key.chars() {
        if ch.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(ch.to_ascii_uppercase());
    }
    out
}

/// The merged configuration: defaults, overlaid with the JSON file
/// (default section, then the active profile's section), overlaid
/// with environment variables.
#[derive(Clone)]
pub struct Config {
    values: Map<String, Value>,
    profile: String,
    /// Keys the operator set explicitly, via the JSON overlay or
    /// the environment (as opposed to the built-in defaults).
    /// `secrets::resolve` needs the distinction: an explicitly
    /// configured placeholder secret is a startup refusal, an
    /// unset one is generated and persisted.
    explicit: HashSet<String>,
}

/// Keys whose values must never appear in a debug rendering.
const REDACTED_KEYS: &[&str] = &[
    "userTokenSecretKey",
    "deviceTokenSecretKey",
    "userTokenSecretKeyPrevious",
    "deviceTokenSecretKeyPrevious",
    "captchaKey",
    "mailerPassword",
];

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut values = self.values.clone();
        for key in REDACTED_KEYS {
            if values.contains_key(*key) {
                values.insert(key.to_string(), Value::from("<redacted>"));
            }
        }
        f.debug_struct("Config")
            .field("values", &values)
            .field("profile", &self.profile)
            .field("explicit", &self.explicit)
            .finish()
    }
}

impl Config {
    /// Builds a configuration from explicit sources. `file` is the
    /// parsed JSON overlay (or `None`), `env` the environment to
    /// consult for overrides. This is the testable core of
    /// [`Config::load`].
    pub fn from_sources(file: Option<&Value>, env: &HashMap<String, String>) -> Config {
        let profile = env
            .get("NODE_ENV")
            .cloned()
            .unwrap_or_else(|| "development".to_string());
        let mut values = Self::defaults();
        let mut explicit = HashSet::new();
        if let Some(file) = file.and_then(Value::as_object) {
            if let Some(defaults) = file.get("default").and_then(Value::as_object) {
                merge(&mut values, defaults, &mut explicit);
            }
            if let Some(section) = file.get(&profile).and_then(Value::as_object) {
                merge(&mut values, section, &mut explicit);
            }
            // A flat overlay (no profile sections) applies directly.
            if !file.contains_key("default") && !file.contains_key(&profile) {
                merge(&mut values, file, &mut explicit);
            }
        }
        // Environment overrides: dedicated aliases first, then the
        // generic rule for every known key.
        let keys: Vec<String> = values.keys().cloned().collect();
        for key in keys {
            let alias = ENV_ALIASES
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, env_name)| *env_name);
            let generic = generic_env_name(&key);
            for env_name in alias
                .iter()
                .copied()
                .chain(std::iter::once(generic.as_str()))
            {
                if let Some(raw) = env.get(env_name) {
                    values.insert(key.clone(), coerce_like(values.get(&key), raw));
                    explicit.insert(key.clone());
                    break;
                }
            }
        }
        Config {
            values,
            profile,
            explicit,
        }
    }

    /// Loads the configuration from the process environment and the
    /// JSON overlay file named by `REFLEXION_CONFIG` (default
    /// `./configs.json`, silently skipped when absent).
    pub fn load() -> Config {
        let env: HashMap<String, String> = std::env::vars().collect();
        let path = env
            .get("REFLEXION_CONFIG")
            .cloned()
            .unwrap_or_else(|| "configs.json".to_string());
        let file = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        Self::from_sources(file.as_ref(), &env)
    }

    /// The active profile (`NODE_ENV`, default `development`).
    pub fn profile(&self) -> &str {
        &self.profile
    }

    /// Raw access to any key, including ones without a typed getter.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    /// String value of `key`, accepting numbers/booleans in their
    /// textual form (environment overrides arrive as strings).
    pub fn get_string(&self, key: &str) -> Option<String> {
        match self.values.get(key)? {
            Value::String(text) => Some(text.clone()),
            Value::Number(num) => Some(num.to_string()),
            Value::Bool(flag) => Some(flag.to_string()),
            _ => None,
        }
    }

    /// Boolean value of `key`; the strings `"true"`/`"false"` (the
    /// form environment overrides take) are honoured.
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        match self.values.get(key)? {
            Value::Bool(flag) => Some(*flag),
            Value::String(text) => match text.as_str() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    /// Integer value of `key`; numeric strings are parsed.
    pub fn get_u64(&self, key: &str) -> Option<u64> {
        match self.values.get(key)? {
            Value::Number(num) => num.as_u64(),
            Value::String(text) => text.parse().ok(),
            _ => None,
        }
    }

    /// HTTP listen port (`httpPort`, default 3000).
    pub fn http_port(&self) -> u16 {
        self.get_u64("httpPort").unwrap_or(3000) as u16
    }

    /// HTTPS listen port (`httpsPort`, default 3443).
    pub fn https_port(&self) -> u16 {
        self.get_u64("httpsPort").unwrap_or(3443) as u16
    }

    /// PEM certificate (chain) file for the HTTPS listener
    /// (`httpsCert` / `HTTPS_CERT`); empty when TLS is not
    /// configured.
    pub fn https_cert(&self) -> String {
        self.get_string("httpsCert").unwrap_or_default()
    }

    /// PEM private-key file for the HTTPS listener
    /// (`httpsCertKey` / `HTTPS_CERT_KEY`); empty when TLS is
    /// not configured.
    pub fn https_cert_key(&self) -> String {
        self.get_string("httpsCertKey").unwrap_or_default()
    }

    /// Whether plain-HTTP requests redirect to HTTPS while
    /// the HTTPS listener is enabled (`shouldRedirectHttps`,
    /// default true, the fork's base default).
    pub fn should_redirect_https(&self) -> bool {
        self.get_bool("shouldRedirectHttps").unwrap_or(true)
    }

    /// Port named in HTTP→HTTPS redirect targets
    /// (`redirectHttpsPort`, default 3443).
    pub fn redirect_https_port(&self) -> u16 {
        self.get_u64("redirectHttpsPort").unwrap_or(3443) as u16
    }

    /// Secret used to sign user JWTs (`userTokenSecretKey`).
    /// After `secrets::resolve` this is never the placeholder
    /// outside explicit development mode.
    pub fn user_token_secret(&self) -> String {
        self.get_string("userTokenSecretKey")
            .unwrap_or_else(|| crate::secrets::PLACEHOLDER_SECRET.to_string())
    }

    /// Secret used to sign device-channel JWTs
    /// (`deviceTokenSecretKey`).
    pub fn device_token_secret(&self) -> String {
        self.get_string("deviceTokenSecretKey")
            .unwrap_or_else(|| crate::secrets::PLACEHOLDER_SECRET.to_string())
    }

    /// Previous user-token secret (`userTokenSecretKeyPrevious`,
    /// env `USER_SECRET_KEY_PREVIOUS`): during rotation, tokens
    /// signed with it still verify while new tokens are signed
    /// with the current secret. `None` when unset or empty.
    pub fn user_token_secret_previous(&self) -> Option<String> {
        self.get_string("userTokenSecretKeyPrevious")
            .filter(|value| !value.is_empty())
    }

    /// Previous device-token secret
    /// (`deviceTokenSecretKeyPrevious`, env
    /// `DEVICE_SECRET_KEY_PREVIOUS`); see
    /// [`Config::user_token_secret_previous`].
    pub fn device_token_secret_previous(&self) -> Option<String> {
        self.get_string("deviceTokenSecretKeyPrevious")
            .filter(|value| !value.is_empty())
    }

    /// Whether the development placeholder secrets are explicitly
    /// allowed (`allowDevelopmentSecrets`, env
    /// `ALLOW_DEVELOPMENT_SECRETS`, default false). This is the
    /// only bypass of the startup placeholder refusal, and it is
    /// deliberately a dedicated flag: the `NODE_ENV` profile
    /// defaults to `development`, so the profile cannot carry
    /// this meaning.
    pub fn allow_development_secrets(&self) -> bool {
        self.get_bool("allowDevelopmentSecrets").unwrap_or(false)
    }

    /// Path of the generated-secrets file (`secretsFile`, env
    /// `REFLEXION_SECRETS_FILE`); empty selects the default
    /// location derived in `secrets::resolve` (next to the
    /// SQLite database file, else the working directory).
    pub fn secrets_file(&self) -> String {
        self.get_string("secretsFile").unwrap_or_default()
    }

    /// Whether `key` was set explicitly (overlay or environment)
    /// rather than taken from the built-in defaults.
    pub(crate) fn was_explicit(&self, key: &str) -> bool {
        self.explicit.contains(key)
    }

    /// Replaces a string value; used by `secrets::resolve` to
    /// install a generated or persisted secret.
    pub(crate) fn set_string(&mut self, key: &str, value: String) {
        self.values.insert(key.to_string(), Value::from(value));
    }

    /// Access-token lifetime in seconds (`userTokenExpiration`).
    pub fn user_token_expiration(&self) -> u64 {
        self.get_u64("userTokenExpiration").unwrap_or(300)
    }

    /// Refresh-token lifetime in seconds
    /// (`userRefreshTokenExpiration`).
    pub fn user_refresh_token_expiration(&self) -> u64 {
        self.get_u64("userRefreshTokenExpiration")
            .unwrap_or(604_800)
    }

    /// Turnstile secret key (`captchaKey`); empty when unset.
    pub fn captcha_key(&self) -> String {
        self.get_string("captchaKey").unwrap_or_default()
    }

    /// Turnstile site key (`captchaSiteKey`); empty when unset.
    pub fn captcha_site_key(&self) -> String {
        self.get_string("captchaSiteKey").unwrap_or_default()
    }

    /// Whether captcha verification is effectively enforced,
    /// mirroring the fork's `getClientConfig()`: always in the
    /// production profile, otherwise per `captchaEnforced`.
    pub fn captcha_enforced(&self) -> bool {
        self.profile == "production" || self.get_bool("captchaEnforced").unwrap_or(false)
    }

    /// Statistics poll period (`statsPollPeriod`, env
    /// `STATS_POLL_PERIOD`, milliseconds): how often the backend
    /// sends `get-device-stats` to each connected device and
    /// stores the answer. The fork's key and default (30 s).
    /// Values below one second are clamped to one second: the
    /// poll rewrites each device's stored statistics document,
    /// so a sub-second period is a self-inflicted write storm
    /// at fleet scale (see docs/sqlite-standalone.md).
    pub fn stats_poll_period(&self) -> std::time::Duration {
        let millis = self.get_u64("statsPollPeriod").unwrap_or(30_000);
        std::time::Duration::from_millis(millis.max(1_000))
    }

    /// Device job timeout (`jobTimeout`, env `JOB_TIMEOUT`,
    /// milliseconds): how long the backend waits for a
    /// job-class device message (sync-device apply, token
    /// rotation, mutations) to answer. The original
    /// `configs.js` value is 180000 (180 s); the previous
    /// fixed 10 s was an invented shorter value and made
    /// the first apply after a VPP restart 502 while the
    /// agent was still converging inside its own bounded
    /// waits (F55, tranche 21). Values below one second
    /// are clamped to one second.
    pub fn job_timeout(&self) -> std::time::Duration {
        let millis = self.get_u64("jobTimeout").unwrap_or(180_000);
        std::time::Duration::from_millis(millis.max(1_000))
    }

    /// Direct device-message timeout
    /// (`directMessageTimeout`, env
    /// `DIRECT_MESSAGE_TIMEOUT`, milliseconds): how long
    /// the backend waits for a direct read from a device
    /// (statistics, info, routes, logs, status). The
    /// original `configs.js` value is 15000 (15 s).
    /// Values below one second are clamped to one second.
    pub fn direct_message_timeout(&self) -> std::time::Duration {
        let millis = self.get_u64("directMessageTimeout").unwrap_or(15_000);
        std::time::Duration::from_millis(millis.max(1_000))
    }

    /// Database URL (`databaseUrl` / `DATABASE_URL`). Defaults to
    /// an embedded SQLite file so the binary runs standalone.
    pub fn database_url(&self) -> String {
        self.get_string("databaseUrl")
            .unwrap_or_else(|| "sqlite://reflexion.db".to_string())
    }

    /// Union of both `configs.js` versions' defaults for the keys
    /// this backend understands so far. The fork's values win where
    /// the versions differ (it is the reference version); keys only
    /// the official version defines are kept as accepted legacy.
    fn defaults() -> Map<String, Value> {
        let mut map = Map::new();
        let mut put = |key: &str, value: Value| {
            map.insert(key.to_string(), value);
        };
        put("httpPort", Value::from(3000));
        put("httpsPort", Value::from(3443));
        // TLS certificate for the HTTPS listener (the fork's
        // `httpsCert` / `httpsCertKey`, env HTTPS_CERT /
        // HTTPS_CERT_KEY). The fork defaults these to its
        // vendor's certificate paths
        // (/cert.manage.miwide.com/certificate.pem and
        // domain.key) and reads them unconditionally at
        // startup, so a fork install without certificates
        // serves nothing. reflexion is not that vendor and
        // treats the pair as opt-in instead: empty (the
        // default) means "not configured" and the backend
        // serves plain HTTP only; when both are set the HTTPS
        // listener starts, and an unreadable or invalid pair
        // fails startup (see `tls::TlsSettings::resolve`).
        put("httpsCert", Value::from(""));
        put("httpsCertKey", Value::from(""));
        // The fork's HTTP→HTTPS redirect switch: true in its
        // base defaults (and therefore in its default
        // development profile); its production / hosted /
        // manage profiles set it false and serve the API on
        // both listeners. The redirect applies only when the
        // HTTPS listener is enabled.
        put("shouldRedirectHttps", Value::from(true));
        // The port named in the redirect target (the fork's
        // `redirectHttpsPort`, env REDIRECT_HTTPS_PORT): the
        // port clients use to reach HTTPS, which may differ
        // from httpsPort behind port forwarding.
        put("redirectHttpsPort", Value::from(3443));
        put("listenHost", Value::from(""));
        put("userTokenSecretKey", Value::from("CHANGE_ME_IN_PRODUCTION"));
        put(
            "deviceTokenSecretKey",
            Value::from("CHANGE_ME_IN_PRODUCTION"),
        );
        // Rotation slots (OP-06, reflexion-only keys): the
        // previous secret each token family still verifies
        // against while a rotation is in flight. Empty (the
        // default) means no rotation in progress.
        put("userTokenSecretKeyPrevious", Value::from(""));
        put("deviceTokenSecretKeyPrevious", Value::from(""));
        // Generated-secrets file (OP-06, reflexion-only key):
        // where first-boot generated secrets persist. Empty
        // selects the derived default (see `secrets::resolve`).
        put("secretsFile", Value::from(""));
        // Explicit development-mode bypass for the placeholder
        // refusal (OP-06). Never set this in production.
        put("allowDevelopmentSecrets", Value::from(false));
        put("userTokenExpiration", Value::from(300));
        put("userRefreshTokenExpiration", Value::from(604_800));
        put("userIpReqRateLimit", Value::from(300));
        put("captchaKey", Value::from(""));
        put("captchaSiteKey", Value::from(""));
        // The fork defaults captchaEnforced to true; the official
        // version has no such key (and never enforced a captcha on
        // login). The fork is the reference version, so true wins;
        // operators coming from the official backend get the
        // production rule above plus an explicit CAPTCHA_ENFORCED
        // override, and enforcement without a captchaKey is a
        // configuration error surfaced at startup.
        put("captchaEnforced", Value::from(true));
        put("allowUsersRegistration", Value::from(true));
        put("mailerProvider", Value::from("smtp"));
        // The fork's SMTP settings (configs.js): a plain local
        // server by default, no credentials.
        put("mailerHost", Value::from("127.0.0.1"));
        put("mailerPort", Value::from(25));
        put("mailerUser", Value::from(""));
        put("mailerPassword", Value::from(""));
        // The fork's defaults name its vendor's domain
        // (noreply@miwide.com); reflexion is not that vendor,
        // so the defaults use the RFC 2606 documentation
        // domain instead. Deployments set their own address.
        put("mailerFromAddress", Value::from("noreply@example.com"));
        put(
            "mailerEnvelopeFromAddress",
            Value::from("reflexion <noreply@example.com>"),
        );
        put("mailerBypassCert", Value::from(false));
        // The fork's nodemailer well-known-service shorthand
        // (configs.js `mailerService`, env MAILER_SERVICE):
        // when non-empty it replaces mailerHost/mailerPort
        // with the provider's built-in settings. Empty (the
        // fork's default) means host/port are used.
        put("mailerService", Value::from(""));
        // The fork polls its application catalogue from a
        // remote JSON file (configs.js `applicationsUrl`,
        // env APPLICATIONS_URL): once at startup, then
        // hourly, upserting by application identifier.
        put(
            "applicationsUrl",
            Value::from("https://sandbox.flexiwan.com/Templates/applications.json"),
        );
        // The fork's own default names its production broker,
        // which is deployment-specific; the neutral default is
        // this host. Entries are `host:port` (comma-separated in
        // the AGENT_BROKER_URL env form, as in configs.js).
        put("agentBroker", Value::from(vec!["localhost:3443"]));
        // The management-side agent API version; device
        // registrations and channel handshakes are checked
        // against its compatibility window (this major or the
        // previous one), as in the fork's versioning.js.
        put("agentApiVersion", Value::from("6.0.0"));
        // The local entries of the fork's CORS whitelist
        // default (configs.js). The fork also lists its
        // vendor's hosted management UI (manage.miwide.com);
        // reflexion deployments are not that vendor, so those
        // origins are dropped — operators add their own UI's
        // origin through CORS_WHITELIST when they host one.
        put(
            "corsWhiteList",
            Value::from(vec![
                "http://localhost:3000",
                "https://localhost:3443",
                "http://0.0.0.0:3000",
                "https://0.0.0.0:3443",
            ]),
        );
        put("databaseUrl", Value::from("sqlite://reflexion.db"));
        // The fork's statistics poll period (configs.js
        // `statsPollPeriod`, milliseconds): one
        // `get-device-stats` per connected device per period.
        put("statsPollPeriod", Value::from(30_000));
        // The original's device-channel timeouts
        // (configs.js `jobTimeout` / `directMessageTimeout`,
        // milliseconds, env JOB_TIMEOUT /
        // DIRECT_MESSAGE_TIMEOUT): job-class messages
        // (sync-device apply above all) get 180 s, direct
        // reads 15 s. See `Config::job_timeout` (F55).
        put("jobTimeout", Value::from(180_000));
        put("directMessageTimeout", Value::from(15_000));
        map
    }
}

/// Shallow-merges `overlay` into `base` (later keys win), matching
/// how `configs.js` combines its profile sections.
fn merge(
    base: &mut Map<String, Value>,
    overlay: &Map<String, Value>,
    explicit: &mut HashSet<String>,
) {
    for (key, value) in overlay {
        base.insert(key.clone(), value.clone());
        explicit.insert(key.clone());
    }
}

/// Coerces an environment string to the JSON type of the value it
/// overrides, so `HTTP_PORT=4000` stays a number and
/// `CAPTCHA_ENFORCED=false` a boolean.
fn coerce_like(current: Option<&Value>, raw: &str) -> Value {
    match current {
        Some(Value::Bool(_)) => match raw {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ => Value::String(raw.to_string()),
        },
        Some(Value::Number(_)) => raw
            .parse::<i64>()
            .map(Value::from)
            .unwrap_or_else(|_| Value::String(raw.to_string())),
        // configs.js splits list-valued settings (agentBroker)
        // on commas.
        Some(Value::Array(_)) => Value::Array(
            raw.split(',')
                .map(|entry| Value::from(entry.trim()))
                .collect(),
        ),
        _ => Value::String(raw.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn defaults_match_the_fork() {
        let config = Config::from_sources(None, &env(&[]));
        assert_eq!(config.http_port(), 3000);
        assert_eq!(config.https_port(), 3443);
        assert_eq!(config.user_token_expiration(), 300);
        assert!(config.captcha_enforced());
        assert_eq!(config.profile(), "development");
        assert_eq!(
            config.stats_poll_period(),
            std::time::Duration::from_secs(30)
        );
    }

    #[test]
    fn stats_poll_period_takes_env_override_and_clamps() {
        let config = Config::from_sources(None, &env(&[("STATS_POLL_PERIOD", "60000")]));
        assert_eq!(
            config.stats_poll_period(),
            std::time::Duration::from_secs(60)
        );
        let config = Config::from_sources(None, &env(&[("STATS_POLL_PERIOD", "10")]));
        assert_eq!(
            config.stats_poll_period(),
            std::time::Duration::from_secs(1)
        );
    }

    #[test]
    fn device_timeouts_default_to_the_original_and_take_overrides() {
        let config = Config::from_sources(None, &env(&[]));
        assert_eq!(config.job_timeout(), std::time::Duration::from_secs(180));
        assert_eq!(
            config.direct_message_timeout(),
            std::time::Duration::from_secs(15)
        );
        let config = Config::from_sources(
            None,
            &env(&[("JOB_TIMEOUT", "60000"), ("DIRECT_MESSAGE_TIMEOUT", "5000")]),
        );
        assert_eq!(config.job_timeout(), std::time::Duration::from_secs(60));
        assert_eq!(
            config.direct_message_timeout(),
            std::time::Duration::from_secs(5)
        );
        // Sub-second values clamp to one second, like
        // statsPollPeriod; a zero timeout would fail every
        // device message instantly.
        let config = Config::from_sources(
            None,
            &env(&[("JOB_TIMEOUT", "0"), ("DIRECT_MESSAGE_TIMEOUT", "10")]),
        );
        assert_eq!(config.job_timeout(), std::time::Duration::from_secs(1));
        assert_eq!(
            config.direct_message_timeout(),
            std::time::Duration::from_secs(1)
        );
        // The JSON overlay carries the same key names.
        let file = json!({"default": {"jobTimeout": 90000}});
        let config = Config::from_sources(Some(&file), &env(&[]));
        assert_eq!(config.job_timeout(), std::time::Duration::from_secs(90));
    }

    #[test]
    fn generic_env_override_uses_upper_snake_case() {
        let config = Config::from_sources(
            None,
            &env(&[("USER_TOKEN_EXPIRATION", "900"), ("HTTP_PORT", "4000")]),
        );
        assert_eq!(config.user_token_expiration(), 900);
        assert_eq!(config.http_port(), 4000);
    }

    #[test]
    fn dedicated_alias_wins_for_the_token_secret() {
        let config = Config::from_sources(None, &env(&[("USER_SECRET_KEY", "s3cret")]));
        assert_eq!(config.user_token_secret(), "s3cret");
    }

    #[test]
    fn captcha_enforced_env_override_coerces_to_bool() {
        let config = Config::from_sources(None, &env(&[("CAPTCHA_ENFORCED", "false")]));
        assert!(!config.captcha_enforced());
        assert_eq!(config.get_bool("captchaEnforced"), Some(false));
    }

    #[test]
    fn production_profile_forces_captcha() {
        let config = Config::from_sources(
            None,
            &env(&[("NODE_ENV", "production"), ("CAPTCHA_ENFORCED", "false")]),
        );
        assert!(config.captcha_enforced());
    }

    #[test]
    fn json_overlay_applies_default_then_profile_sections() {
        let file = json!({
            "default": {"httpPort": 3100, "captchaSiteKey": "site-key"},
            "production": {"httpPort": 3200}
        });
        let dev = Config::from_sources(Some(&file), &env(&[]));
        assert_eq!(dev.http_port(), 3100);
        assert_eq!(dev.captcha_site_key(), "site-key");
        let prod = Config::from_sources(Some(&file), &env(&[("NODE_ENV", "production")]));
        assert_eq!(prod.http_port(), 3200);
    }

    #[test]
    fn unknown_and_legacy_keys_are_accepted() {
        let file = json!({"mongoUrl": "mongodb://example", "someForkOnlyKey": 42});
        let config = Config::from_sources(Some(&file), &env(&[]));
        assert_eq!(
            config.get_string("mongoUrl").as_deref(),
            Some("mongodb://example")
        );
        assert_eq!(config.get_u64("someForkOnlyKey"), Some(42));
    }

    #[test]
    fn tls_keys_default_to_unconfigured_and_take_env_overrides() {
        let config = Config::from_sources(None, &env(&[]));
        assert_eq!(config.https_cert(), "");
        assert_eq!(config.https_cert_key(), "");
        assert!(config.should_redirect_https());
        assert_eq!(config.redirect_https_port(), 3443);

        let config = Config::from_sources(
            None,
            &env(&[
                ("HTTPS_CERT", "/srv/tls/certificate.pem"),
                ("HTTPS_CERT_KEY", "/srv/tls/domain.key"),
                ("SHOULD_REDIRECT_HTTPS", "false"),
                ("REDIRECT_HTTPS_PORT", "443"),
            ]),
        );
        assert_eq!(config.https_cert(), "/srv/tls/certificate.pem");
        assert_eq!(config.https_cert_key(), "/srv/tls/domain.key");
        assert!(!config.should_redirect_https());
        assert_eq!(config.redirect_https_port(), 443);
    }

    #[test]
    fn secret_rotation_slots_and_dev_flag_take_env_overrides() {
        let config = Config::from_sources(
            None,
            &env(&[
                ("USER_SECRET_KEY_PREVIOUS", "old-user"),
                ("DEVICE_SECRET_KEY_PREVIOUS", "old-device"),
                ("REFLEXION_SECRETS_FILE", "/var/lib/reflexion/secrets.json"),
                ("ALLOW_DEVELOPMENT_SECRETS", "true"),
            ]),
        );
        assert_eq!(
            config.user_token_secret_previous().as_deref(),
            Some("old-user")
        );
        assert_eq!(
            config.device_token_secret_previous().as_deref(),
            Some("old-device")
        );
        assert_eq!(config.secrets_file(), "/var/lib/reflexion/secrets.json");
        assert!(config.allow_development_secrets());

        let config = Config::from_sources(None, &env(&[]));
        assert_eq!(config.user_token_secret_previous(), None);
        assert_eq!(config.device_token_secret_previous(), None);
        assert!(!config.allow_development_secrets());
    }

    #[test]
    fn explicit_keys_are_tracked_and_debug_redacts_secrets() {
        let config = Config::from_sources(None, &env(&[("USER_SECRET_KEY", "do-not-print-me")]));
        assert!(config.was_explicit("userTokenSecretKey"));
        assert!(!config.was_explicit("deviceTokenSecretKey"));
        let rendered = format!("{config:?}");
        assert!(!rendered.contains("do-not-print-me"), "{rendered}");
        assert!(rendered.contains("<redacted>"), "{rendered}");
    }

    #[test]
    fn database_url_uses_the_generic_env_rule() {
        let config =
            Config::from_sources(None, &env(&[("DATABASE_URL", "postgres://db/reflexion")]));
        assert_eq!(config.database_url(), "postgres://db/reflexion");
    }
}
