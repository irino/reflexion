// SPDX-License-Identifier: AGPL-3.0-or-later
//! A minimal client for VPP's binary API over the API
//! socket (`socksvr`), speaking the wire protocol directly.
//!
//! The protocol, as measured against the extracted VPP
//! 27.02 (D5; the D4-prep suspicion that compile/load
//! success does not prove wire behaviour was justified —
//! see the design doc, section 5.3):
//!
//! - Framing: every message travels in a frame with a
//!   16-byte header: 8 opaque bytes (zero in requests; the
//!   server stamps a queue pointer there in some replies),
//!   the payload length as a big-endian `u32` at offset 8,
//!   and 4 zero bytes. The payload is the message in API
//!   (big-endian) form, starting with its `u16` ID.
//! - Registration is `sockclnt_create` (ID 15, a memclnt
//!   constant): the `context` field carries the magic
//!   `0xCEFAEDFE` and the name is a fixed 64-byte field.
//!   The reply carries the full message table as fixed
//!   66-byte records (`u16` index + 64-byte
//!   `name_<crc>`), from which every other message ID is
//!   resolved by base name — no ID is hard-coded beyond
//!   the create pair.
//! - A normal request is `{u16 id, u32 client_index,
//!   u32 context, body...}`; replies are
//!   `{u16 id, u32 context, ...}` (no client index).
//! - Dumps follow the classic pattern: the client sends
//!   the dump request and then a `control_ping` with the
//!   same context; details messages stream back until the
//!   ping reply with that context arrives. The server
//!   sends no terminator of its own.
//!
//! One client serves one connection; calls are strictly
//! sequential, so a single context counter suffices. A
//! failed call drops the connection (the next call
//! reconnects): requests are never retried blindly, since
//! not all of them are idempotent (ACL creation is not).

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// `sockclnt_create`'s message ID (memclnt is registered
/// first in every VPP, and the create message must be sent
/// before the table exists to resolve anything else; the
/// reply's table is checked against this on connect).
const SOCKCLNT_CREATE: u16 = 15;
/// The magic the socket server expects in
/// `sockclnt_create`'s context field.
const SOCKCLNT_MAGIC: u32 = 0xCEFA_EDFE;

/// Per-call I/O timeout: a wedged VPP must not hang the
/// agent's sync loop forever.
const IO_TIMEOUT: Duration = Duration::from_secs(10);

/// Errors of the binary-API client.
#[derive(Debug)]
pub enum VppApiError {
    /// The socket could not be used.
    Io(io::Error),
    /// The peer did not speak the expected protocol
    /// (unknown message name, mismatched reply, truncated
    /// frame, ...).
    Protocol(String),
    /// The call reached VPP and it answered with this
    /// (negative) return value. The message name rides
    /// along (F16): a bare retval does not say which of
    /// an apply's dozens of calls failed.
    Retval { call: String, code: i32 },
    /// A call failed before (or without) a retval —
    /// socket, framing, unknown message — named the
    /// same way.
    Call {
        name: String,
        source: Box<VppApiError>,
    },
}

/// The symbolic name of a retval the agent acts on or
/// an operator is likely to meet, from the pinned
/// tree's `vnet/error.h`; `None` for the rest (the
/// numeric code still prints).
fn retval_name(code: i32) -> Option<&'static str> {
    match code {
        -6 => Some("VNET_API_ERROR_NO_SUCH_ENTRY"),
        -116 => Some("VNET_API_ERROR_ENTRY_ALREADY_EXISTS"),
        -126 => Some("VNET_API_ERROR_UNSUPPORTED"),
        -170 => Some("VNET_API_ERROR_FEATURE_ALREADY_ENABLED"),
        _ => None,
    }
}

impl std::fmt::Display for VppApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VppApiError::Io(err) => write!(f, "vpp api socket error: {err}"),
            VppApiError::Protocol(why) => write!(f, "vpp api protocol error: {why}"),
            VppApiError::Retval { call, code } => match retval_name(*code) {
                Some(name) => write!(
                    f,
                    "vpp api call `{call}` failed with retval {code} ({name})"
                ),
                None => write!(f, "vpp api call `{call}` failed with retval {code}"),
            },
            VppApiError::Call { name, source } => write!(f, "vpp api call `{name}`: {source}"),
        }
    }
}

impl VppApiError {
    /// Attaches the message name to an error that does
    /// not carry one yet (F16: every API-call error
    /// names its message). An error already named —
    /// a retval, or a wrapped call — passes through.
    fn named(self, name: &str) -> VppApiError {
        match self {
            VppApiError::Retval { .. } | VppApiError::Call { .. } => self,
            other => VppApiError::Call {
                name: name.to_string(),
                source: Box::new(other),
            },
        }
    }

    /// The retval code, when this error is one.
    pub fn retval_code(&self) -> Option<i32> {
        match self {
            VppApiError::Retval { code, .. } => Some(*code),
            _ => None,
        }
    }
}

impl std::error::Error for VppApiError {}

impl From<io::Error> for VppApiError {
    fn from(err: io::Error) -> Self {
        VppApiError::Io(err)
    }
}

/// Big-endian message writer (API messages are
/// big-endian on the wire).
#[derive(Debug, Default)]
pub struct BeWriter(pub Vec<u8>);

impl BeWriter {
    pub fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    pub fn u16(&mut self, value: u16) {
        self.0.extend_from_slice(&value.to_be_bytes());
    }

    pub fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_be_bytes());
    }

    pub fn u64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_be_bytes());
    }

    /// VPP's binary API does not byte-swap `f64` fields
    /// (the generated endian conversion is a no-op for
    /// them, "according to VPP API"), so they travel in
    /// host byte order over the local socket - little
    /// endian on the x86_64 edge. Encoding them
    /// big-endian like the integer fields (the pre-ML-03
    /// behaviour) fed the plugin byte-swapped quality
    /// values and ceilings.
    pub fn f64(&mut self, value: f64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn bytes(&mut self, value: &[u8]) {
        self.0.extend_from_slice(value);
    }

    /// A VPP `string`: a `u32` length followed by the
    /// bytes.
    pub fn string(&mut self, value: &str) {
        self.u32(value.len() as u32);
        self.bytes(value.as_bytes());
    }

    /// A fixed-size string field (`u8[N]`, also what the
    /// plug-in api-gen's `ApiFixedString<N>` expects for
    /// `string[N]` declarations): the bytes, NUL-padded to
    /// exactly `width`.
    pub fn fixed_string(&mut self, value: &str, width: usize) {
        let bytes = value.as_bytes();
        let take = bytes.len().min(width);
        self.bytes(&bytes[..take]);
        for _ in take..width {
            self.0.push(0);
        }
    }
}

/// Bounds-checked big-endian message reader.
#[derive(Debug)]
pub struct BeReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> BeReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        BeReader { buf, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], VppApiError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| VppApiError::Protocol("message offset overflow".into()))?;
        let slice = self.buf.get(self.pos..end).ok_or_else(|| {
            VppApiError::Protocol(format!(
                "message truncated: need {n} bytes at {}, have {}",
                self.pos,
                self.buf.len()
            ))
        })?;
        self.pos = end;
        Ok(slice)
    }

    pub fn u8(&mut self) -> Result<u8, VppApiError> {
        Ok(self.take(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16, VppApiError> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }

    pub fn u32(&mut self) -> Result<u32, VppApiError> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn i32(&mut self) -> Result<i32, VppApiError> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }

    pub fn u64(&mut self) -> Result<u64, VppApiError> {
        Ok(u64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], VppApiError> {
        self.take(n)
    }

    /// Reads a fixed-width NUL-padded string field.
    pub fn fixed_string(&mut self, width: usize) -> Result<String, VppApiError> {
        let raw = self.take(width)?;
        let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
        Ok(String::from_utf8_lossy(&raw[..end]).into_owned())
    }

    /// The message ID (`u16` at offset 0) without
    /// consuming anything.
    pub fn message_id(buf: &[u8]) -> Result<u16, VppApiError> {
        let head = buf
            .get(..2)
            .ok_or_else(|| VppApiError::Protocol("message shorter than its ID".into()))?;
        Ok(u16::from_be_bytes(head.try_into().unwrap()))
    }
}

/// One connected binary-API session.
pub struct VppApiClient {
    socket_path: PathBuf,
    name: String,
    stream: Option<UnixStream>,
    /// Received bytes not yet consumed as a frame.
    buffered: Vec<u8>,
    ids: HashMap<String, u16>,
    client_index: u32,
    context: u32,
}

impl VppApiClient {
    /// A client for the API socket at `socket_path`,
    /// registering as `name`. The connection is opened
    /// lazily on the first call.
    pub fn new(socket_path: impl Into<PathBuf>, name: impl Into<String>) -> Self {
        VppApiClient {
            socket_path: socket_path.into(),
            name: name.into(),
            stream: None,
            buffered: Vec::new(),
            ids: HashMap::new(),
            client_index: 0,
            context: 0,
        }
    }

    /// The message ID the server's table assigns to a
    /// base name (e.g. `fwabf_link_add_del`), once
    /// connected.
    pub fn message_id(&self, name: &str) -> Option<u16> {
        self.ids.get(name).copied()
    }

    /// Whether the server's message table carries the
    /// base name `name` — the plugin-presence probe
    /// (F6): a reflexion plugin that is not loaded
    /// registers none of its messages, so presence is
    /// decidable from the table the connect handshake
    /// already fetched, without sending the plugin a
    /// message. Connecting is the only side effect; a
    /// connection failure is an error, not absence.
    pub fn has_message(&mut self, name: &str) -> Result<bool, VppApiError> {
        let result = self.ensure_connected();
        if result.is_err() {
            self.drop_connection();
        }
        result.map_err(|err| err.named(name))?;
        Ok(self.ids.contains_key(name))
    }

    fn id(&self, name: &str) -> Result<u16, VppApiError> {
        self.ids.get(name).copied().ok_or_else(|| {
            VppApiError::Protocol(format!("message {name} not in the server's table"))
        })
    }

    fn connect(&mut self) -> Result<(), VppApiError> {
        let stream = UnixStream::connect(&self.socket_path)?;
        stream.set_read_timeout(Some(IO_TIMEOUT))?;
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        self.stream = Some(stream);
        self.buffered.clear();
        // sockclnt_create: {u16 id, u32 magic-as-context,
        // u8 name[64]}.
        let mut body = BeWriter::default();
        body.u32(SOCKCLNT_MAGIC);
        body.fixed_string(&self.name.clone(), 64);
        let reply = self.round_trip(SOCKCLNT_CREATE, &body.0, None)?;
        // sockclnt_create_reply: {u16 id, u32 client_index,
        // u32 context, i32 response, u32 index, u16 count,
        // entries{ u16 index, u8 name[64] }[count]}.
        let mut r = BeReader::new(&reply);
        let _id = r.u16()?;
        let _client_index = r.u32()?;
        let _context = r.u32()?;
        let response = r.i32()?;
        if response != 0 {
            return Err(VppApiError::Retval {
                call: "sockclnt_create".into(),
                code: response,
            });
        }
        self.client_index = r.u32()?;
        let count = r.u16()?;
        let mut ids = HashMap::new();
        for _ in 0..count {
            let index = r.u16()?;
            let raw_name = r.fixed_string(64)?;
            // Table names are "<name>_<crc>"; the base
            // name is everything before the last '_'.
            let base = raw_name
                .rsplit_once('_')
                .map(|(base, _)| base.to_string())
                .unwrap_or(raw_name);
            ids.insert(base, index);
        }
        if ids.get("sockclnt_create") != Some(&SOCKCLNT_CREATE) {
            return Err(VppApiError::Protocol(
                "the server's table does not place sockclnt_create at 15".into(),
            ));
        }
        self.ids = ids;
        Ok(())
    }

    fn ensure_connected(&mut self) -> Result<(), VppApiError> {
        if self.stream.is_none() {
            self.connect()?;
        }
        Ok(())
    }

    fn drop_connection(&mut self) {
        self.stream = None;
        self.buffered.clear();
        self.ids.clear();
    }

    /// Sends one framed message and reads one framed
    /// reply. When `client_index` is set it is inserted
    /// after the message ID (the normal request header);
    /// the create message has its own layout and passes
    /// `None` with the fields already in `body`.
    fn round_trip(
        &mut self,
        msg_id: u16,
        body: &[u8],
        client_index: Option<u32>,
    ) -> Result<Vec<u8>, VppApiError> {
        let mut payload = BeWriter::default();
        payload.u16(msg_id);
        if let Some(index) = client_index {
            payload.u32(index);
        }
        payload.bytes(body);
        self.send_frame(&payload.0)?;
        self.recv_frame()
    }

    fn send_frame(&mut self, payload: &[u8]) -> Result<(), VppApiError> {
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| VppApiError::Protocol("send on a closed connection".into()))?;
        let mut frame = Vec::with_capacity(16 + payload.len());
        frame.extend_from_slice(&[0u8; 8]);
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        frame.extend_from_slice(&[0u8; 4]);
        frame.extend_from_slice(payload);
        stream.write_all(&frame)?;
        stream.flush()?;
        Ok(())
    }

    fn recv_frame(&mut self) -> Result<Vec<u8>, VppApiError> {
        loop {
            if self.buffered.len() >= 16 {
                let len = u32::from_be_bytes(self.buffered[8..12].try_into().unwrap()) as usize;
                if self.buffered.len() >= 16 + len {
                    let payload = self.buffered[16..16 + len].to_vec();
                    self.buffered.drain(..16 + len);
                    return Ok(payload);
                }
            }
            let mut chunk = [0u8; 65536];
            let stream = self
                .stream
                .as_mut()
                .ok_or_else(|| VppApiError::Protocol("receive on a closed connection".into()))?;
            let n = stream.read(&mut chunk)?;
            if n == 0 {
                return Err(VppApiError::Io(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "vpp closed the api socket",
                )));
            }
            self.buffered.extend_from_slice(&chunk[..n]);
        }
    }

    fn next_context(&mut self) -> u32 {
        self.context = self.context.wrapping_add(1);
        self.context
    }

    /// One request/response call. `body` is the message
    /// body after the standard `{id, client_index,
    /// context}` header; the reply payload is returned
    /// raw (its layout is the caller's to parse, starting
    /// with `{u16 id, u32 context}`).
    pub fn call(&mut self, name: &str, body: &[u8]) -> Result<Vec<u8>, VppApiError> {
        let result = self.call_inner(name, body);
        if result.is_err() {
            self.drop_connection();
        }
        result.map_err(|err| err.named(name))
    }

    fn call_inner(&mut self, name: &str, body: &[u8]) -> Result<Vec<u8>, VppApiError> {
        self.ensure_connected()?;
        let id = self.id(name)?;
        let reply_id = self.id(&format!("{name}_reply"))?;
        let mut full = BeWriter::default();
        full.u32(self.next_context());
        full.bytes(body);
        let reply = self.round_trip(id, &full.0, Some(self.client_index))?;
        let got = BeReader::message_id(&reply)?;
        if got != reply_id {
            return Err(VppApiError::Protocol(format!(
                "{name}: expected reply id {reply_id}, got {got}"
            )));
        }
        Ok(reply)
    }

    /// One dump: sends the dump request and a
    /// `control_ping` with the same context, then
    /// collects details messages until the ping reply
    /// arrives. Returns the details payloads in arrival
    /// order.
    pub fn dump(
        &mut self,
        name: &str,
        details_name: &str,
        body: &[u8],
    ) -> Result<Vec<Vec<u8>>, VppApiError> {
        let result = self.dump_inner(name, details_name, body);
        if result.is_err() {
            self.drop_connection();
        }
        result.map_err(|err| err.named(name))
    }

    fn dump_inner(
        &mut self,
        name: &str,
        details_name: &str,
        body: &[u8],
    ) -> Result<Vec<Vec<u8>>, VppApiError> {
        self.ensure_connected()?;
        let dump_id = self.id(name)?;
        let details_id = self.id(details_name)?;
        let ping_id = self.id("control_ping")?;
        let ping_reply_id = self.id("control_ping_reply")?;
        let context = self.next_context();
        let mut full = BeWriter::default();
        full.u32(context);
        full.bytes(body);
        // The dump request and its terminating ping are
        // sent back to back; the server processes them in
        // order, so the ping reply closes the stream of
        // details.
        self.round_trip_send(dump_id, &full.0)?;
        self.round_trip_send(ping_id, &context.to_be_bytes())?;
        let mut out = Vec::new();
        loop {
            let frame = self.recv_frame()?;
            let got = BeReader::message_id(&frame)?;
            if got == ping_reply_id {
                let mut r = BeReader::new(&frame);
                let _id = r.u16()?;
                let ctx = r.u32()?;
                if ctx != context {
                    return Err(VppApiError::Protocol(format!(
                        "{name}: control_ping_reply for context {ctx}, expected {context}"
                    )));
                }
                return Ok(out);
            }
            if got != details_id {
                return Err(VppApiError::Protocol(format!(
                    "{name}: expected details id {details_id}, got {got}"
                )));
            }
            out.push(frame);
        }
    }

    /// Sends one framed request without reading a reply
    /// (the dump sequence pipelines its two requests).
    fn round_trip_send(&mut self, msg_id: u16, body: &[u8]) -> Result<(), VppApiError> {
        let mut payload = BeWriter::default();
        payload.u16(msg_id);
        payload.u32(self.client_index);
        payload.bytes(body);
        self.send_frame(&payload.0)
    }
}

/// Checks the `retval` of a standard reply payload
/// (`{u16 id, u32 context, i32 retval, ...}`): the
/// offset of `retval` from the start of the payload.
/// `call` names the message in the error (F16).
pub fn check_retval(call: &str, reply: &[u8], retval_offset: usize) -> Result<(), VppApiError> {
    let raw = reply.get(retval_offset..retval_offset + 4).ok_or_else(|| {
        VppApiError::Protocol(format!("{call}: reply too short to carry a retval"))
    })?;
    let retval = i32::from_be_bytes(raw.try_into().unwrap());
    if retval == 0 {
        Ok(())
    } else {
        Err(VppApiError::Retval {
            call: call.to_string(),
            code: retval,
        })
    }
}

/// A fake socksvr for tests (F16): speaks the framing
/// and the `sockclnt_create` table handshake, records
/// every call's `(name, body-after-header)` in arrival
/// order across connections, and answers through the
/// test's handler — a retval for a normal call, detail
/// payloads (after `{id, context}`) for a dump. The
/// real target's NAT44 ordering and the error-context
/// tests run against it; no live VPP is involved.
#[cfg(test)]
pub(crate) mod test_support {
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};

    pub enum FakeAction {
        /// A standard reply carrying this retval.
        Retval(i32),
        /// A dump's detail payloads, each the bytes
        /// after the `{u16 id, u32 context}` header.
        Details(Vec<Vec<u8>>),
    }

    type FakeHandler = dyn FnMut(&str, &[u8]) -> FakeAction + Send;
    /// The recorded `(name, body)` calls.
    pub type Received = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    pub struct FakeVpp {
        pub path: PathBuf,
        pub received: Received,
    }

    impl FakeVpp {
        /// Starts a fake serving `messages` (each also
        /// gets its `<name>_reply`; `sockclnt_create`
        /// and `control_ping` are always present).
        pub fn start<F>(messages: &[&str], handler: F) -> FakeVpp
        where
            F: FnMut(&str, &[u8]) -> FakeAction + Send + 'static,
        {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!(
                "reflexion-fake-vpp-{}-{n}.sock",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&path);
            let listener = UnixListener::bind(&path).expect("bind fake vpp socket");
            let mut ids: HashMap<String, u16> = HashMap::new();
            ids.insert("sockclnt_create".into(), super::SOCKCLNT_CREATE);
            ids.insert("sockclnt_create_reply".into(), 16);
            ids.insert("control_ping".into(), 17);
            ids.insert("control_ping_reply".into(), 18);
            let mut next = 100u16;
            for name in messages {
                ids.insert((*name).to_string(), next);
                ids.insert(format!("{name}_reply"), next + 1);
                next += 2;
            }
            let received = Arc::new(Mutex::new(Vec::new()));
            let handler: Arc<Mutex<FakeHandler>> = Arc::new(Mutex::new(handler));
            let (ids, log, handler) = (Arc::new(ids), received.clone(), handler);
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { break };
                    let (ids, log, handler) = (ids.clone(), log.clone(), handler.clone());
                    std::thread::spawn(move || serve(stream, &ids, &log, &handler));
                }
            });
            FakeVpp { path, received }
        }

        /// The recorded call names, in arrival order.
        pub fn call_names(&self) -> Vec<String> {
            self.received
                .lock()
                .unwrap()
                .iter()
                .map(|(name, _)| name.clone())
                .collect()
        }
    }

    fn read_frame(stream: &mut UnixStream) -> Option<Vec<u8>> {
        let mut header = [0u8; 16];
        stream.read_exact(&mut header).ok()?;
        let len = u32::from_be_bytes(header[8..12].try_into().unwrap()) as usize;
        let mut payload = vec![0u8; len];
        stream.read_exact(&mut payload).ok()?;
        Some(payload)
    }

    fn write_frame(stream: &mut UnixStream, payload: &[u8]) {
        let mut frame = Vec::with_capacity(16 + payload.len());
        frame.extend_from_slice(&[0u8; 8]);
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        frame.extend_from_slice(&[0u8; 4]);
        frame.extend_from_slice(payload);
        let _ = stream.write_all(&frame);
        let _ = stream.flush();
    }

    fn serve(
        mut stream: UnixStream,
        ids: &HashMap<String, u16>,
        log: &Mutex<Vec<(String, Vec<u8>)>>,
        handler: &Mutex<FakeHandler>,
    ) {
        let by_id: HashMap<u16, String> =
            ids.iter().map(|(name, id)| (*id, name.clone())).collect();
        while let Some(payload) = read_frame(&mut stream) {
            if payload.len() < 2 {
                return;
            }
            let id = u16::from_be_bytes(payload[..2].try_into().unwrap());
            let Some(name) = by_id.get(&id).cloned() else {
                return;
            };
            if name == "sockclnt_create" {
                // {id, client_index, context, response,
                // index, count, {index, name[64]}...}
                let mut reply = super::BeWriter::default();
                reply.u16(ids["sockclnt_create_reply"]);
                reply.u32(1);
                reply.u32(0);
                reply.u32(0);
                reply.u32(1);
                reply.u16(ids.len() as u16);
                let mut entries: Vec<(&String, &u16)> = ids.iter().collect();
                entries.sort_by_key(|(_, id)| **id);
                for (entry_name, entry_id) in entries {
                    reply.u16(*entry_id);
                    reply.fixed_string(&format!("{entry_name}_00000000"), 64);
                }
                write_frame(&mut stream, &reply.0);
                continue;
            }
            // Normal request: {id, client_index, context,
            // body...}; the ping carries only the context.
            if payload.len() < 10 {
                return;
            }
            let context = u32::from_be_bytes(payload[6..10].try_into().unwrap());
            let body = payload[10..].to_vec();
            if name == "control_ping" {
                let mut reply = super::BeWriter::default();
                reply.u16(ids["control_ping_reply"]);
                reply.u32(context);
                reply.u32(0);
                write_frame(&mut stream, &reply.0);
                continue;
            }
            log.lock().unwrap().push((name.clone(), body.clone()));
            let action = handler.lock().unwrap()(&name, &body);
            match action {
                FakeAction::Retval(retval) => {
                    let mut reply = super::BeWriter::default();
                    reply.u16(ids[&format!("{name}_reply")]);
                    reply.u32(context);
                    reply.u32(retval as u32);
                    write_frame(&mut stream, &reply.0);
                }
                FakeAction::Details(rows) => {
                    let details = format!("{}_details", name.trim_end_matches("_dump"));
                    for row in rows {
                        let mut reply = super::BeWriter::default();
                        reply.u16(ids[&details]);
                        reply.u32(context);
                        reply.bytes(&row);
                        write_frame(&mut stream, &reply.0);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_and_reader_round_trip() {
        let mut w = BeWriter::default();
        w.u8(7);
        w.u16(0x1234);
        w.u32(0xDEAD_BEEF);
        w.u64(42);
        w.f64(1.5);
        w.string("ab");
        w.fixed_string("xy", 5);
        let mut r = BeReader::new(&w.0);
        assert_eq!(r.u8().unwrap(), 7);
        assert_eq!(r.u16().unwrap(), 0x1234);
        assert_eq!(r.u32().unwrap(), 0xDEAD_BEEF);
        assert_eq!(r.u64().unwrap(), 42);
        assert_eq!(r.bytes(8).unwrap(), 1.5f64.to_le_bytes());
        assert_eq!(r.u32().unwrap(), 2);
        assert_eq!(r.bytes(2).unwrap(), b"ab");
        assert_eq!(r.fixed_string(5).unwrap(), "xy");
    }

    #[test]
    fn reader_rejects_truncation() {
        let mut r = BeReader::new(&[0u8; 3]);
        assert!(r.u32().is_err());
        assert!(r.u16().is_ok());
        assert!(r.u16().is_err());
    }

    #[test]
    fn fixed_string_truncates_to_width() {
        let mut w = BeWriter::default();
        w.fixed_string("longer-than-four", 4);
        assert_eq!(w.0, b"long");
    }

    #[test]
    fn retval_errors_name_the_call_and_the_symbol() {
        // F16: the tranche-2 error was a bare
        // `retval -126`; it must name the message and
        // the pinned tree's symbol for the code.
        let mut reply = BeWriter::default();
        reply.u16(1);
        reply.u32(7);
        reply.u32((-126i32) as u32);
        let err = check_retval("nat44_interface_add_del_feature", &reply.0, 6).unwrap_err();
        assert_eq!(err.retval_code(), Some(-126));
        assert_eq!(
            err.to_string(),
            "vpp api call `nat44_interface_add_del_feature` failed with retval -126 \
             (VNET_API_ERROR_UNSUPPORTED)"
        );
        // An unmapped code still names the call.
        let mut reply = BeWriter::default();
        reply.u16(1);
        reply.u32(7);
        reply.u32((-42i32) as u32);
        let err = check_retval("some_call", &reply.0, 6).unwrap_err();
        assert_eq!(
            err.to_string(),
            "vpp api call `some_call` failed with retval -42"
        );
        // A truncated reply names the call too.
        let err = check_retval("some_call", &[0u8; 4], 6).unwrap_err();
        assert!(err.to_string().contains("some_call"), "{err}");
    }

    #[test]
    fn transport_errors_name_the_call() {
        use test_support::{FakeAction, FakeVpp};
        let fake = FakeVpp::start(&["known_call"], |_, _| FakeAction::Retval(0));
        let mut client = VppApiClient::new(fake.path.clone(), "test");
        // A message the server's table does not carry:
        // the protocol error names it.
        let err = client.call("missing_call", &[]).unwrap_err();
        assert!(err.to_string().contains("missing_call"), "{err}");
        // And a dump against a missing message likewise.
        let err = client
            .dump("missing_dump", "missing_details", &[])
            .unwrap_err();
        assert!(err.to_string().contains("missing_dump"), "{err}");
        // The known call still round-trips.
        let reply = client.call("known_call", &[1, 2]).unwrap();
        check_retval("known_call", &reply, 6).unwrap();
        assert_eq!(fake.call_names(), vec!["known_call".to_string()]);
    }
}
