// SPDX-License-Identifier: Apache-2.0
//! reflexion backend entry point: loads the configs.js-compatible
//! configuration, opens the store and serves the HTTP API — plus
//! the HTTPS API on the same application when a certificate is
//! configured (native TLS, as in the Node backends).

use reflexion_backend::app::{build_router, AppState};
use reflexion_backend::config::Config;
use reflexion_backend::store::Store;
use reflexion_backend::tls::{redirect_router, TlsSettings};
use std::net::SocketAddr;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // `--version` / `--help` answer before any configuration,
    // secret resolution or binding, so a packaged binary can be
    // identified (and smoke-tested) without side effects. The
    // version is the lockstep stack version (see
    // docs/compatibility.md, "Versioning").
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => {
            println!("reflexion-backend {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--help" | "-h") => {
            println!(
                "usage: reflexion-backend [--version | --help]\n\
                 \n\
                 With no argument the backend loads its configuration \
                 (REFLEXION_CONFIG overlay file plus environment \
                 overrides), opens the store and serves the HTTP API \
                 (and HTTPS when a certificate pair is configured). \
                 See docs/user-guide.md section 1.1."
            );
            return Ok(());
        }
        _ => {}
    }
    let mut config = Config::load();
    // Token secrets (OP-06) resolve before anything binds or
    // connects: an explicitly configured placeholder refuses
    // startup, an unset secret is generated and persisted, and
    // the previous-key slots rotation verifies against are
    // validated. Notes name files/variables only, never values.
    match reflexion_backend::secrets::resolve(&mut config) {
        Ok(notes) => {
            for note in notes {
                eprintln!("{note}");
            }
        }
        Err(error) => {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
    }
    if config.captcha_enforced() && config.captcha_key().is_empty() {
        eprintln!(
            "warning: captcha is enforced but captchaKey is empty; \
             login and registration will reject every attempt (fail-closed, \
             matching the aikonlee fork). Set CAPTCHA_KEY or CAPTCHA_ENFORCED=false."
        );
    }
    // Resolve the HTTPS setup before anything binds: a
    // configured-but-broken certificate fails startup here
    // with a clear error instead of silently serving HTTP
    // only (see tls::TlsSettings).
    let tls = match TlsSettings::resolve(&config).await {
        Ok(tls) => tls,
        Err(error) => {
            eprintln!("error: {error}");
            std::process::exit(1);
        }
    };
    let store = Store::connect(&config.database_url()).await?;
    store.init_schema().await?;
    store.init_resource_schema().await?;
    store.init_device_schema().await?;
    store.init_doc_schema().await?;
    let port = config.http_port();
    let redirect_https = config.should_redirect_https();
    let redirect_port = config.redirect_https_port();
    let https_port = config.https_port();
    let state = AppState::new(config, store);
    // The application catalogue feed (the fork's
    // check_applications periodic task): one poll now,
    // then hourly.
    reflexion_backend::applications::spawn_poller(state.clone());
    // IKEv2 certificate rotation (ED-02a.1, P6-13b):
    // hourly sweep, generation requested/queued when
    // a certificate is missing or inside the 30-day
    // rotation window.
    reflexion_backend::ikev2cert::spawn_rotation_poller(state.clone());
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    match tls {
        Some(tls) => {
            // The fork serves the same application on both
            // listeners; with shouldRedirectHttps the HTTP
            // listener only redirects (and the device channel
            // is WSS-only), without it both serve.
            let http_app = if redirect_https {
                redirect_router(redirect_port)
            } else {
                app.clone()
            };
            eprintln!(
                "reflexion backend listening on port {port} (HTTP) \
                 and port {https_port} (HTTPS)"
            );
            let https_addr = SocketAddr::from(([0, 0, 0, 0], https_port));
            tokio::select! {
                result = axum::serve(listener, http_app) => result?,
                result = tls.serve(https_addr, app) => result?,
            }
        }
        None => {
            eprintln!("reflexion backend listening on port {port}");
            eprintln!(
                "note: httpsCert/httpsCertKey are not configured, so the \
                 HTTPS listener is disabled and only plain HTTP is served; \
                 set HTTPS_CERT and HTTPS_CERT_KEY to enable TLS on \
                 httpsPort ({https_port})"
            );
            axum::serve(listener, app).await?;
        }
    }
    Ok(())
}
