// SPDX-License-Identifier: AGPL-3.0-or-later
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
//! - Responses are packaged the way the original agent
//!   packages them (fwagent.package_and_send): the body is
//!   zlib-compressed and base64-encoded, the frame carries
//!   `"compressed": 1`, and payloads over 8192 characters
//!   are split into `chunk` / `lastChunk` frames the
//!   backend reassembles.
//! - There are no device-initiated statistics: the backend
//!   polls `get-device-stats` and the device answers with
//!   `message` = an array of stat entries, each carrying at
//!   least `ok` (integer), `period` (seconds) and `utc` (unix
//!   timestamp). Unsolicited device frames are ignored or
//!   forwarded by the backend, never processed as data.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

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
            msg: ResponseBody {
                ok: 1,
                message,
                identity: None,
            },
        }
    }

    /// Builds the success response of an
    /// `exec-app-action`: the original's applications
    /// API answers with the application's identifier
    /// beside `ok` in the reply body
    /// (`{identity, ok, message}`).
    pub fn ok_with_identity(&self, identity: &str, message: Value) -> Response {
        Response {
            seq: self.seq.clone(),
            msg: ResponseBody {
                ok: 1,
                message,
                identity: Some(identity.to_string()),
            },
        }
    }

    /// Builds the failure response of an
    /// `exec-app-action`, which carries the
    /// application's identifier on failure too.
    pub fn err_with_identity(&self, identity: &str, message: impl Into<String>) -> Response {
        Response {
            seq: self.seq.clone(),
            msg: ResponseBody {
                ok: 0,
                message: Value::String(message.into()),
                identity: Some(identity.to_string()),
            },
        }
    }

    /// Builds the failure response envelope (`ok: 0`).
    pub fn err(&self, message: impl Into<String>) -> Response {
        Response {
            seq: self.seq.clone(),
            msg: ResponseBody {
                ok: 0,
                message: Value::String(message.into()),
                identity: None,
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
    /// The answering application's identifier
    /// (`exec-app-action` replies only); absent from
    /// every other reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
}

/// Parses a text frame as a request envelope.
pub fn parse_request(frame: &str) -> Result<Request, serde_json::Error> {
    serde_json::from_str(frame)
}

/// Serializes a response envelope to a text frame.
pub fn render_response(response: &Response) -> String {
    serde_json::to_string(response).expect("response envelope always serializes")
}

/// The chunk size the original agent splits large
/// responses at (fwagent's SPLIT_SIZE).
const CHUNK_SIZE: usize = 8192;

/// zlib-compresses and base64-encodes a payload string —
/// the encoding the original agent puts on the wire
/// (fwutils.compress_encode_string).
pub fn compress_encode(data: &str) -> String {
    use base64::Engine;
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder
        .write_all(data.as_bytes())
        .expect("zlib encoder writes to memory");
    let compressed = encoder.finish().expect("zlib encoder finishes");
    base64::engine::general_purpose::STANDARD.encode(compressed)
}

/// The inverse of [`compress_encode`]: base64-decodes,
/// zlib-decompresses and parses the payload as JSON.
pub fn decompress_decode(data: &str) -> Option<Value> {
    use base64::Engine;
    use std::io::Read;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    let mut decoder = flate2::read::ZlibDecoder::new(&bytes[..]);
    let mut text = String::new();
    decoder.read_to_string(&mut text).ok()?;
    serde_json::from_str(&text).ok()
}

/// Packages a response into the wire frames the original
/// agent sends (fwagent.package_and_send): one compressed
/// frame, or chunked frames when the encoded body exceeds
/// `CHUNK_SIZE`. The seq is rendered as a string, as in
/// the original's frames.
pub fn package_response(response: &Response) -> Vec<String> {
    let body = serde_json::to_string(&response.msg).expect("response body always serializes");
    let data = compress_encode(&body);
    let seq = match &response.seq {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    if data.len() <= CHUNK_SIZE {
        return vec![json!({"seq": seq, "msg": data, "compressed": 1}).to_string()];
    }
    let last_chunk = data.len() / CHUNK_SIZE - usize::from(data.len().is_multiple_of(CHUNK_SIZE));
    data.as_bytes()
        .chunks(CHUNK_SIZE)
        .enumerate()
        .map(|(index, chunk)| {
            json!({
                "seq": seq,
                "msg": String::from_utf8(chunk.to_vec()).expect("base64 is ASCII"),
                "chunk": index,
                "lastChunk": last_chunk,
                "compressed": 1,
            })
            .to_string()
        })
        .collect()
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
    fn packaged_response_roundtrips() {
        let request = Request {
            seq: json!("12:x7ab12cd"),
            msg: json!({ "entity": "agent", "message": "sync-device" }),
            host_id: None,
            jobid: None,
        };
        let frames = package_response(&request.ok(json!({ "status": "synced" })));
        assert_eq!(frames.len(), 1);
        let frame: Value = serde_json::from_str(&frames[0]).unwrap();
        assert_eq!(frame["seq"], "12:x7ab12cd");
        assert_eq!(frame["compressed"], 1);
        let decoded = decompress_decode(frame["msg"].as_str().unwrap()).unwrap();
        assert_eq!(
            decoded,
            json!({ "ok": 1, "message": { "status": "synced" } })
        );
    }

    #[test]
    fn packaged_response_chunks_large_bodies() {
        // A long pseudo-random payload (incompressible
        // enough that the encoded form exceeds one chunk).
        let alphabet: Vec<char> = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
            .chars()
            .collect();
        let mut state = 0x1234_5678u64;
        let payload: String = (0..40_000)
            .map(|_| {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                alphabet[(state >> 33) as usize % alphabet.len()]
            })
            .collect();
        let request = Request {
            seq: json!(7),
            msg: json!({ "entity": "agent", "message": "get-device-stats" }),
            host_id: None,
            jobid: None,
        };
        let frames = package_response(&request.ok(json!({ "blob": payload })));
        assert!(frames.len() > 1, "expected chunked frames");
        let mut joined = String::new();
        for (index, text) in frames.iter().enumerate() {
            let frame: Value = serde_json::from_str(text).unwrap();
            assert_eq!(frame["seq"], "7", "numeric seq renders as a string");
            assert_eq!(frame["chunk"], index);
            assert_eq!(frame["lastChunk"], frames.len() - 1);
            joined.push_str(frame["msg"].as_str().unwrap());
        }
        let decoded = decompress_decode(&joined).unwrap();
        assert_eq!(decoded["ok"], 1);
        assert_eq!(decoded["message"]["blob"].as_str().unwrap().len(), 40_000);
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
