// SPDX-License-Identifier: AGPL-3.0-or-later
//! IKEv2 device-certificate provisioning (ED-02a.1,
//! P6-13b; maintainer decision 2026-12-21, option A:
//! original-faithful).
//!
//! The original flexiWAN shape, kept exactly: the
//! backend sends a `get-device-certificate` job
//! (`{days, type: "ikev2", new: true}`) and the agent
//! generates an RSA-4096 self-signed certificate on the
//! device itself (`CN=<machineId>`, 360 days by
//! default). There is no CA; trust is pinning of the
//! public certificate the backend redistributes to the
//! peers. The private key never leaves the device: it
//! is written `0600` under the agent state directory
//! (`ikev2/local_key_<machineId>.pem`, beside
//! `local_certificate_<machineId>.pem`, the original's
//! file-name rule) and mirrored into strongSwan's
//! private directory on kernel-family planes. Only the
//! public certificate PEM and its expiry return to the
//! backend. The key is never carried in a plan, never
//! logged, and never included in an error message:
//! generation failures name the step and the program,
//! not any key material (there is a redaction test).
//!
//! Generation uses the `openssl` command-line tool,
//! as the original agent does, rather than a Rust
//! crate. Rationale (recorded for the dependency
//! policy): RSA-4096 key generation plus X.509
//! self-signing in pure Rust would add a new crate
//! family (`rsa` + an X.509 builder and their DER
//! stack) to the agent for one job, and the `ring`
//! provider the TLS stack pins cannot generate RSA
//! keys at all; the `openssl` crate would instead
//! reintroduce the system-OpenSSL link dependency the
//! rustls posture deliberately avoids. The CLI is a
//! host package the Edge Ansible now installs on every
//! plane (the `openssl` package), the exact program
//! the original drives with the exact arguments, and
//! a missing program fails the job by name instead of
//! silently skipping provisioning. No new Cargo
//! dependency, so no `Cargo.lock` change.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The default certificate lifetime in days (the
/// original's `ikev2ExpireDays`).
pub const DEFAULT_DAYS: u64 = 360;

/// The result of one generation: the public
/// certificate and its expiry. The private key is
/// deliberately not part of this value, so no caller
/// can log or forward it by accident.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalCertificate {
    /// The public certificate, PEM form.
    pub certificate_pem: String,
    /// The certificate expiry, unix seconds (the
    /// backend stores it as `IKEv2.expireTime`).
    pub expire_time_unix: u64,
}

/// Where generation writes: the agent's IKEv2
/// directory (always) and, on kernel-family planes,
/// strongSwan's certificate/private directories.
#[derive(Debug, Clone)]
pub struct CertDirs {
    /// `<state>/ikev2` — `local_key_<id>.pem` (0600)
    /// and `local_certificate_<id>.pem` live here; the
    /// VPP local-key load names the key path.
    pub ikev2_dir: PathBuf,
    /// strongSwan's `x509` directory, when the plane
    /// negotiates through charon.
    pub swanctl_x509_dir: Option<PathBuf>,
    /// strongSwan's `private` directory, paired with
    /// the above.
    pub swanctl_private_dir: Option<PathBuf>,
}

/// The original's local file names for one device.
pub fn local_key_file_name(machine_id: &str) -> String {
    format!("local_key_{machine_id}.pem")
}

/// The original's local certificate file name.
pub fn local_certificate_file_name(machine_id: &str) -> String {
    format!("local_certificate_{machine_id}.pem")
}

/// A machine id is usable as a certificate CN and as
/// a file-name component only in a conservative
/// alphabet; anything else (a slash, whitespace, a
/// shell or DN metacharacter) is refused by name
/// rather than escaped into a different identity.
fn validate_machine_id(machine_id: &str) -> Result<(), String> {
    if machine_id.is_empty() || machine_id.len() > 64 {
        return Err(format!(
            "get-device-certificate: machine id `{machine_id}` is not a usable certificate CN (empty or over 64 characters)"
        ));
    }
    if !machine_id
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
    {
        return Err(format!(
            "get-device-certificate: machine id `{machine_id}` carries characters outside [A-Za-z0-9._-]; refusing to generate a certificate for it"
        ));
    }
    Ok(())
}

fn create_dir_mode(dir: &Path, mode: u32) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|err| {
        format!(
            "get-device-certificate: cannot create {}: {err}",
            dir.display()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(mode)).map_err(|err| {
            format!(
                "get-device-certificate: cannot set mode {mode:o} on {}: {err}",
                dir.display()
            )
        })?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}

/// Writes `bytes` to `path` staged through a
/// same-directory temporary, with exactly `mode`
/// permission bits, renamed into place. Used for the
/// strongSwan mirror copies; the key copy is 0600
/// from the moment the staged file exists.
fn staged_write_mode(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let staged = dir.join(format!(
        ".{}.tmp-{}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let write = |staged: &Path| -> Result<(), String> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(mode);
        }
        let mut file = options.open(staged).map_err(|err| {
            format!(
                "get-device-certificate: cannot create {}: {err}",
                staged.display()
            )
        })?;
        use std::io::Write;
        file.write_all(bytes).map_err(|err| {
            format!(
                "get-device-certificate: cannot write {}: {err}",
                staged.display()
            )
        })?;
        file.sync_all().map_err(|err| {
            format!(
                "get-device-certificate: cannot sync {}: {err}",
                staged.display()
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(mode))
                .map_err(|err| {
                    format!(
                        "get-device-certificate: cannot set mode {mode:o} on {}: {err}",
                        staged.display()
                    )
                })?;
        }
        Ok(())
    };
    if let Err(err) = write(&staged) {
        let _ = fs::remove_file(&staged);
        return Err(err);
    }
    fs::rename(&staged, path).map_err(|err| {
        let _ = fs::remove_file(&staged);
        format!(
            "get-device-certificate: cannot install {}: {err}",
            path.display()
        )
    })
}

/// Runs one openssl invocation. The error names the
/// step and carries openssl's stderr (capped); the
/// arguments never contain key material — the key is
/// written by openssl directly to its file — so
/// nothing secret can ride the message.
fn run_openssl(program: &str, step: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program).args(args).output().map_err(|err| {
        format!(
            "get-device-certificate: cannot run `{program}` for {step}: {err} \
             (the openssl package is a host dependency the Edge Ansible installs)"
        )
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr: String = stderr.trim().chars().take(400).collect();
        return Err(format!(
            "get-device-certificate: `{program}` failed at {step} ({}): {stderr}",
            output.status
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Parses `openssl x509 -enddate -noout` output
/// (`notAfter=Dec 21 06:00:00 2027 GMT`) to unix
/// seconds. A shape this cannot parse is an error,
/// never a guessed expiry: the backend's rotation
/// decision rides on this value.
pub fn parse_not_after(text: &str) -> Result<u64, String> {
    let err = || {
        format!(
            "get-device-certificate: cannot parse certificate expiry from openssl output `{}`",
            text.trim()
        )
    };
    let value = text
        .trim()
        .strip_prefix("notAfter=")
        .ok_or_else(err)?
        .trim();
    // `Dec 21 06:00:00 2027 GMT` — the day may be
    // space-padded, which split_whitespace absorbs.
    let fields: Vec<&str> = value.split_whitespace().collect();
    if fields.len() != 5 || fields[4] != "GMT" {
        return Err(err());
    }
    let month = match fields[0] {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return Err(err()),
    };
    let day: u64 = fields[1].parse().map_err(|_| err())?;
    let year: i64 = fields[3].parse().map_err(|_| err())?;
    let mut time = fields[2].split(':');
    let hour: u64 = time.next().and_then(|v| v.parse().ok()).ok_or_else(err)?;
    let minute: u64 = time.next().and_then(|v| v.parse().ok()).ok_or_else(err)?;
    let second: u64 = time.next().and_then(|v| v.parse().ok()).ok_or_else(err)?;
    if time.next().is_some() || day == 0 || day > 31 || hour > 23 || minute > 59 || second > 60 {
        return Err(err());
    }
    // Days from civil (Howard Hinnant's algorithm),
    // proleptic Gregorian, epoch 1970-01-01.
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((month + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    if days < 0 {
        return Err(err());
    }
    Ok(days as u64 * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Generates a fresh RSA-4096 self-signed certificate
/// for `machine_id` and installs the key/certificate
/// pair (the original's `get-device-certificate`
/// with `new: true`). Any previous pair is replaced
/// atomically per file; a failure before the rename
/// leaves the previous pair untouched. `program` is
/// the openssl executable (`openssl` in production;
/// tests point it at a stub or a missing path).
pub fn generate(
    dirs: &CertDirs,
    machine_id: &str,
    days: u64,
    program: &str,
) -> Result<LocalCertificate, String> {
    validate_machine_id(machine_id)?;
    if days == 0 || days > 3_650 {
        return Err(format!(
            "get-device-certificate: days {days} is outside 1..=3650"
        ));
    }
    create_dir_mode(&dirs.ikev2_dir, 0o700)?;
    let key_path = dirs.ikev2_dir.join(local_key_file_name(machine_id));
    let cert_path = dirs.ikev2_dir.join(local_certificate_file_name(machine_id));
    let staged_key = dirs
        .ikev2_dir
        .join(format!(".local_key.tmp-{}", std::process::id()));
    let staged_cert = dirs
        .ikev2_dir
        .join(format!(".local_certificate.tmp-{}", std::process::id()));
    let cleanup = |staged_key: &Path, staged_cert: &Path| {
        let _ = fs::remove_file(staged_key);
        let _ = fs::remove_file(staged_cert);
    };
    // Pre-create the staged key file 0600: openssl
    // truncates it in place, so the private key never
    // exists with looser bits, even briefly.
    if let Err(err) = staged_write_mode(&staged_key, b"", 0o600) {
        cleanup(&staged_key, &staged_cert);
        return Err(err);
    }
    let days_arg = days.to_string();
    let subject = format!("/CN={machine_id}");
    let staged_key_arg = staged_key.to_string_lossy().into_owned();
    let staged_cert_arg = staged_cert.to_string_lossy().into_owned();
    if let Err(err) = run_openssl(
        program,
        "key/certificate generation",
        &[
            "req",
            "-new",
            "-newkey",
            "rsa:4096",
            "-days",
            &days_arg,
            "-nodes",
            "-x509",
            "-subj",
            &subject,
            "-keyout",
            &staged_key_arg,
            "-out",
            &staged_cert_arg,
        ],
    ) {
        cleanup(&staged_key, &staged_cert);
        return Err(err);
    }
    let certificate_pem = match fs::read_to_string(&staged_cert) {
        Ok(pem) if pem.contains("-----BEGIN CERTIFICATE-----") => pem,
        Ok(_) => {
            cleanup(&staged_key, &staged_cert);
            return Err("get-device-certificate: openssl produced no certificate PEM".to_string());
        }
        Err(err) => {
            cleanup(&staged_key, &staged_cert);
            return Err(format!(
                "get-device-certificate: cannot read the generated certificate: {err}"
            ));
        }
    };
    let enddate = match run_openssl(
        program,
        "certificate expiry read",
        &["x509", "-enddate", "-noout", "-in", &staged_cert_arg],
    ) {
        Ok(text) => text,
        Err(err) => {
            cleanup(&staged_key, &staged_cert);
            return Err(err);
        }
    };
    let expire_time_unix = match parse_not_after(&enddate) {
        Ok(value) => value,
        Err(err) => {
            cleanup(&staged_key, &staged_cert);
            return Err(err);
        }
    };
    // Install: key first (0600 already), then the
    // certificate (0644 — it is public). Between the
    // two renames a crash leaves the new key beside
    // the old certificate; the next generation job
    // (the backend re-queues while the stored
    // certificate does not match) heals the pair, and
    // negotiation with a mismatched pair fails loudly
    // rather than silently.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&staged_key, fs::Permissions::from_mode(0o600));
        let _ = fs::set_permissions(&staged_cert, fs::Permissions::from_mode(0o644));
    }
    fs::rename(&staged_key, &key_path).map_err(|err| {
        cleanup(&staged_key, &staged_cert);
        format!(
            "get-device-certificate: cannot install {}: {err}",
            key_path.display()
        )
    })?;
    fs::rename(&staged_cert, &cert_path).map_err(|err| {
        format!(
            "get-device-certificate: cannot install {}: {err}",
            cert_path.display()
        )
    })?;
    // The strongSwan mirror (kernel-family planes):
    // charon loads the local certificate from its
    // x509 directory and the key from its private
    // directory (`swanctl --load-all` reads both).
    // The copies are staged writes with the same
    // modes; the key bytes pass through memory only
    // and are never logged.
    if let (Some(x509_dir), Some(private_dir)) = (&dirs.swanctl_x509_dir, &dirs.swanctl_private_dir)
    {
        create_dir_mode(x509_dir, 0o755)?;
        create_dir_mode(private_dir, 0o700)?;
        staged_write_mode(
            &x509_dir.join(local_certificate_file_name(machine_id)),
            certificate_pem.as_bytes(),
            0o644,
        )?;
        let key_bytes = fs::read(&key_path).map_err(|err| {
            format!(
                "get-device-certificate: cannot read the installed key for the strongSwan mirror: {err}"
            )
        })?;
        staged_write_mode(
            &private_dir.join(local_key_file_name(machine_id)),
            &key_bytes,
            0o600,
        )?;
    }
    Ok(LocalCertificate {
        certificate_pem,
        expire_time_unix,
    })
}

/// Reads the already-generated pair's public half
/// (`new: false`): the certificate PEM and expiry,
/// or `None` when no pair exists yet. The key file's
/// presence is required too — a certificate without
/// its key cannot negotiate, so reporting it would
/// strand the peers on a dead credential.
pub fn existing(
    dirs: &CertDirs,
    machine_id: &str,
    program: &str,
) -> Result<Option<LocalCertificate>, String> {
    validate_machine_id(machine_id)?;
    let cert_path = dirs.ikev2_dir.join(local_certificate_file_name(machine_id));
    let key_path = dirs.ikev2_dir.join(local_key_file_name(machine_id));
    if !cert_path.exists() || !key_path.exists() {
        return Ok(None);
    }
    let certificate_pem = fs::read_to_string(&cert_path).map_err(|err| {
        format!(
            "get-device-certificate: cannot read {}: {err}",
            cert_path.display()
        )
    })?;
    if !certificate_pem.contains("-----BEGIN CERTIFICATE-----") {
        return Err(format!(
            "get-device-certificate: {} carries no certificate PEM",
            cert_path.display()
        ));
    }
    let cert_arg = cert_path.to_string_lossy().into_owned();
    let enddate = run_openssl(
        program,
        "certificate expiry read",
        &["x509", "-enddate", "-noout", "-in", &cert_arg],
    )?;
    Ok(Some(LocalCertificate {
        certificate_pem,
        expire_time_unix: parse_not_after(&enddate)?,
    }))
}

/// Mirrors an already-generated pair from the IKEv2
/// directory into strongSwan's directories when the
/// mirror is missing or stale (the plane-switch
/// case: generation ran on a VPP plane, where no
/// mirror was written, and the device later applies
/// on a kernel-family plane). Returns whether a
/// mirror was (re)written. A missing source pair is
/// an error naming the generation job that must run
/// first — charon must not load a connection whose
/// local certificate does not exist.
pub fn mirror_to_swanctl(
    ikev2_dir: &Path,
    x509_dir: &Path,
    private_dir: &Path,
    machine_id: &str,
) -> Result<bool, String> {
    validate_machine_id(machine_id)?;
    let cert_src = ikev2_dir.join(local_certificate_file_name(machine_id));
    let key_src = ikev2_dir.join(local_key_file_name(machine_id));
    let cert_dst = x509_dir.join(local_certificate_file_name(machine_id));
    let key_dst = private_dir.join(local_key_file_name(machine_id));
    let cert_bytes = fs::read(&cert_src).map_err(|err| {
        format!(
            "ikev2 local certificate {} is missing ({err}); \
             a get-device-certificate job must run before a certificate tunnel applies",
            cert_src.display()
        )
    })?;
    let key_bytes = fs::read(&key_src).map_err(|err| {
        format!(
            "ikev2 local key {} is missing ({err}); \
             a get-device-certificate job must run before a certificate tunnel applies",
            key_src.display()
        )
    })?;
    if fs::read(&cert_dst).ok().as_deref() == Some(cert_bytes.as_slice())
        && fs::read(&key_dst).ok().as_deref() == Some(key_bytes.as_slice())
    {
        return Ok(false);
    }
    create_dir_mode(x509_dir, 0o755)?;
    create_dir_mode(private_dir, 0o700)?;
    staged_write_mode(&cert_dst, &cert_bytes, 0o644)?;
    staged_write_mode(&key_dst, &key_bytes, 0o600)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(root: &Path) -> CertDirs {
        CertDirs {
            ikev2_dir: root.join("ikev2"),
            swanctl_x509_dir: Some(root.join("x509")),
            swanctl_private_dir: Some(root.join("private")),
        }
    }

    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn generates_rsa4096_self_signed_and_mirrors_with_modes() {
        // The real openssl CLI, as production runs it:
        // RSA-4096 generation is the contract (the
        // original's `-newkey rsa:4096`), so the test
        // pays the keygen cost once and checks the
        // shape, the modes and the mirror.
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        let cert = generate(&dirs, "edge-a1", 360, "openssl").unwrap();
        assert!(cert.certificate_pem.contains("BEGIN CERTIFICATE"));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let expected = now + 360 * 86_400;
        assert!(
            cert.expire_time_unix.abs_diff(expected) < 3_600,
            "expiry {} vs expected ~{expected}",
            cert.expire_time_unix
        );
        let key = dirs.ikev2_dir.join("local_key_edge-a1.pem");
        let crt = dirs.ikev2_dir.join("local_certificate_edge-a1.pem");
        assert_eq!(fs::read_to_string(&crt).unwrap(), cert.certificate_pem);
        let key_text = fs::read_to_string(&key).unwrap();
        assert!(key_text.contains("PRIVATE KEY"));
        #[cfg(unix)]
        {
            assert_eq!(mode_of(&key), 0o600);
            assert_eq!(mode_of(&crt), 0o644);
            assert_eq!(mode_of(&dirs.ikev2_dir), 0o700);
            assert_eq!(
                mode_of(&root.path().join("private/local_key_edge-a1.pem")),
                0o600
            );
            assert_eq!(
                mode_of(&root.path().join("x509/local_certificate_edge-a1.pem")),
                0o644
            );
        }
        // The CN is the machine id and the key is
        // RSA-4096, read back through openssl itself.
        let subject = run_openssl(
            "openssl",
            "test subject read",
            &["x509", "-subject", "-noout", "-in", crt.to_str().unwrap()],
        )
        .unwrap();
        assert!(subject.contains("CN = edge-a1"), "{subject}");
        let key_info = run_openssl(
            "openssl",
            "test key read",
            &["pkey", "-in", key.to_str().unwrap(), "-text", "-noout"],
        )
        .unwrap();
        assert!(key_info.contains("4096 bit"), "{key_info}");
        // The returned value carries no key material.
        assert!(!format!("{cert:?}").contains("PRIVATE KEY"));
    }

    #[test]
    fn missing_openssl_fails_by_name_and_leaves_no_pair() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        let err = generate(&dirs, "edge-a1", 360, "/nonexistent/openssl").unwrap_err();
        assert!(err.contains("cannot run `/nonexistent/openssl`"), "{err}");
        assert!(err.contains("openssl package"), "{err}");
        assert!(!dirs.ikev2_dir.join("local_key_edge-a1.pem").exists());
        assert!(!dirs
            .ikev2_dir
            .join("local_certificate_edge-a1.pem")
            .exists());
    }

    #[test]
    fn refuses_unusable_machine_ids_and_days() {
        let root = tempfile::tempdir().unwrap();
        let dirs = dirs(root.path());
        for bad in ["", "a/b", "a b", "a,b", "../x"] {
            let err = generate(&dirs, bad, 360, "openssl").unwrap_err();
            assert!(err.contains("machine id"), "{bad}: {err}");
        }
        let err = generate(&dirs, "edge-a1", 0, "openssl").unwrap_err();
        assert!(err.contains("days 0"), "{err}");
    }

    #[test]
    fn parses_openssl_enddate() {
        // 2027-12-21 06:00:00 GMT.
        assert_eq!(
            parse_not_after("notAfter=Dec 21 06:00:00 2027 GMT\n").unwrap(),
            1_829_368_800
        );
        // Space-padded day.
        assert_eq!(
            parse_not_after("notAfter=Jan  5 00:00:00 2027 GMT").unwrap(),
            1_799_107_200
        );
        assert!(parse_not_after("notAfter=tomorrow").is_err());
        assert!(parse_not_after("Dec 21 06:00:00 2027 GMT").is_err());
    }

    #[test]
    fn mirror_rewrites_only_when_stale_and_names_a_missing_pair() {
        let root = tempfile::tempdir().unwrap();
        let ikev2 = root.path().join("ikev2");
        let x509 = root.path().join("x509");
        let private = root.path().join("private");
        let err = mirror_to_swanctl(&ikev2, &x509, &private, "edge-a1").unwrap_err();
        assert!(err.contains("get-device-certificate"), "{err}");
        fs::create_dir_all(&ikev2).unwrap();
        fs::write(ikev2.join("local_certificate_edge-a1.pem"), "CERT").unwrap();
        fs::write(ikev2.join("local_key_edge-a1.pem"), "KEY").unwrap();
        assert!(mirror_to_swanctl(&ikev2, &x509, &private, "edge-a1").unwrap());
        assert!(!mirror_to_swanctl(&ikev2, &x509, &private, "edge-a1").unwrap());
        #[cfg(unix)]
        assert_eq!(mode_of(&private.join("local_key_edge-a1.pem")), 0o600);
    }
}
