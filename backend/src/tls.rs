// SPDX-License-Identifier: Apache-2.0
//! Native TLS termination for the HTTPS listener (BE-06).
//!
//! The Node backends terminate TLS in the server process
//! itself: `bin/www` hands `httpPort` and `httpsPort` to
//! `ExpressServer`, whose `launch()` reads the key/cert files
//! named by `httpsCertKey` / `httpsCert` and creates an HTTPS
//! server serving the same application as the HTTP server.
//! This module is the Rust counterpart, on a rustls stack
//! (axum-server) — no system OpenSSL dependency.
//!
//! Startup semantics (a deliberate difference from the fork,
//! which reads vendor-pathed certificate files
//! unconditionally and serves nothing when they are missing):
//!
//! - `httpsCert` and `httpsCertKey` both unset → TLS is *not
//!   configured*: no HTTPS listener, plain HTTP only, and the
//!   caller logs that HTTPS is disabled.
//! - Both set and loadable → the HTTPS listener serves the
//!   same router on `httpsPort`; the device WebSocket channel
//!   is part of that router, so it is available as WSS too.
//! - Both set but unreadable/invalid, or only one of them
//!   set → startup fails with a clear error. A configured
//!   HTTPS endpoint never silently degrades to HTTP-only.
//!
//! Redirect behaviour mirrors the fork's "secure traffic
//! only" middleware: while `shouldRedirectHttps` holds (the
//! fork's base default, and its default-profile behaviour),
//! the HTTP listener answers every request with a `307` to
//! `https://<host>:<redirectHttpsPort><url>`, exempting
//! `/.well-known/acme-challenge` (Let's Encrypt). The fork's
//! production / hosted / manage profiles set the switch
//! false; then both listeners serve the application, which
//! is what `false` does here as well.

use crate::config::Config;
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Router;
use axum_server::tls_rustls::RustlsConfig;
use std::fmt;
use std::net::SocketAddr;

/// A loaded HTTPS listener configuration, ready to serve.
pub struct TlsSettings {
    rustls_config: RustlsConfig,
}

impl fmt::Debug for TlsSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // RustlsConfig has no Debug; the loaded key material
        // must not reach logs anyway.
        f.debug_struct("TlsSettings").finish_non_exhaustive()
    }
}

/// Why a configured HTTPS listener cannot start. The message
/// is written for the operator: it names the configuration
/// keys and files involved.
#[derive(Debug)]
pub struct TlsError(String);

impl fmt::Display for TlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TlsError {}

impl TlsSettings {
    /// Resolves the HTTPS setup from the configuration, per
    /// the tri-state semantics in the module documentation.
    /// `Ok(None)` means TLS is not configured.
    pub async fn resolve(config: &Config) -> Result<Option<TlsSettings>, TlsError> {
        let cert = config.https_cert();
        let key = config.https_cert_key();
        match (cert.is_empty(), key.is_empty()) {
            (true, true) => Ok(None),
            (false, true) => Err(TlsError(
                "httpsCert is set but httpsCertKey is not: configure both \
                 HTTPS_CERT and HTTPS_CERT_KEY, or neither"
                    .to_string(),
            )),
            (true, false) => Err(TlsError(
                "httpsCertKey is set but httpsCert is not: configure both \
                 HTTPS_CERT and HTTPS_CERT_KEY, or neither"
                    .to_string(),
            )),
            (false, false) => {
                let rustls_config = load_rustls_config(&cert, &key).await?;
                Ok(Some(TlsSettings { rustls_config }))
            }
        }
    }

    /// Serves `app` over TLS on `addr` until the server stops
    /// or fails.
    pub async fn serve(self, addr: SocketAddr, app: Router) -> std::io::Result<()> {
        axum_server::bind_rustls(addr, self.rustls_config)
            .serve(app.into_make_service())
            .await
    }
}

/// Loads the PEM pair and builds the rustls server
/// configuration. The crypto provider is pinned explicitly
/// (`ring`, the provider lettre already depends on): the
/// dependency graph compiles in more than one provider, and
/// rustls refuses to pick a process default in that case, so
/// a from-PEM shortcut would panic on the success path.
/// Every failure names the file or the pairing at fault.
async fn load_rustls_config(cert_path: &str, key_path: &str) -> Result<RustlsConfig, TlsError> {
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use std::sync::Arc;

    let cert_pem = tokio::fs::read(cert_path).await.map_err(|error| {
        TlsError(format!(
            "cannot read the HTTPS certificate file (httpsCert={cert_path}): {error}"
        ))
    })?;
    let key_pem = tokio::fs::read(key_path).await.map_err(|error| {
        TlsError(format!(
            "cannot read the HTTPS private key file (httpsCertKey={key_path}): {error}"
        ))
    })?;
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&cert_pem)
        .collect::<Result<_, _>>()
        .map_err(|error| {
            TlsError(format!(
                "cannot parse the HTTPS certificate file (httpsCert={cert_path}): {error}"
            ))
        })?;
    if certs.is_empty() {
        return Err(TlsError(format!(
            "no certificate found in the HTTPS certificate file (httpsCert={cert_path})"
        )));
    }
    let key = PrivateKeyDer::from_pem_slice(&key_pem).map_err(|error| {
        TlsError(format!(
            "cannot parse the HTTPS private key file (httpsCertKey={key_path}): {error}"
        ))
    })?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let server_config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|error| TlsError(format!("cannot build the HTTPS configuration: {error}")))?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|error| {
            TlsError(format!(
                "the HTTPS certificate and key do not pair up \
                 (httpsCert={cert_path}, httpsCertKey={key_path}): {error}"
            ))
        })?;
    Ok(RustlsConfig::from_config(Arc::new(server_config)))
}

/// The HTTP listener's router while `shouldRedirectHttps`
/// holds: every request redirects to HTTPS, except the
/// ACME-challenge prefix the fork exempts (nothing in this
/// backend serves it, so it answers 404 — as the application
/// itself would).
pub fn redirect_router(redirect_https_port: u16) -> Router {
    Router::new().fallback(move |uri: Uri, headers: HeaderMap| async move {
        redirect_response(&uri, &headers, redirect_https_port)
    })
}

/// Builds one redirect response, per the fork's middleware:
/// `307 https://<hostname>:<redirectHttpsPort><url>`, where
/// the hostname is the request's `Host` without its port.
fn redirect_response(uri: &Uri, headers: &HeaderMap, redirect_https_port: u16) -> Response {
    if uri.path().starts_with("/.well-known/acme-challenge") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(host_without_port)
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| "localhost".to_string());
    let path_and_query = uri
        .path_and_query()
        .map(|part| part.as_str())
        .unwrap_or("/");
    let location = format!("https://{host}:{redirect_https_port}{path_and_query}");
    (
        StatusCode::TEMPORARY_REDIRECT,
        [(header::LOCATION, location)],
    )
        .into_response()
}

/// Strips the port from a `Host` header value, bracketed
/// IPv6 literals included.
fn host_without_port(host: &str) -> String {
    if let Some(rest) = host.strip_prefix('[') {
        // `[::1]:3000` → `::1` (the redirect target re-brackets
        // nothing; hostnames are the realistic input here, and
        // the fork's `req.hostname` behaves the same way).
        return rest.split(']').next().unwrap_or(rest).to_string();
    }
    match host.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) => name.to_string(),
        _ => host.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use std::collections::HashMap;

    const CERT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls/cert.pem");
    const KEY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tls/key.pem");

    fn config_with(pairs: &[(&str, &str)]) -> Config {
        let env: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_sources(None, &env)
    }

    #[tokio::test]
    async fn unconfigured_tls_is_disabled() {
        let config = config_with(&[]);
        assert!(TlsSettings::resolve(&config).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn one_sided_tls_configuration_is_an_error() {
        let config = config_with(&[("HTTPS_CERT", CERT)]);
        let error = TlsSettings::resolve(&config).await.unwrap_err();
        assert!(error.to_string().contains("httpsCertKey"), "{error}");

        let config = config_with(&[("HTTPS_CERT_KEY", KEY)]);
        let error = TlsSettings::resolve(&config).await.unwrap_err();
        assert!(error.to_string().contains("httpsCert"), "{error}");
    }

    #[tokio::test]
    async fn unreadable_certificate_fails_with_the_file_named() {
        let config = config_with(&[
            ("HTTPS_CERT", "/nonexistent/certificate.pem"),
            ("HTTPS_CERT_KEY", KEY),
        ]);
        let error = TlsSettings::resolve(&config).await.unwrap_err();
        assert!(
            error.to_string().contains("/nonexistent/certificate.pem"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn mismatched_key_fails_to_load() {
        // The certificate as its own "key" parses as PEM but
        // is not a private key: loading must fail, not serve.
        let config = config_with(&[("HTTPS_CERT", CERT), ("HTTPS_CERT_KEY", CERT)]);
        assert!(TlsSettings::resolve(&config).await.is_err());
    }

    #[tokio::test]
    async fn fixture_pair_loads() {
        let config = config_with(&[("HTTPS_CERT", CERT), ("HTTPS_CERT_KEY", KEY)]);
        assert!(TlsSettings::resolve(&config).await.unwrap().is_some());
    }

    fn headers_with_host(host: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, host.parse().unwrap());
        headers
    }

    #[test]
    fn redirect_targets_https_with_the_host_and_full_url() {
        let uri: Uri = "/api/devices?org=1".parse().unwrap();
        let response = redirect_response(&uri, &headers_with_host("manage.example:3000"), 3443);
        assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(
            response.headers().get(header::LOCATION).unwrap(),
            "https://manage.example:3443/api/devices?org=1"
        );
    }

    #[test]
    fn redirect_exempts_the_acme_challenge_prefix() {
        let uri: Uri = "/.well-known/acme-challenge/token".parse().unwrap();
        let response = redirect_response(&uri, &headers_with_host("manage.example"), 3443);
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn host_without_port_handles_common_forms() {
        assert_eq!(host_without_port("example.com"), "example.com");
        assert_eq!(host_without_port("example.com:3000"), "example.com");
        assert_eq!(host_without_port("127.0.0.1:3000"), "127.0.0.1");
        assert_eq!(host_without_port("[::1]:3000"), "::1");
    }
}
