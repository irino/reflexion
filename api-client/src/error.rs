// SPDX-License-Identifier: Apache-2.0
//! The crate's error type.

use serde::Deserialize;
use std::fmt;

/// Errors returned by [`crate::Client`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// The backend answered with a non-success HTTP status.
    Http {
        /// HTTP status code.
        status: u16,
        /// The backend's error message: the `error` field of the
        /// JSON error body when one is present (the golden master's
        /// `Error` schema), otherwise the raw response body.
        message: String,
    },
    /// The request never produced a usable HTTP response.
    Transport(String),
    /// The response body could not be decoded as the expected type.
    Decode(String),
    /// Login succeeded at the HTTP level but the response carried
    /// no `Refresh-JWT` header, so there is no token to store.
    MissingToken,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Http { status, message } => write!(f, "HTTP {status}: {message}"),
            ApiError::Transport(detail) => write!(f, "request failed: {detail}"),
            ApiError::Decode(detail) => {
                write!(f, "could not decode the response: {detail}")
            }
            ApiError::MissingToken => {
                write!(f, "the login response did not include a token")
            }
        }
    }
}

impl std::error::Error for ApiError {}

impl ApiError {
    /// Whether the error means the session is not authenticated
    /// (HTTP 401), so the caller should drop the stored token and
    /// ask the user to log in again.
    pub fn is_auth_error(&self) -> bool {
        matches!(self, ApiError::Http { status: 401, .. })
    }
}

impl From<reqwest::Error> for ApiError {
    fn from(error: reqwest::Error) -> Self {
        if let Some(status) = error.status() {
            ApiError::Http {
                status: status.as_u16(),
                message: error.to_string(),
            }
        } else if error.is_decode() {
            ApiError::Decode(error.to_string())
        } else {
            ApiError::Transport(error.to_string())
        }
    }
}

/// The golden master's `Error` schema (`{"error": "..."}`), with the
/// `message` field of its `BadRequestError` variant as a fallback.
#[derive(Debug, Deserialize)]
struct ErrorBody {
    error: Option<String>,
    message: Option<String>,
}

/// Extracts the backend's error message from a response body.
///
/// Returns the body's `error` (or `message`) field when the body is
/// a JSON error document, and the trimmed raw body otherwise.
pub(crate) fn backend_message(body: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<ErrorBody>(body) {
        if let Some(message) = parsed.error.or(parsed.message) {
            return message;
        }
    }
    body.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_message_extracts_error_field() {
        assert_eq!(
            backend_message(r#"{"error":"No auth token"}"#),
            "No auth token"
        );
        assert_eq!(
            backend_message(r#"{"message":"bad request"}"#),
            "bad request"
        );
    }

    #[test]
    fn backend_message_falls_back_to_raw_body() {
        assert_eq!(backend_message("  plain failure  "), "plain failure");
        assert_eq!(backend_message(r#"{"other":1}"#), r#"{"other":1}"#);
        assert_eq!(backend_message(""), "");
    }

    #[test]
    fn auth_error_detection_matches_only_401() {
        assert!(ApiError::Http {
            status: 401,
            message: String::new(),
        }
        .is_auth_error());
        assert!(!ApiError::Http {
            status: 500,
            message: String::new(),
        }
        .is_auth_error());
        assert!(!ApiError::MissingToken.is_auth_error());
    }

    #[test]
    fn error_display_is_informative() {
        let error = ApiError::Http {
            status: 401,
            message: "No auth token".to_string(),
        };
        assert_eq!(error.to_string(), "HTTP 401: No auth token");
        assert_eq!(
            ApiError::MissingToken.to_string(),
            "the login response did not include a token"
        );
    }
}
