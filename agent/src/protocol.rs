//! The flexiManage device-channel wire protocol, verified
//! against the Node backend's implementation
//! (`backend/websocket/Connections.js`, `backend/broker/`,
//! `backend/deviceLogic/`, `backend/periodic/deviceStatus.js`
//! and `backend/routes/connect.js` in the aikonlee fork):
//!
//! - Registration is HTTP: `POST /api/connect` with the
//!   organization registration token, `machine_id`,
//!   `machine_name`, the protocol version (`agent_version`)
//!   and a non-empty `interfaces` JSON array; the answer is
//!   `{deviceToken, server}`.
//! - The data channel is a plain WebSocket (no socket.io):
//!   `wss://<broker>/<machineId>?token=<deviceToken>` with a
//!   `User-Agent: <name>/<protocol-version>` header. Only
//!   approved devices may connect; the backend keeps the
//!   connection alive with WebSocket ping/pong.
//! - Channel frames are JSON envelopes
//!   `{"seq": ..., "hostId": ..., "msg": ..., "jobid": ...}`.
//!   `seq` is an *opaque* correlation id — a string
//!   `"<counter>:<random>"` in the Node backend — and the
//!   device echoes it verbatim in its response.
//! - Request payloads (`msg`) are `{entity, message, params}`:
//!   `entity: "agent"` carries `get-device-stats`,
//!   `sync-device` (params = the full-sync request set),
//!   `start-router` and `stop-router`; configuration changes
//!   arrive as per-resource verbs (`modify-interface`, ...)
//!   from the job dispatcher.
//! - Responses are `msg = {"ok": 1, "message": ...}` on success
//!   and `ok: 0` on failure. The integer form matters: the job
//!   broker checks `ok === 1` strictly (the channel layer also
//!   accepts boolean `true`).
//! - There are no device-initiated statistics: the backend
//!   polls `get-device-stats` and the device answers with
//!   `message` = an array of stat entries, each carrying at
//!   least `ok` (integer), `period` (seconds) and `utc` (unix
//!   timestamp). Unsolicited device frames are ignored or
//!   forwarded by the backend, never processed as data.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A backend → device request envelope.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Request {
    /// Correlation id assigned by the backend; echo it verbatim
    /// in the response. Opaque: a string in the Node backend.
    pub seq: Value,
    /// The request payload (`{entity, message, params}`).
    pub msg: Value,
    /// Originating host in multi-server deployments (ignored).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<Value>,
    /// The job that triggered this request, when sent via the
    /// job broker (informational).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jobid: Option<Value>,
}

impl Request {
    /// The payload's entity (e.g. `"agent"`).
    pub fn entity(&self) -> Option<&str> {
        self.msg.get("entity").and_then(Value::as_str)
    }

    /// The payload's verb (e.g. `"sync-device"`).
    pub fn message(&self) -> Option<&str> {
        self.msg.get("message").and_then(Value::as_str)
    }

    /// The payload's params object, when present.
    pub fn params(&self) -> Option<&Value> {
        self.msg.get("params")
    }

    /// Builds the success response envelope (`ok: 1`).
    pub fn ok(&self, message: Value) -> Response {
        Response {
            seq: self.seq.clone(),
            msg: ResponseBody { ok: 1, message },
        }
    }

    /// Builds the failure response envelope (`ok: 0`).
    pub fn err(&self, message: impl Into<String>) -> Response {
        Response {
            seq: self.seq.clone(),
            msg: ResponseBody {
                ok: 0,
                message: Value::String(message.into()),
            },
        }
    }
}

/// A device → backend response envelope.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Response {
    /// The sequence id of the request being answered, echoed
    /// verbatim.
    pub seq: Value,
    /// The response body.
    pub msg: ResponseBody,
}

/// The `msg` half of a response envelope.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct ResponseBody {
    /// 1 on success, 0 on failure (the job broker compares
    /// against the integer 1).
    pub ok: i64,
    /// Job-specific result (or an error string on failure).
    pub message: Value,
}

/// Parses a text frame as a request envelope.
pub fn parse_request(frame: &str) -> Result<Request, serde_json::Error> {
    serde_json::from_str(frame)
}

/// Serializes a response envelope to a text frame.
pub fn render_response(response: &Response) -> String {
    serde_json::to_string(response).expect("response envelope always serializes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fork_shaped_request_roundtrip() {
        // The exact frame shape Connections.deviceSendMessage
        // produces: string seq with a random suffix, hostId and
        // jobid alongside {entity, message, params}.
        let frame = r#"{"seq": "12:x7ab12cd", "hostId": "host-1",
            "msg": {"entity": "agent", "message": "sync-device",
                    "params": {"requests": []}},
            "jobid": "job-9"}"#;
        let request = parse_request(frame).expect("valid request");
        assert_eq!(request.entity(), Some("agent"));
        assert_eq!(request.message(), Some("sync-device"));
        assert_eq!(request.params(), Some(&json!({ "requests": [] })));
        let rendered = render_response(&request.ok(json!({ "status": "synced" })));
        let parsed: Value = serde_json::from_str(&rendered).unwrap();
        assert_eq!(parsed["seq"], "12:x7ab12cd", "seq echoes verbatim");
        assert_eq!(parsed["msg"]["ok"], 1, "ok is the integer 1");
        assert_eq!(parsed["msg"]["message"]["status"], "synced");
    }

    #[test]
    fn error_response_shape() {
        let request = Request {
            seq: json!(3),
            msg: json!({ "entity": "agent", "message": "modify" }),
            host_id: None,
            jobid: None,
        };
        let parsed: Value =
            serde_json::from_str(&render_response(&request.err("bad config"))).unwrap();
        assert_eq!(parsed["msg"]["ok"], 0);
        assert_eq!(parsed["msg"]["message"], "bad config");
    }
}
