// SPDX-License-Identifier: Apache-2.0
//! Production token-secret provisioning (OP-06): fail-closed
//! startup, first-boot generation with persistence, and the
//! previous-key slots rotation verifies against.
//!
//! The configuration loader (`config.rs`) stays a faithful
//! `configs.js` twin, placeholder defaults included. This module
//! is the hardening pass the binary runs before serving:
//!
//! - A secret the operator set explicitly (environment or JSON
//!   overlay) to the development placeholder
//!   ([`PLACEHOLDER_SECRET`]) refuses startup, naming the
//!   variable and the remedy — never the value. The only bypass
//!   is the explicit development flag
//!   (`ALLOW_DEVELOPMENT_SECRETS=true`); the `NODE_ENV` profile
//!   cannot carry that meaning because it defaults to
//!   `development`.
//! - A secret that is unset (or set empty) is generated from the
//!   OS RNG on first boot — 32 bytes, hex-encoded — and persisted
//!   to the secrets file (mode 0600), so tokens survive restarts.
//!   Later boots load it back. The file is only touched when a
//!   secret actually needs it: an install that provides both
//!   secrets through the environment (the management-Ansible
//!   route) never reads or creates it.
//! - Precedence, highest first: environment, JSON overlay,
//!   generated-secrets file, and (development flag only) the
//!   placeholder. Environment therefore always wins over the
//!   file, as the Ansible route requires.
//! - Rotation: `USER_SECRET_KEY_PREVIOUS` /
//!   `DEVICE_SECRET_KEY_PREVIOUS` carry the outgoing secret;
//!   verification accepts current or previous, signing always
//!   uses current (see `auth::verify_token_with_previous` and
//!   `auth::verify_device_claims_with_previous`). A placeholder
//!   in a previous slot refuses startup too — it would keep
//!   tokens signed with the public default verifiable.
//!
//! Secrets are never logged: the notes returned for the operator
//! name files and variables only.

use crate::config::Config;
use rand::RngCore;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// The Node backends' built-in default for both token secrets.
/// Public knowledge, so serving with it outside explicit
/// development mode is a startup refusal.
pub const PLACEHOLDER_SECRET: &str = "CHANGE_ME_IN_PRODUCTION";

/// File name of the generated-secrets file when its directory is
/// derived (next to the SQLite database, else the working
/// directory).
const SECRETS_FILE_NAME: &str = "reflexion-secrets.json";

/// One token-secret family: its config keys and the environment
/// names error messages cite.
struct SecretSpec {
    key: &'static str,
    env_name: &'static str,
    previous_key: &'static str,
    previous_env_name: &'static str,
    label: &'static str,
}

const SPECS: &[SecretSpec] = &[
    SecretSpec {
        key: "userTokenSecretKey",
        env_name: "USER_SECRET_KEY",
        previous_key: "userTokenSecretKeyPrevious",
        previous_env_name: "USER_SECRET_KEY_PREVIOUS",
        label: "user token",
    },
    SecretSpec {
        key: "deviceTokenSecretKey",
        env_name: "DEVICE_SECRET_KEY",
        previous_key: "deviceTokenSecretKeyPrevious",
        previous_env_name: "DEVICE_SECRET_KEY_PREVIOUS",
        label: "device token",
    },
];

/// What startup decided for one secret.
enum Decision {
    /// Operator-provided real value; nothing to do.
    Provided,
    /// Development flag set and the placeholder stands.
    DevelopmentPlaceholder,
    /// Unset: load from (or generate into) the secrets file.
    FromFile,
}

/// Resolves both token secrets in `config` for serving, per the
/// module contract. Returns operator notes (files and variable
/// names only, never values) for the caller to print; an `Err`
/// message is the startup refusal.
pub fn resolve(config: &mut Config) -> Result<Vec<String>, String> {
    let development = config.allow_development_secrets();
    let mut notes = Vec::new();
    let mut refusals = Vec::new();
    let mut decisions = Vec::new();

    for spec in SPECS {
        // The previous (rotation) slot first: a placeholder there
        // is as dangerous as one in the current slot.
        let previous = config.get_string(spec.previous_key).unwrap_or_default();
        if previous == PLACEHOLDER_SECRET && !development {
            refusals.push(format!(
                "{} is set to the development placeholder; a previous-key \
                 slot must carry the real outgoing secret or be unset",
                spec.previous_env_name
            ));
        }

        let value = config.get_string(spec.key).unwrap_or_default();
        let explicit = config.was_explicit(spec.key);
        let decision = if value == PLACEHOLDER_SECRET && explicit && !development {
            refusals.push(format!(
                "{} is set to the development placeholder; set it to a real \
                 random value, unset it to have one generated and persisted, \
                 or set ALLOW_DEVELOPMENT_SECRETS=true for local development only",
                spec.env_name
            ));
            Decision::Provided
        } else if value.is_empty() || (value == PLACEHOLDER_SECRET && !explicit) {
            if development {
                Decision::DevelopmentPlaceholder
            } else {
                Decision::FromFile
            }
        } else if value == PLACEHOLDER_SECRET {
            // Explicit placeholder under the development flag.
            Decision::DevelopmentPlaceholder
        } else {
            Decision::Provided
        };
        decisions.push(decision);
    }
    if !refusals.is_empty() {
        return Err(format!(
            "refusing to start with placeholder token secret(s): {}",
            refusals.join("; ")
        ));
    }

    for (spec, decision) in SPECS.iter().zip(&decisions) {
        if matches!(decision, Decision::DevelopmentPlaceholder) {
            config.set_string(spec.key, PLACEHOLDER_SECRET.to_string());
            notes.push(format!(
                "warning: the {} secret is the development placeholder \
                 (ALLOW_DEVELOPMENT_SECRETS is set); never run this way \
                 beyond local development",
                spec.label
            ));
        }
    }

    let needed: Vec<&SecretSpec> = SPECS
        .iter()
        .zip(&decisions)
        .filter(|(_, decision)| matches!(decision, Decision::FromFile))
        .map(|(spec, _)| spec)
        .collect();
    if !needed.is_empty() {
        resolve_from_file(config, &needed, &mut notes)?;
    }
    Ok(notes)
}

/// Loads (generating and persisting what is missing) the secrets
/// in `needed` from the secrets file.
fn resolve_from_file(
    config: &mut Config,
    needed: &[&SecretSpec],
    notes: &mut Vec<String>,
) -> Result<(), String> {
    let path = secrets_path(config);
    let mut document = match read_secrets_file(&path)? {
        Some(document) => document,
        None => Map::new(),
    };
    let mut generated = Vec::new();
    for spec in needed {
        match document.get(spec.key) {
            Some(Value::String(value)) if !value.is_empty() && value != PLACEHOLDER_SECRET => {
                config.set_string(spec.key, value.clone());
            }
            Some(_) => {
                return Err(format!(
                    "the {} entry in the secrets file {} is empty, the \
                     development placeholder, or not a string; fix or remove \
                     that entry (removing it generates a fresh secret on the \
                     next start, invalidating tokens signed with the old one)",
                    spec.key,
                    path.display()
                ));
            }
            None => {
                let secret = generate_secret();
                document.insert(spec.key.to_string(), Value::from(secret.clone()));
                config.set_string(spec.key, secret);
                generated.push(spec.label);
            }
        }
    }
    if !generated.is_empty() {
        write_secrets_file(&path, &document)?;
        notes.push(format!(
            "generated the {} secret(s) and persisted them to {} (mode 0600); \
             back that file up with the database — losing it invalidates \
             every token signed with the generated secret(s)",
            generated.join(" and "),
            path.display()
        ));
    } else {
        notes.push(format!(
            "loaded the generated token secret(s) from {}",
            path.display()
        ));
    }
    Ok(())
}

/// The secrets-file path: `REFLEXION_SECRETS_FILE` /
/// `secretsFile` when set, else `reflexion-secrets.json` next to
/// the SQLite database file, else in the working directory
/// (PostgreSQL and in-memory forms have no database file to sit
/// next to).
fn secrets_path(config: &Config) -> PathBuf {
    let configured = config.secrets_file();
    if !configured.is_empty() {
        return PathBuf::from(configured);
    }
    if let Some(database) = sqlite_file_path(&config.database_url()) {
        if let Some(parent) = database.parent() {
            if !parent.as_os_str().is_empty() {
                return parent.join(SECRETS_FILE_NAME);
            }
        }
    }
    PathBuf::from(SECRETS_FILE_NAME)
}

/// The filesystem path of a `sqlite:` database URL, or `None`
/// for other stores and the in-memory form. Handles the shapes
/// in use: `sqlite://reflexion.db` (relative),
/// `sqlite:///var/lib/reflexion/reflexion.db` (absolute),
/// `sqlite:file.db`, `sqlite::memory:`.
fn sqlite_file_path(database_url: &str) -> Option<PathBuf> {
    let rest = database_url.strip_prefix("sqlite:")?;
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let rest = rest.split('?').next().unwrap_or(rest);
    if rest.is_empty() || rest == ":memory:" {
        return None;
    }
    Some(PathBuf::from(rest))
}

/// Reads and parses the secrets file; `Ok(None)` when it does not
/// exist yet. A file other users can read is refused rather than
/// silently tightened: the secret may already have been exposed,
/// and the operator — not the daemon — decides between chmod
/// and rotation.
fn read_secrets_file(path: &Path) -> Result<Option<Map<String, Value>>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!(
                "cannot read the secrets file {}: {error}",
                path.display()
            ));
        }
    };
    check_permissions(path)?;
    let parsed: Value = serde_json::from_str(&text).map_err(|error| {
        format!(
            "the secrets file {} is not valid JSON ({error}); refusing to \
             overwrite it — fix it, or move it aside to generate fresh secrets",
            path.display()
        )
    })?;
    match parsed {
        Value::Object(document) => Ok(Some(document)),
        _ => Err(format!(
            "the secrets file {} does not contain a JSON object; refusing \
             to overwrite it — fix it, or move it aside to generate fresh secrets",
            path.display()
        )),
    }
}

/// Refuses a secrets file readable or writable by group/other.
#[cfg(unix)]
fn check_permissions(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path)
        .map_err(|error| format!("cannot stat the secrets file {}: {error}", path.display()))?
        .permissions()
        .mode();
    if mode & 0o077 != 0 {
        return Err(format!(
            "the secrets file {} has mode {:04o}; it must be 0600 (readable \
             only by the backend user). chmod 600 it and restart — and \
             consider rotating the secret(s) in it, since they may have \
             been exposed while it was readable",
            path.display(),
            mode & 0o7777
        ));
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_permissions(_path: &Path) -> Result<(), String> {
    Ok(())
}

/// Persists the secrets document with mode 0600. A new file is
/// created exclusively (`create_new`), so two first boots racing
/// cannot silently overwrite each other's secret — the loser
/// gets `AlreadyExists` and the caller fails startup, after
/// which a restart loads the winner's file. Updating an
/// existing file goes through a same-directory temporary file
/// and rename, preserving entries this version does not know.
fn write_secrets_file(path: &Path, document: &Map<String, Value>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            create_private_dir(parent)?;
        }
    }
    let text = serde_json::to_string_pretty(&Value::Object(document.clone()))
        .map_err(|error| format!("cannot serialise the secrets file: {error}"))?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut file) => {
            use std::io::Write;
            file.write_all(text.as_bytes())
                .and_then(|()| file.write_all(b"\n"))
                .and_then(|()| file.sync_all())
                .map_err(|error| {
                    format!("cannot write the secrets file {}: {error}", path.display())
                })
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            // The file exists and a field was missing: rewrite it
            // atomically via a temporary sibling.
            let temp = path.with_extension(format!("json.tmp-{}", std::process::id()));
            let mut temp_options = std::fs::OpenOptions::new();
            temp_options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                temp_options.mode(0o600);
            }
            let write_temp = (|| -> std::io::Result<()> {
                use std::io::Write;
                let mut file = temp_options.open(&temp)?;
                file.write_all(text.as_bytes())?;
                file.write_all(b"\n")?;
                file.sync_all()
            })();
            if let Err(error) = write_temp {
                let _ = std::fs::remove_file(&temp);
                return Err(format!(
                    "cannot write the secrets file {}: {error}",
                    path.display()
                ));
            }
            std::fs::rename(&temp, path).map_err(|error| {
                let _ = std::fs::remove_file(&temp);
                format!(
                    "cannot replace the secrets file {}: {error}",
                    path.display()
                )
            })
        }
        Err(error) => Err(format!(
            "cannot create the secrets file {}: {error}",
            path.display()
        )),
    }
}

/// Creates a directory (and parents) for the secrets file; the
/// leaf is mode 0700 on Unix so a generated secret never sits in
/// a world-readable directory the backend itself created.
fn create_private_dir(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
            .map_err(|error| {
                format!(
                    "cannot create the secrets directory {}: {error}",
                    path.display()
                )
            })
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(path).map_err(|error| {
            format!(
                "cannot create the secrets directory {}: {error}",
                path.display()
            )
        })
    }
}

/// A fresh secret: 32 bytes from the OS RNG, hex-encoded (64
/// chars). HS256 keys want at least the hash length; 256 bits
/// of entropy is the whole point of generating instead of
/// asking the operator to invent one.
fn generate_secret() -> String {
    let mut bytes = [0_u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(env: &[(&str, &str)]) -> Config {
        let env: HashMap<String, String> = env
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        Config::from_sources(None, &env)
    }

    #[test]
    fn explicit_placeholder_refuses_for_both_secrets() {
        for (env_name, other) in [
            ("USER_SECRET_KEY", "DEVICE_SECRET_KEY"),
            ("DEVICE_SECRET_KEY", "USER_SECRET_KEY"),
        ] {
            let mut config = cfg(&[(env_name, PLACEHOLDER_SECRET), (other, "real-value")]);
            let error = resolve(&mut config).unwrap_err();
            assert!(error.contains(env_name), "{error}");
            assert!(error.contains("ALLOW_DEVELOPMENT_SECRETS"), "{error}");
        }
        // Both at once: the refusal names both variables.
        let mut config = cfg(&[
            ("USER_SECRET_KEY", PLACEHOLDER_SECRET),
            ("DEVICE_SECRET_KEY", PLACEHOLDER_SECRET),
        ]);
        let error = resolve(&mut config).unwrap_err();
        assert!(error.contains("USER_SECRET_KEY"), "{error}");
        assert!(error.contains("DEVICE_SECRET_KEY"), "{error}");
    }

    #[test]
    fn overlay_placeholder_refuses_too() {
        let file = serde_json::json!({"userTokenSecretKey": PLACEHOLDER_SECRET});
        let env: HashMap<String, String> = [("DEVICE_SECRET_KEY".into(), "real".into())]
            .into_iter()
            .collect();
        let mut config = Config::from_sources(Some(&file), &env);
        let error = resolve(&mut config).unwrap_err();
        assert!(error.contains("USER_SECRET_KEY"), "{error}");
    }

    #[test]
    fn placeholder_previous_slot_refuses() {
        let mut config = cfg(&[
            ("USER_SECRET_KEY", "current"),
            ("DEVICE_SECRET_KEY", "current"),
            ("USER_SECRET_KEY_PREVIOUS", PLACEHOLDER_SECRET),
        ]);
        let error = resolve(&mut config).unwrap_err();
        assert!(error.contains("USER_SECRET_KEY_PREVIOUS"), "{error}");
    }

    #[test]
    fn development_flag_bypasses_the_refusal() {
        let mut config = cfg(&[
            ("USER_SECRET_KEY", PLACEHOLDER_SECRET),
            ("ALLOW_DEVELOPMENT_SECRETS", "true"),
        ]);
        let notes = resolve(&mut config).unwrap();
        assert_eq!(config.user_token_secret(), PLACEHOLDER_SECRET);
        // The unset device secret also stands as the placeholder
        // under the flag — no file is generated in dev mode.
        assert_eq!(config.device_token_secret(), PLACEHOLDER_SECRET);
        assert_eq!(notes.len(), 2);
        assert!(notes.iter().all(|note| note.contains("warning")));
    }

    #[test]
    fn generation_persists_across_restarts_with_mode_0600() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secrets.json");
        let path_text = path.to_string_lossy().into_owned();

        let mut first = cfg(&[("REFLEXION_SECRETS_FILE", &path_text)]);
        let notes = resolve(&mut first).unwrap();
        let user = first.user_token_secret();
        let device = first.device_token_secret();
        assert_eq!(user.len(), 64);
        assert!(user.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert_ne!(user, device);
        assert!(notes.iter().any(|note| note.contains("generated")));
        // Notes never carry the values.
        assert!(notes.iter().all(|note| !note.contains(&user)));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        // A restart loads the same secrets back.
        let mut second = cfg(&[("REFLEXION_SECRETS_FILE", &path_text)]);
        let notes = resolve(&mut second).unwrap();
        assert_eq!(second.user_token_secret(), user);
        assert_eq!(second.device_token_secret(), device);
        assert!(notes.iter().any(|note| note.contains("loaded")));
    }

    #[test]
    fn environment_wins_over_the_file_and_file_is_untouched_when_both_provided() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secrets.json");
        let path_text = path.to_string_lossy().into_owned();

        // Both provided: the file is neither read nor created
        // (the management-Ansible route).
        let mut provided = cfg(&[
            ("REFLEXION_SECRETS_FILE", &path_text),
            ("USER_SECRET_KEY", "env-user"),
            ("DEVICE_SECRET_KEY", "env-device"),
        ]);
        resolve(&mut provided).unwrap();
        assert!(!path.exists());

        // One provided, one generated; then the provided one is
        // rotated through the environment while the file still
        // holds only the generated entry.
        let mut mixed = cfg(&[
            ("REFLEXION_SECRETS_FILE", &path_text),
            ("USER_SECRET_KEY", "env-user"),
        ]);
        resolve(&mut mixed).unwrap();
        assert_eq!(mixed.user_token_secret(), "env-user");
        let generated_device = mixed.device_token_secret();
        assert_ne!(generated_device, PLACEHOLDER_SECRET);

        let mut rotated = cfg(&[
            ("REFLEXION_SECRETS_FILE", &path_text),
            ("USER_SECRET_KEY", "env-user-2"),
            ("DEVICE_SECRET_KEY", "env-device-2"),
        ]);
        resolve(&mut rotated).unwrap();
        assert_eq!(rotated.user_token_secret(), "env-user-2");
        assert_eq!(rotated.device_token_secret(), "env-device-2");

        // Dropping the environment values falls back to the
        // persisted generated device secret, and generates the
        // user secret into the same file.
        let mut fallback = cfg(&[("REFLEXION_SECRETS_FILE", &path_text)]);
        resolve(&mut fallback).unwrap();
        assert_eq!(fallback.device_token_secret(), generated_device);
        assert_ne!(fallback.user_token_secret(), "env-user");
    }

    #[cfg(unix)]
    #[test]
    fn loose_permissions_refuse() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secrets.json");
        std::fs::write(&path, "{\"userTokenSecretKey\": \"x\"}").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let path_text = path.to_string_lossy().into_owned();
        let mut config = cfg(&[("REFLEXION_SECRETS_FILE", &path_text)]);
        let error = resolve(&mut config).unwrap_err();
        assert!(error.contains("0600"), "{error}");
        assert!(error.contains("chmod 600"), "{error}");
    }

    #[test]
    fn corrupt_or_placeholder_file_entries_refuse_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secrets.json");
        let path_text = path.to_string_lossy().into_owned();

        std::fs::write(&path, "not json").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let mut config = cfg(&[("REFLEXION_SECRETS_FILE", &path_text)]);
        assert!(resolve(&mut config).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json");

        std::fs::write(
            &path,
            format!("{{\"userTokenSecretKey\": \"{PLACEHOLDER_SECRET}\"}}"),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let mut config = cfg(&[("REFLEXION_SECRETS_FILE", &path_text)]);
        let error = resolve(&mut config).unwrap_err();
        assert!(error.contains("userTokenSecretKey"), "{error}");
    }

    #[test]
    fn default_path_sits_next_to_the_sqlite_database() {
        let config = cfg(&[("DATABASE_URL", "sqlite:///var/lib/reflexion/reflexion.db")]);
        assert_eq!(
            secrets_path(&config),
            PathBuf::from("/var/lib/reflexion/reflexion-secrets.json")
        );
        let config = cfg(&[("DATABASE_URL", "sqlite://data/reflexion.db")]);
        assert_eq!(
            secrets_path(&config),
            PathBuf::from("data/reflexion-secrets.json")
        );
        let config = cfg(&[("DATABASE_URL", "postgres://db/reflexion")]);
        assert_eq!(
            secrets_path(&config),
            PathBuf::from("reflexion-secrets.json")
        );
        let config = cfg(&[("DATABASE_URL", "sqlite::memory:")]);
        assert_eq!(
            secrets_path(&config),
            PathBuf::from("reflexion-secrets.json")
        );
    }
}
