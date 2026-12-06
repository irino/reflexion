// SPDX-License-Identifier: Apache-2.0
//! Models for the `Version` and `Configuration` operation groups.

use serde::Deserialize;

/// Backend version information from `GET /api/version`.
///
/// Golden master schema: `Version`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Version {
    /// The backend version string.
    pub version: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_parses() {
        let parsed: Version = serde_json::from_str(r#"{"version":"6.5.1"}"#).unwrap();
        assert_eq!(parsed.version, "6.5.1");
    }
}
