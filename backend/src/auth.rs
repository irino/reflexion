// SPDX-License-Identifier: Apache-2.0
//! Password hashing and JWT issuance/verification, mirroring the
//! Node backends so stored credentials and tokens stay compatible.
//!
//! Passwords: the Node backends use passport-local-mongoose, which
//! stores a PBKDF2-HMAC-SHA256 `hash` and `salt` (hex) on the user
//! document with 25,000 iterations and a 512-byte derived key. The
//! same parameters are used here, so a migrated user base keeps
//! working.
//!
//! Tokens: HS256 JWTs signed with `userTokenSecretKey`. The refresh
//! token (claims `_id`, `username`, `admin`) is what login returns
//! in the `Refresh-JWT` header and what the API accepts as a Bearer
//! token — the measured behaviour of both Node backends. Access
//! tokens additionally carry `org`, `orgName`, `account`,
//! `accountName`, `perms` and `mfaVerified`.

use hmac::Hmac;
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use pbkdf2::pbkdf2;
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::Sha256;

/// passport-local-mongoose parameters (v8 defaults).
const PBKDF2_ITERATIONS: u32 = 25_000;
const PBKDF2_KEY_LEN: usize = 512;
const SALT_LEN: usize = 32;

/// Generates a Mongo-ObjectId-shaped identifier (24 hex chars).
pub fn new_id() -> String {
    let bytes: [u8; 12] = rand::thread_rng().gen();
    hex(&bytes)
}

/// Generates a verification token like the ones in the Node
/// backends' account-verification links (30 alphanumeric chars).
pub fn new_verification_token() -> String {
    rand::thread_rng()
        .sample_iter(rand::distributions::Alphanumeric)
        .take(30)
        .map(char::from)
        .collect()
}

/// Hashes a password with a fresh salt; returns `(hash, salt)` as
/// hex, the passport-local-mongoose storage form.
pub fn hash_password(password: &str) -> (String, String) {
    let salt: Vec<u8> = rand::thread_rng()
        .sample_iter(rand::distributions::Standard)
        .take(SALT_LEN)
        .collect();
    let hash = derive(password, &salt);
    (hex(&hash), hex(&salt))
}

/// Verifies a password against a stored `(hash, salt)` hex pair.
pub fn verify_password(password: &str, hash_hex: &str, salt_hex: &str) -> bool {
    let (Ok(salt), Ok(expected)) = (unhex(salt_hex), unhex(hash_hex)) else {
        return false;
    };
    let derived = derive(password, &salt);
    // Constant-time comparison over the full derived key.
    derived.len() == expected.len()
        && derived
            .iter()
            .zip(expected.iter())
            .fold(0_u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

fn derive(password: &str, salt: &[u8]) -> Vec<u8> {
    let mut key = vec![0_u8; PBKDF2_KEY_LEN];
    let _ = pbkdf2::<Hmac<Sha256>>(password.as_bytes(), salt, PBKDF2_ITERATIONS, &mut key);
    key
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, ()> {
    if !text.len().is_multiple_of(2) {
        return Err(());
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| ()))
        .collect()
}

/// JWT claims, mirroring the Node backends' token payloads.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    /// User id (`_id` in the Node tokens).
    #[serde(rename = "_id")]
    pub user_id: String,
    /// Login name.
    pub username: String,
    /// Whether the user is a platform admin.
    #[serde(default)]
    pub admin: bool,
    /// Default organization id (access tokens only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
    /// Default organization name (access tokens only).
    #[serde(rename = "orgName", default, skip_serializing_if = "Option::is_none")]
    pub org_name: Option<String>,
    /// Default account id (access tokens only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Default account name (access tokens only).
    #[serde(
        rename = "accountName",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub account_name: Option<String>,
    /// Permission map (access tokens only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perms: Option<serde_json::Value>,
    /// Whether MFA was verified for this session (access tokens).
    #[serde(
        rename = "mfaVerified",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub mfa_verified: Option<bool>,
    /// Expiry (seconds since epoch), set by the issuer.
    pub exp: u64,
}

/// Issues the refresh token returned in the `Refresh-JWT` header.
pub fn issue_refresh_token(
    secret: &str,
    user_id: &str,
    username: &str,
    admin: bool,
    ttl_secs: u64,
) -> Result<String, jsonwebtoken::errors::Error> {
    let claims = Claims {
        user_id: user_id.to_string(),
        username: username.to_string(),
        admin,
        org: None,
        org_name: None,
        account: None,
        account_name: None,
        perms: None,
        mfa_verified: None,
        exp: now_secs() + ttl_secs,
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
}

/// Issues an access token carrying the default organization and
/// account, as returned in the `Refresh-JWT` header by organization
/// creation/selection and account selection on the Node backends.
#[allow(clippy::too_many_arguments)]
pub fn issue_access_token(
    secret: &str,
    user_id: &str,
    username: &str,
    admin: bool,
    org: Option<String>,
    org_name: Option<String>,
    account: Option<String>,
    account_name: Option<String>,
    ttl_secs: u64,
) -> Result<String, jsonwebtoken::errors::Error> {
    let claims = Claims {
        user_id: user_id.to_string(),
        username: username.to_string(),
        admin,
        org,
        org_name,
        account,
        account_name,
        perms: None,
        mfa_verified: Some(false),
        exp: now_secs() + ttl_secs,
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
}

/// Verifies a Bearer token and returns its claims.
pub fn verify_token(secret: &str, token: &str) -> Result<Claims, jsonwebtoken::errors::Error> {
    let data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )?;
    Ok(data.claims)
}

/// Verifies a Bearer token against the current secret, falling
/// back to the previous secret while a rotation is in flight
/// (OP-06): tokens signed before the rotation keep verifying
/// until they expire, while issuance always signs with the
/// current secret. When both fail, the current secret's error
/// is the one returned.
pub fn verify_token_with_previous(
    secret: &str,
    previous: Option<&str>,
    token: &str,
) -> Result<Claims, jsonwebtoken::errors::Error> {
    match verify_token(secret, token) {
        Ok(claims) => Ok(claims),
        Err(error) => match previous {
            Some(previous) => verify_token(previous, token).map_err(|_| error),
            None => Err(error),
        },
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Signs an arbitrary JSON claims object as a device-channel JWT
/// (registration tokens and per-device tokens share the
/// device-token secret in the Node backends).
pub fn sign_device_claims(
    secret: &str,
    claims: &serde_json::Value,
) -> Result<String, jsonwebtoken::errors::Error> {
    encode(
        &Header::default(),
        claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
}

/// Verifies a device-channel JWT against the current secret,
/// falling back to the previous secret while a rotation is in
/// flight (OP-06) — registration tokens issued before the
/// rotation keep verifying until they are reissued or the
/// previous slot is dropped. Signing always uses the current
/// secret.
pub fn verify_device_claims_with_previous(
    secret: &str,
    previous: Option<&str>,
    token: &str,
) -> Result<serde_json::Value, jsonwebtoken::errors::Error> {
    match verify_device_claims(secret, token) {
        Ok(claims) => Ok(claims),
        Err(error) => match previous {
            Some(previous) => verify_device_claims(previous, token).map_err(|_| error),
            None => Err(error),
        },
    }
}

/// Verifies a device-channel JWT and returns its claims object.
pub fn verify_device_claims(
    secret: &str,
    token: &str,
) -> Result<serde_json::Value, jsonwebtoken::errors::Error> {
    let mut validation = Validation::default();
    validation.required_spec_claims.clear();
    validation.validate_exp = false;
    let data = decode::<serde_json::Value>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )?;
    Ok(data.claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_roundtrip() {
        let (hash, salt) = hash_password("correct horse battery staple");
        assert!(verify_password(
            "correct horse battery staple",
            &hash,
            &salt
        ));
        assert!(!verify_password("wrong", &hash, &salt));
        assert_eq!(salt.len(), SALT_LEN * 2);
        assert_eq!(hash.len(), PBKDF2_KEY_LEN * 2);
    }

    #[test]
    fn ids_and_tokens_have_the_node_shapes() {
        assert_eq!(new_id().len(), 24);
        assert!(new_id().chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(new_verification_token().len(), 30);
    }

    #[test]
    fn rotation_verifies_previous_and_signs_current() {
        // A token signed with the outgoing secret verifies while
        // the previous slot carries it, and stops verifying once
        // the slot is dropped.
        let old_token =
            issue_refresh_token("old-secret", "abc", "a@example.com", false, 600).unwrap();
        let claims =
            verify_token_with_previous("new-secret", Some("old-secret"), &old_token).unwrap();
        assert_eq!(claims.user_id, "abc");
        assert!(verify_token_with_previous("new-secret", None, &old_token).is_err());
        assert!(verify_token_with_previous("new-secret", Some("other"), &old_token).is_err());

        // New issuance uses the current secret only.
        let new_token =
            issue_refresh_token("new-secret", "abc", "a@example.com", false, 600).unwrap();
        assert!(verify_token("new-secret", &new_token).is_ok());
        assert!(verify_token("old-secret", &new_token).is_err());

        // The device family rotates the same way.
        let claims = serde_json::json!({"org": "o1", "account": "a1", "server": "https://h:3443"});
        let old_device = sign_device_claims("old-device", &claims).unwrap();
        assert!(
            verify_device_claims_with_previous("new-device", Some("old-device"), &old_device)
                .is_ok()
        );
        assert!(verify_device_claims_with_previous("new-device", None, &old_device).is_err());
        let new_device = sign_device_claims("new-device", &claims).unwrap();
        assert!(verify_device_claims("new-device", &new_device).is_ok());
        assert!(verify_device_claims("old-device", &new_device).is_err());
    }

    #[test]
    fn refresh_token_roundtrip() {
        let token = issue_refresh_token("secret", "abc", "a@example.com", false, 600).unwrap();
        let claims = verify_token("secret", &token).unwrap();
        assert_eq!(claims.user_id, "abc");
        assert_eq!(claims.username, "a@example.com");
        assert!(verify_token("other-secret", &token).is_err());
    }
}
