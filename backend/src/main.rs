// SPDX-License-Identifier: Apache-2.0
//! reflexion backend entry point: loads the configs.js-compatible
//! configuration, opens the store and serves the HTTP API.

use reflexion_backend::app::{build_router, AppState};
use reflexion_backend::config::Config;
use reflexion_backend::store::Store;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::load();
    if config.captcha_enforced() && config.captcha_key().is_empty() {
        eprintln!(
            "warning: captcha is enforced but captchaKey is empty; \
             login and registration will reject every attempt (fail-closed, \
             matching the aikonlee fork). Set CAPTCHA_KEY or CAPTCHA_ENFORCED=false."
        );
    }
    let store = Store::connect(&config.database_url()).await?;
    store.init_schema().await?;
    store.init_resource_schema().await?;
    store.init_device_schema().await?;
    store.init_doc_schema().await?;
    let port = config.http_port();
    let state = AppState::new(config, store);
    let app = build_router(state);
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    eprintln!("reflexion backend listening on port {port}");
    axum::serve(listener, app).await?;
    Ok(())
}
