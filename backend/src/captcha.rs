// SPDX-License-Identifier: Apache-2.0
//! Cloudflare Turnstile verification, mirroring the aikonlee
//! fork: when the effective policy enforces a captcha, login and
//! registration must carry a token that verifies against
//! Cloudflare's siteverify endpoint with the configured
//! `captchaKey`. Enforcement without a configured key fails closed
//! (the fork's measured behaviour: every attempt is rejected with
//! `Wrong Captcha`).

use crate::config::Config;

/// Outcome of a captcha check.
#[derive(Debug, PartialEq, Eq)]
pub enum CaptchaOutcome {
    /// The request may proceed.
    Ok,
    /// The request must be rejected with 401 `Wrong Captcha`.
    WrongCaptcha,
}

/// Checks the token from a login/registration request body
/// (`captcha` field) against the configured policy.
pub async fn verify_captcha(config: &Config, token: Option<&str>) -> CaptchaOutcome {
    if !config.captcha_enforced() {
        return CaptchaOutcome::Ok;
    }
    let secret = config.captcha_key();
    let Some(token) = token.filter(|t| !t.is_empty()) else {
        return CaptchaOutcome::WrongCaptcha;
    };
    if secret.is_empty() {
        // Fail closed, like the fork with an unconfigured secret.
        return CaptchaOutcome::WrongCaptcha;
    }
    let client = reqwest::Client::new();
    let response = client
        .post("https://challenges.cloudflare.com/turnstile/v0/siteverify")
        .form(&[("secret", secret.as_str()), ("response", token)])
        .send()
        .await;
    match response {
        Ok(resp) => {
            let body: serde_json::Value = resp.json().await.unwrap_or(serde_json::Value::Null);
            if body.get("success").and_then(serde_json::Value::as_bool) == Some(true) {
                CaptchaOutcome::Ok
            } else {
                CaptchaOutcome::WrongCaptcha
            }
        }
        Err(_) => CaptchaOutcome::WrongCaptcha,
    }
}
