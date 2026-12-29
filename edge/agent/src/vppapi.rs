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
//! sequential, so a single context counter suffices.
//!
//! Reconnect discipline (finding F51): a VPP restart
//! leaves this client's cached socket pointing at the
//! dead previous instance, so tranche 19's first apply
//! after the F23 recovery restart failed with
//! `nat44_ed_plugin_enable_disable: Broken pipe` (HTTP
//! 502) and only the second apply, on a fresh
//! connection, succeeded. A call, dump or presence probe
//! that fails with a connection-class error (broken
//! pipe, connection reset/aborted/refused, not
//! connected, EOF) therefore drops the connection,
//! reconnects once -- re-running the `sockclnt_create`
//! handshake, so the message table and client index are
//! the new instance's -- and re-sends the request once.
//! Retval and protocol errors are never retried: VPP
//! answered, or the peer is not speaking the protocol,
//! and re-sending would only repeat the answer. A
//! timeout is not retried either: VPP may be wedged
//! rather than restarted, and the request may still be
//! executing. If the retry also fails, the error names
//! the call and carries both failures.
//!
//! Re-sending a request whose first attempt may have
//! been applied before the disconnect is safe for this
//! client's callers by the convergence design: applies
//! re-apply the whole desired plan, add/delete retvals
//! that mean "already in the desired state" are
//! classified as success ([`idempotent_retval`], F17),
//! setters replace, and read-only calls (dumps,
//! `cli_inband`, `classify_table_ids`) change nothing.
//! In the restart case that motivates F51 the first
//! attempt went to the dead instance's socket and the
//! new instance never saw it; had it applied before
//! dying, the new instance's state is fresh, so the
//! re-send is required rather than a duplicate. The
//! residual case is a connection drop without a VPP
//! restart after a create-style call landed
//! (`acl_add_replace` create, `classify_add_del_table`):
//! the retry allocates a second object, the caller
//! records the returned index and re-points attachments
//! at it, and the first object is orphaned unattached
//! in VPP. That bounded leak is accepted over a
//! guaranteed first-apply failure after every VPP
//! restart; one-shot actions re-sent this way
//! (`ikev2_initiate_sa_init`, stats resets) are
//! convergent or harmless to repeat.
//!
//! Same-shape audit (F51): this client is the agent's
//! only cached daemon socket -- the real target, the
//! fwabf transport, the quality monitor and the
//! watchdog each hold an instance, so all of them get
//! the reconnect. Everything else is per-call and
//! cannot go stale across a daemon restart: FRR
//! (`vtysh`), zebra-rs and cradle (YAML document plus
//! `vtyctl` readback; cradle has no direct agent
//! socket), strongSwan (`swanctl` over rendered files),
//! NetworkManager (`nmcli`), the VPP CLI transport
//! (`vppctl` subprocess), and host programming (`ip`,
//! `nft`, `systemctl`) all run through the
//! `CommandRunner` seam or a fresh subprocess per call.
//! The backend channel already reconnects with backoff
//! in the daemon loop, and its HTTP calls build a fresh
//! client per request.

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
    /// A call lost its connection (the F51 stale-socket
    /// shape), the one transparent reconnect-and-retry
    /// also failed, and both failures ride along: the
    /// first says why the connection was dropped, the
    /// second why the retry did not recover it (VPP
    /// still down, message absent from the new
    /// instance's table, ...).
    Reconnect {
        name: String,
        first: Box<VppApiError>,
        second: Box<VppApiError>,
    },
}

/// The symbolic name of a retval the agent acts on or
/// an operator is likely to meet, from the pinned
/// tree's `vnet/error.h`; `None` for the rest (the
/// numeric code still prints).
fn retval_name(code: i32) -> Option<&'static str> {
    match code {
        -1 => Some("VNET_API_ERROR_UNSPECIFIED"),
        -6 => Some("VNET_API_ERROR_NO_SUCH_ENTRY"),
        -54 => Some("VNET_API_ERROR_NO_MATCHING_INTERFACE"),
        -65 => Some("VNET_API_ERROR_NO_SUCH_TABLE"),
        -73 => Some("VNET_API_ERROR_INVALID_ARGUMENT"),
        -81 => Some("VNET_API_ERROR_VALUE_EXIST"),
        -116 => Some("VNET_API_ERROR_ENTRY_ALREADY_EXISTS"),
        -126 => Some("VNET_API_ERROR_UNSUPPORTED"),
        -142 => Some("VNET_API_ERROR_ACL_IN_USE_INBOUND"),
        -143 => Some("VNET_API_ERROR_ACL_IN_USE_OUTBOUND"),
        -149 => Some("VNET_API_ERROR_ACL_IN_USE_BY_LOOKUP_CONTEXT"),
        -170 => Some("VNET_API_ERROR_FEATURE_ALREADY_ENABLED"),
        _ => None,
    }
}

/// What a binary-API call is trying to make true, for
/// idempotence classification ([`idempotent_retval`]):
/// the executors converge by re-applying the whole
/// resulting plan, so an add that finds its object
/// already programmed and a delete that finds it
/// already gone are success — but only for the exact
/// (call, intent, retval) combinations the pinned VPP
/// was measured to answer for that situation (F17).
/// Enable / start / attach map to `Add`, disable /
/// stop / detach to `Delete`; replace-style setters
/// are `Set`; one-shot operations (initiate, reset
/// stats) are `Action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallIntent {
    /// Create / enable / start / attach.
    Add,
    /// Delete / disable / stop / detach / clear.
    Delete,
    /// Replace-style setter (re-apply answers 0).
    Set,
    /// One-shot operation, not convergent state.
    Action,
}

/// The (call, intent, retval) combinations that mean
/// "the desired state already holds" and are success,
/// measured against the extracted pinned VPP
/// 27.02-rc0~975-g84d995637 (add, re-add, delete,
/// re-delete per family; F17 probe, 2026-12-14).
/// Every other combination is a real error: in
/// particular a retval that also signals
/// misconfiguration for the same call and intent is
/// never listed (the table-driven audit test in this
/// module enumerates every call the agent makes and
/// the decision for each, including the explicit
/// not-tolerated entries). Notable measured answers
/// behind the table: the NAT44 interface-address and
/// static-mapping adds and the policer add answer
/// -81 `VALUE_EXIST` on re-add (not -116, which only
/// `vrrp_vr_add_del` answers); the classify table
/// delete and the policer-classify detach answer -65
/// `NO_SUCH_TABLE` when already gone (not -6); the
/// IKEv2 profile add/delete answer -1 `UNSPECIFIED`
/// for exists/absent (the call carries only a name,
/// so no other misconfiguration is expressible);
/// `policer_input` detach answers -73 when the
/// interface has a policer-input feature config but
/// this policer is not in it, -6 when the policer
/// itself is gone, and -2 when the interface has no
/// policer-input feature config at all -- the
/// never-attached shape patch 239's detach-before-
/// attach created on every first QoS apply, which
/// tranche 43 then wedged at 502 on apply, re-apply
/// and withdrawal alike (F90 QoS face; the 239 probe
/// had measured only detach-after-detach, -73).
/// All three mean not attached. The -2 also answers
/// a nonexistent sw_if_index, so it is listed only
/// because every agent detach site takes its index
/// from the interface dump immediately before, and
/// the apply side's -2 (and -6) stay real errors:
/// a wrong index still fails the attach that
/// follows. `qos_mark_enable_disable` disable
/// answers -81 on re-disable and -54 when the
/// interface was never marked; both mean marking
/// is off, and -54 is the same partial-apply
/// teardown shape (record written before
/// programming, mark never enabled), so both are
/// listed -- its enable side answers 0 even for a
/// nonexistent index (probed), so no real error is
/// masked there either.
/// `nat44_ed_add_del_output_interface` delete answers
/// -6 when already absent (listed), but its add
/// answers -81 both when the output registration
/// already holds (safe) and when the mutually
/// exclusive feature-out registration holds instead
/// (postrouting absent, F87) -- so the add's -81 is
/// deliberately not listed here; the caller confirms
/// the registration through the
/// `nat44_ed_output_interface_get` readback and
/// recovers the feature-only state explicitly. Calls
/// whose re-apply already answers 0 in VPP (the NAT44
/// feature re-add, the IKEv2 setters, QoS map update/delete, ACL
/// list set/clear, classify session add, the
/// reflexion plugins' replace-style adds) need no
/// entry; the fwabf plugin collapses every error to
/// -73, so its deletes are deliberately not listed —
/// absent is indistinguishable from invalid there.
const IDEMPOTENT_RETVALS: &[(&str, CallIntent, i32)] = &[
    ("nat44_ed_plugin_enable_disable", CallIntent::Add, -170),
    ("nat44_interface_add_del_feature", CallIntent::Delete, -6),
    ("nat44_ed_add_del_output_interface", CallIntent::Delete, -6),
    ("nat44_add_del_interface_addr", CallIntent::Add, -81),
    ("nat44_add_del_interface_addr", CallIntent::Delete, -6),
    ("nat44_add_del_static_mapping", CallIntent::Add, -81),
    ("nat44_add_del_static_mapping", CallIntent::Delete, -6),
    ("nat44_add_del_identity_mapping", CallIntent::Add, -81),
    ("nat44_add_del_identity_mapping", CallIntent::Delete, -6),
    ("ikev2_profile_add_del", CallIntent::Add, -1),
    ("ikev2_profile_add_del", CallIntent::Delete, -1),
    ("vrrp_vr_add_del", CallIntent::Add, -116),
    ("vrrp_vr_add_del", CallIntent::Delete, -6),
    ("vrrp_vr_start_stop", CallIntent::Delete, -6),
    ("policer_add_del", CallIntent::Add, -81),
    ("policer_add_del", CallIntent::Delete, -6),
    ("policer_input", CallIntent::Delete, -73),
    ("policer_input", CallIntent::Delete, -6),
    ("policer_input", CallIntent::Delete, -2),
    ("qos_mark_enable_disable", CallIntent::Delete, -81),
    ("qos_mark_enable_disable", CallIntent::Delete, -54),
    ("classify_add_del_table", CallIntent::Delete, -65),
    ("policer_classify_set_interface", CallIntent::Delete, -65),
    ("acl_del", CallIntent::Delete, -6),
];

/// Whether `retval` from `call` under `intent` means
/// the desired state already holds (convergent
/// re-apply success), per the measured classification
/// table in this module.
pub fn idempotent_retval(call: &str, intent: CallIntent, retval: i32) -> bool {
    IDEMPOTENT_RETVALS.contains(&(call, intent, retval))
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
            VppApiError::Reconnect {
                name,
                first,
                second,
            } => write!(
                f,
                "vpp api call `{name}`: connection lost ({first}); \
                 reconnect and retry failed: {second}"
            ),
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
            VppApiError::Retval { .. }
            | VppApiError::Call { .. }
            | VppApiError::Reconnect { .. } => self,
            other => VppApiError::Call {
                name: name.to_string(),
                source: Box::new(other),
            },
        }
    }

    /// Whether this error is connection-class (F51):
    /// the socket itself is dead or unreachable, so
    /// dropping it, reconnecting once and re-sending
    /// can recover. Retval and protocol errors mean
    /// VPP answered (or is not speaking the protocol)
    /// and are never retried; a timeout means VPP may
    /// be wedged with the request still executing and
    /// is not retried either.
    fn is_connection_error(&self) -> bool {
        match self {
            VppApiError::Io(err) => matches!(
                err.kind(),
                io::ErrorKind::BrokenPipe
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::NotConnected
                    | io::ErrorKind::UnexpectedEof
            ),
            _ => false,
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
    crcs: HashMap<String, String>,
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
            crcs: HashMap::new(),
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

    /// The CRC suffix the server's table assigns to a
    /// base name, once connected. Callers whose wire
    /// layout is pinned to one definition (the
    /// `in_progress` route-v2 family, F60) check it
    /// before sending: a drifted definition must fail
    /// by name, never encode against the wrong layout.
    pub fn message_crc(&self, name: &str) -> Option<&str> {
        self.crcs.get(name).map(String::as_str)
    }

    /// Whether the server's message table carries the
    /// base name `name` — the plugin-presence probe
    /// (F6): a reflexion plugin that is not loaded
    /// registers none of its messages, so presence is
    /// decidable from the table the connect handshake
    /// already fetched, without sending the plugin a
    /// message. Connecting is the only side effect; a
    /// connection failure is an error, not absence.
    ///
    /// The cached table is only as fresh as the
    /// connection it came from (F51): a plugin deployed
    /// with a VPP restart would read absent (or a
    /// removed one present) for as long as the stale
    /// socket went unprobed, so an existing connection
    /// is validated with a `control_ping` round trip
    /// first and a connection-class failure reconnects
    /// once and answers from the new instance's table.
    pub fn has_message(&mut self, name: &str) -> Result<bool, VppApiError> {
        self.with_reconnect(name, |client| {
            if client.stream.is_some() {
                client.call_inner("control_ping", &[])?;
            } else {
                client.ensure_connected()?;
            }
            Ok(client.ids.contains_key(name))
        })
    }

    /// Runs one operation, recovering once from a
    /// connection-class failure (F51): drop the dead
    /// connection, reconnect (fresh handshake, fresh
    /// message table) and re-send exactly once. Any
    /// other failure, and a second failure of any
    /// class, surfaces named -- the second-failure
    /// error carries both causes. The connection is
    /// dropped after any final failure, so the next
    /// operation starts from a fresh connect rather
    /// than a half-dead socket.
    fn with_reconnect<T>(
        &mut self,
        name: &str,
        mut op: impl FnMut(&mut Self) -> Result<T, VppApiError>,
    ) -> Result<T, VppApiError> {
        match op(self) {
            Ok(value) => Ok(value),
            Err(first) if first.is_connection_error() => {
                self.drop_connection();
                match op(self) {
                    Ok(value) => Ok(value),
                    Err(second) => {
                        self.drop_connection();
                        Err(VppApiError::Reconnect {
                            name: name.to_string(),
                            first: Box::new(first),
                            second: Box::new(second),
                        })
                    }
                }
            }
            Err(err) => {
                self.drop_connection();
                Err(err.named(name))
            }
        }
    }

    fn id(&self, name: &str) -> Result<u16, VppApiError> {
        self.ids.get(name).copied().ok_or_else(|| {
            VppApiError::Protocol(format!("message {name} not in the server's table"))
        })
    }

    /// Opens the connection and runs the
    /// `sockclnt_create` handshake. A failed handshake
    /// leaves no half-open stream behind: `stream` is
    /// `Some` only once the message table is the
    /// connected instance's (F51).
    fn connect(&mut self) -> Result<(), VppApiError> {
        let result = self.connect_inner();
        if result.is_err() {
            self.drop_connection();
        }
        result
    }

    fn connect_inner(&mut self) -> Result<(), VppApiError> {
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
        let mut crcs = HashMap::new();
        for _ in 0..count {
            let index = r.u16()?;
            let raw_name = r.fixed_string(64)?;
            // Table names are "<name>_<crc>"; the base
            // name is everything before the last '_'.
            let (base, crc) = match raw_name.rsplit_once('_') {
                Some((base, crc)) => (base.to_string(), crc.to_string()),
                None => (raw_name, String::new()),
            };
            crcs.insert(base.clone(), crc);
            ids.insert(base, index);
        }
        if ids.get("sockclnt_create") != Some(&SOCKCLNT_CREATE) {
            return Err(VppApiError::Protocol(
                "the server's table does not place sockclnt_create at 15".into(),
            ));
        }
        self.ids = ids;
        self.crcs = crcs;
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
        self.crcs.clear();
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
        self.with_reconnect(name, |client| client.call_inner(name, body))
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
        self.with_reconnect(name, |client| {
            client
                .dump_inner(name, details_name, body, false)
                .map(|(rows, _reply_cursor)| rows)
        })
    }

    /// One get-style stream (`nat44_ed_output_interface_get`,
    /// F87/F89): like [`dump`](Self::dump), but the
    /// server also sends a `{name}_reply` carrying
    /// `{i32 retval, u32 cursor}` after the details
    /// rows. The reply's retval is checked when it
    /// arrives and its cursor is returned beside the
    /// rows (`None` when no reply arrived or it
    /// carried no cursor field), so a cursor-paged
    /// get can continue from it; the terminating
    /// `control_ping` still bounds the stream, so a
    /// server whose table carries no such reply (or
    /// never sends one) is read the same way.
    pub fn dump_with_reply(
        &mut self,
        name: &str,
        details_name: &str,
        body: &[u8],
    ) -> Result<(Vec<Vec<u8>>, Option<u32>), VppApiError> {
        self.with_reconnect(name, |client| {
            client.dump_inner(name, details_name, body, true)
        })
    }

    fn dump_inner(
        &mut self,
        name: &str,
        details_name: &str,
        body: &[u8],
        with_reply: bool,
    ) -> Result<(Vec<Vec<u8>>, Option<u32>), VppApiError> {
        self.ensure_connected()?;
        let dump_id = self.id(name)?;
        let details_id = self.id(details_name)?;
        let reply_id = if with_reply {
            self.ids.get(&format!("{name}_reply")).copied()
        } else {
            None
        };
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
        let mut reply_cursor = None;
        loop {
            let frame = self.recv_frame()?;
            let got = BeReader::message_id(&frame)?;
            if Some(got) == reply_id {
                // The get reply: {id, context, retval,
                // cursor} (F89: the cursor field is part
                // of the defined reply; a short reply
                // without it reads as no continuation).
                // A nonzero retval is the readback
                // failing, named like any call error.
                check_retval(name, &frame, 6)?;
                reply_cursor = frame
                    .get(10..14)
                    .map(|raw| u32::from_be_bytes(raw.try_into().unwrap()));
                continue;
            }
            if got == ping_reply_id {
                let mut r = BeReader::new(&frame);
                let _id = r.u16()?;
                let ctx = r.u32()?;
                if ctx != context {
                    return Err(VppApiError::Protocol(format!(
                        "{name}: control_ping_reply for context {ctx}, expected {context}"
                    )));
                }
                return Ok((out, reply_cursor));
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
        /// A nonstandard reply payload: the bytes
        /// after the `{u16 id, u32 context}` header
        /// (e.g. `acl_add_replace`'s
        /// `{acl_index, retval}`, `classify_table_ids`'
        /// `{retval, count, ids}`).
        Reply(Vec<u8>),
        /// A dump's detail payloads, each the bytes
        /// after the `{u16 id, u32 context}` header.
        Details(Vec<Vec<u8>>),
        /// A get-style stream's detail payloads (the
        /// details message is the request name with
        /// `_get` replaced by `_details`), followed by
        /// the `{name}_reply` retval 0 and reply
        /// cursor `u32::MAX` -- the exhausted shape
        /// the pinned VPP answers (F87/F89).
        GetDetails(Vec<Vec<u8>>),
        /// Like `GetDetails`, with an explicit reply
        /// cursor: a continuation point the caller
        /// must re-issue from (F89).
        GetDetailsPage(Vec<Vec<u8>>, u32),
        /// Close the connection without replying: the
        /// peer died mid-call (F51).
        Drop,
    }

    type FakeHandler = dyn FnMut(&str, &[u8]) -> FakeAction + Send;
    /// The recorded `(name, body)` calls.
    pub type Received = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    pub struct FakeVpp {
        pub path: PathBuf,
        pub received: Received,
        /// Accepted connections so far (F51: a
        /// transparent reconnect is a second one; a
        /// non-retried error stays at one).
        connections: Arc<AtomicU32>,
        /// Clones of the accepted streams, so a test
        /// can kill the client's connection under it
        /// (the VPP-restart shape, F51) while the
        /// listener keeps serving as the new instance.
        streams: Arc<Mutex<Vec<UnixStream>>>,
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
            let connections = Arc::new(AtomicU32::new(0));
            let streams: Arc<Mutex<Vec<UnixStream>>> = Arc::new(Mutex::new(Vec::new()));
            let (ids, log, handler) = (Arc::new(ids), received.clone(), handler);
            let (count, registry) = (connections.clone(), streams.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { break };
                    count.fetch_add(1, Ordering::SeqCst);
                    if let Ok(clone) = stream.try_clone() {
                        registry.lock().unwrap().push(clone);
                    }
                    let (ids, log, handler) = (ids.clone(), log.clone(), handler.clone());
                    std::thread::spawn(move || serve(stream, &ids, &log, &handler));
                }
            });
            FakeVpp {
                path,
                received,
                connections,
                streams,
            }
        }

        /// Accepted connections so far.
        pub fn connections(&self) -> u32 {
            self.connections.load(Ordering::SeqCst)
        }

        /// Kills every accepted connection (the
        /// VPP-restart shape, F51): the client's cached
        /// socket is stale, the listener serves the
        /// reconnect as the new instance.
        pub fn drop_connections(&self) {
            for stream in self.streams.lock().unwrap().drain(..) {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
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
                FakeAction::Reply(payload) => {
                    let mut reply = super::BeWriter::default();
                    reply.u16(ids[&format!("{name}_reply")]);
                    reply.u32(context);
                    reply.bytes(&payload);
                    write_frame(&mut stream, &reply.0);
                }
                FakeAction::Drop => {
                    // Shutdown, not just return: the
                    // registry's clone would otherwise
                    // keep the socket open and the client
                    // would see a read timeout, not EOF.
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    return;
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
                FakeAction::GetDetails(rows) => {
                    let details = format!("{}_details", name.trim_end_matches("_get"));
                    for row in rows {
                        let mut reply = super::BeWriter::default();
                        reply.u16(ids[&details]);
                        reply.u32(context);
                        reply.bytes(&row);
                        write_frame(&mut stream, &reply.0);
                    }
                    let mut reply = super::BeWriter::default();
                    reply.u16(ids[&format!("{name}_reply")]);
                    reply.u32(context);
                    reply.u32(0);
                    reply.u32(u32::MAX);
                    write_frame(&mut stream, &reply.0);
                }
                FakeAction::GetDetailsPage(rows, cursor) => {
                    let details = format!("{}_details", name.trim_end_matches("_get"));
                    for row in rows {
                        let mut reply = super::BeWriter::default();
                        reply.u16(ids[&details]);
                        reply.u32(context);
                        reply.bytes(&row);
                        write_frame(&mut stream, &reply.0);
                    }
                    let mut reply = super::BeWriter::default();
                    reply.u16(ids[&format!("{name}_reply")]);
                    reply.u32(context);
                    reply.u32(0);
                    reply.u32(cursor);
                    write_frame(&mut stream, &reply.0);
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

    /// The F17 systematic audit: every binary-API call
    /// the agent makes (realtarget + fwabf families;
    /// the dumps — `sw_interface_dump`,
    /// `af_packet_dump`, `reflexion_lannat_*_dump`,
    /// `fwabf_*_dump` — are read-only and carry no
    /// retval), the intents it is made under, and the
    /// retvals classified as already-in-desired-state
    /// for each. Decisions are from the pinned-tree
    /// probe (add / re-add / delete / re-delete) unless
    /// the reason says source-read (the reflexion
    /// plugins, which are not in the extracted tree).
    /// An empty list is an explicit not-tolerated
    /// decision, with its reason.
    #[test]
    fn idempotence_audit_covers_every_call() {
        use CallIntent::{Action, Add, Delete, Set};
        // (call, intent, tolerated retvals, reason)
        let audit: &[(&str, CallIntent, &[i32], &str)] = &[
            (
                "nat44_ed_plugin_enable_disable",
                Add,
                &[-170],
                "re-enable answers -170 (F16)",
            ),
            (
                "nat44_interface_add_del_feature",
                Add,
                &[],
                "re-add answers 0; -81 means the output \
                 registration holds instead (F87), a real \
                 conflict, never success",
            ),
            (
                "nat44_interface_add_del_feature",
                Delete,
                &[-6],
                "re-delete answers -6; cross delete does \
                 not clear the output registration (F87)",
            ),
            (
                "nat44_ed_add_del_output_interface",
                Add,
                &[],
                "-81 is ambiguous (F87): output already \
                 registered (safe) or feature-only state \
                 (postrouting absent); success only via \
                 the nat44_ed_output_interface_get \
                 readback in the caller, never blind",
            ),
            (
                "nat44_ed_add_del_output_interface",
                Delete,
                &[-6],
                "re-delete answers -6; cross delete does \
                 not clear the feature registration (F87)",
            ),
            (
                "nat44_add_del_interface_addr",
                Add,
                &[-81],
                "re-add answers -81 VALUE_EXIST (F17)",
            ),
            (
                "nat44_add_del_interface_addr",
                Delete,
                &[-6],
                "re-delete answers -6",
            ),
            (
                "nat44_add_del_static_mapping",
                Add,
                &[-81],
                "re-add answers -81, both mapping forms",
            ),
            (
                "nat44_add_del_static_mapping",
                Delete,
                &[-6],
                "re-delete answers -6",
            ),
            (
                "nat44_add_del_identity_mapping",
                Add,
                &[-81],
                "re-add answers -81 VALUE_EXIST (F24 probe)",
            ),
            (
                "nat44_add_del_identity_mapping",
                Delete,
                &[-6],
                "re-delete answers -6 (F24 probe)",
            ),
            (
                "ikev2_profile_add_del",
                Add,
                &[-1],
                "exists answers -1 UNSPECIFIED; name-only call",
            ),
            (
                "ikev2_profile_add_del",
                Delete,
                &[-1],
                "absent answers -1 UNSPECIFIED; name-only call",
            ),
            (
                "ikev2_profile_set_auth",
                Set,
                &[],
                "re-set answers 0; -1 is a missing profile",
            ),
            (
                "ikev2_profile_set_id",
                Set,
                &[],
                "re-set answers 0; error is a missing profile",
            ),
            (
                "ikev2_profile_set_ts",
                Set,
                &[],
                "re-set answers 0; error is a missing profile",
            ),
            (
                "ikev2_set_tunnel_interface",
                Set,
                &[],
                "re-set answers 0; error is a missing profile",
            ),
            (
                "ikev2_set_responder",
                Set,
                &[],
                "re-set answers 0; error is a missing profile",
            ),
            (
                "ikev2_set_ike_transforms",
                Set,
                &[],
                "re-set answers 0; error is a missing profile",
            ),
            (
                "ikev2_set_esp_transforms",
                Set,
                &[],
                "re-set answers 0; error is a missing profile",
            ),
            (
                "ikev2_set_sa_lifetime",
                Set,
                &[],
                "re-set answers 0; error is a missing profile",
            ),
            (
                "ikev2_set_local_key",
                Set,
                &[],
                "re-set answers 0 (reloads the key file); \
                 a missing/unparseable key file is a real \
                 error -- not probed live yet, P6-13b leg",
            ),
            (
                "ikev2_initiate_sa_init",
                Action,
                &[],
                "one-shot; -1 is an incomplete/missing profile",
            ),
            (
                "vrrp_vr_add_del",
                Add,
                &[-116],
                "re-add answers -116 ENTRY_ALREADY_EXISTS",
            ),
            ("vrrp_vr_add_del", Delete, &[-6], "re-delete answers -6"),
            (
                "vrrp_vr_start_stop",
                Add,
                &[],
                "re-start answers 0; -6 start-absent is real",
            ),
            (
                "vrrp_vr_start_stop",
                Delete,
                &[-6],
                "stop of an absent VR answers -6 (re-stop is 0)",
            ),
            (
                "policer_add_del",
                Add,
                &[-81],
                "re-add answers -81 (not -116); appid recreates on it",
            ),
            ("policer_add_del", Delete, &[-6], "re-delete answers -6"),
            (
                "policer_input",
                Add,
                &[],
                "re-apply answers 0; -6 is a missing policer",
            ),
            (
                "policer_input",
                Delete,
                &[-73, -6, -2],
                "re-detach -73, policer gone -6, no feature config (never attached) -2: not attached any way; index is dump-proven at every detach site and attach -2 stays real",
            ),
            ("qos_egress_map_update", Set, &[], "re-update answers 0"),
            (
                "qos_egress_map_delete",
                Delete,
                &[],
                "delete of an absent map answers 0",
            ),
            ("qos_mark_enable_disable", Add, &[], "re-enable answers 0"),
            (
                "qos_mark_enable_disable",
                Delete,
                &[-81, -54],
                "re-disable -81, never-marked -54: marking off either way (partial-apply teardown)",
            ),
            (
                "classify_add_del_table",
                Add,
                &[],
                "duplicate mask creates a second table (0)",
            ),
            (
                "classify_add_del_table",
                Delete,
                &[-65],
                "re-delete answers -65 NO_SUCH_TABLE (not -6)",
            ),
            (
                "classify_add_del_session",
                Add,
                &[],
                "re-add answers 0; the agent never deletes sessions",
            ),
            (
                "policer_classify_set_interface",
                Add,
                &[],
                "re-attach answers 0; error is a missing table",
            ),
            (
                "policer_classify_set_interface",
                Delete,
                &[-65],
                "re-detach answers -65",
            ),
            (
                "acl_add_replace",
                Add,
                &[],
                "create always allocates a new index",
            ),
            (
                "acl_add_replace",
                Set,
                &[],
                "replace by recorded index; -6 is a stale index, recreated fresh (F19 audit)",
            ),
            (
                "acl_interface_set_acl_list",
                Set,
                &[],
                "re-set of the same list answers 0",
            ),
            (
                "acl_interface_set_acl_list",
                Delete,
                &[],
                "re-clear answers 0",
            ),
            (
                "acl_del",
                Delete,
                &[-6],
                "re-delete answers -6; deleting an applied ACL answers -142 \
                 ACL_IN_USE_INBOUND (F83), never classified — detach first",
            ),
            (
                "cli_inband",
                Action,
                &[],
                "read-only CLI readback (F36 binding verify); an error is real",
            ),
            (
                "classify_table_ids",
                Action,
                &[],
                "read-only existence probe (F19 audit); an error is real",
            ),
            (
                "reflexion_lannat_action_add_del",
                Set,
                &[],
                "source-read: add replaces the whole array",
            ),
            (
                "reflexion_lannat_action_add_del",
                Delete,
                &[],
                "source-read: delete is clear-all, answers 0",
            ),
            (
                "reflexion_lannat_attach_detach_match_acls",
                Add,
                &[],
                "source-read: attach replaces the list",
            ),
            (
                "reflexion_lannat_attach_detach_match_acls",
                Delete,
                &[],
                "source-read: detach clears; -73 is a bad index",
            ),
            (
                "fwabf_link_add_del",
                Add,
                &[],
                "source-read: plugin add is replace/idempotent",
            ),
            (
                "fwabf_link_add_del",
                Delete,
                &[],
                "source-read: absent collapses to -73, as does invalid",
            ),
            (
                "fwabf_link6_add_del",
                Add,
                &[],
                "source-read: plugin add is replace/idempotent",
            ),
            (
                "fwabf_link6_add_del",
                Delete,
                &[],
                "source-read: absent collapses to -73, as does invalid",
            ),
            (
                "fwabf_policy_add_del",
                Add,
                &[],
                "source-read: plugin add is replace/idempotent",
            ),
            (
                "fwabf_policy_add_del",
                Delete,
                &[],
                "source-read: absent collapses to -73, as does invalid",
            ),
            (
                "fwabf_attach_add_del",
                Add,
                &[],
                "source-read: re-attach answers 0 in the plugin",
            ),
            (
                "fwabf_attach_add_del",
                Delete,
                &[],
                "source-read: not-attached collapses to -73, as does invalid",
            ),
            (
                "fwabf_attach6_add_del",
                Add,
                &[],
                "source-read: re-attach answers 0 in the plugin",
            ),
            (
                "fwabf_attach6_add_del",
                Delete,
                &[],
                "source-read: not-attached collapses to -73, as does invalid",
            ),
            (
                "fwabf_quality_set",
                Set,
                &[],
                "source-read: setter; -73 is a real rejection",
            ),
            (
                "fwabf_quality_requirements_set",
                Set,
                &[],
                "source-read: setter; -73 is a real rejection",
            ),
            (
                "fwabf_policy_quality_requirements_set",
                Set,
                &[],
                "source-read: set/clear; -73 is a real rejection",
            ),
            (
                "fwabf_policy_reset_stats",
                Action,
                &[],
                "source-read: one-shot; absent policy is real",
            ),
            (
                "fwabf_policy6_reset_stats",
                Action,
                &[],
                "source-read: one-shot; absent policy is real",
            ),
            (
                "fwabf_label_reset_stats",
                Action,
                &[],
                "source-read: one-shot; absent label is real",
            ),
            (
                "fwabf_label6_reset_stats",
                Action,
                &[],
                "source-read: one-shot; absent label is real",
            ),
        ];
        // Every candidate retval the audit considered,
        // plus 0 (success is check_retval's business,
        // never a tolerated error).
        let candidates = [0, -1, -6, -54, -65, -73, -81, -116, -126, -170];
        for (call, intent, tolerated, reason) in audit {
            assert!(!reason.is_empty(), "{call} {intent:?} needs a reason");
            for code in candidates {
                assert_eq!(
                    idempotent_retval(call, *intent, code),
                    tolerated.contains(&code),
                    "{call} {intent:?} retval {code}: {reason}"
                );
            }
        }
        // The classification table carries no entry the
        // audit does not enumerate.
        for (call, intent, code) in IDEMPOTENT_RETVALS {
            assert!(
                audit.iter().any(|(c, i, tolerated, _)| {
                    c == call && i == intent && tolerated.contains(code)
                }),
                "unaudited classification {call} {intent:?} {code}"
            );
        }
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

    #[test]
    fn stale_socket_reconnects_once_and_the_first_call_succeeds() {
        // F51, the tranche-19 shape: the client holds a
        // connection, VPP restarts under it (the fake
        // kills the accepted connection and keeps
        // listening as the new instance), and the FIRST
        // call afterwards must succeed -- pre-fix it
        // failed with Broken pipe and only the second
        // apply recovered.
        use test_support::{FakeAction, FakeVpp};
        let fake = FakeVpp::start(&["known_call"], |_, _| FakeAction::Retval(0));
        let mut client = VppApiClient::new(fake.path.clone(), "test");
        let reply = client.call("known_call", &[1]).unwrap();
        check_retval("known_call", &reply, 6).unwrap();
        assert_eq!(fake.connections(), 1);
        fake.drop_connections();
        let reply = client.call("known_call", &[2]).unwrap();
        check_retval("known_call", &reply, 6).unwrap();
        // Exactly one reconnect, and the re-sent call is
        // the one the new instance received.
        assert_eq!(fake.connections(), 2);
        assert_eq!(
            fake.call_names(),
            vec!["known_call".to_string(), "known_call".to_string()]
        );
        // The recovered connection is then reused, not
        // reconnected per call.
        client.call("known_call", &[3]).unwrap();
        assert_eq!(fake.connections(), 2);
    }

    #[test]
    fn stale_socket_dump_and_presence_probe_reconnect_once() {
        // F51 same shape on the other two operations:
        // a dump re-sends on the new connection, and
        // the presence probe validates its cached table
        // against the live connection instead of
        // answering from the dead instance's table.
        use test_support::{FakeAction, FakeVpp};
        let fake = FakeVpp::start(&["known_call", "thing_dump", "thing_details"], |name, _| {
            if name == "thing_dump" {
                FakeAction::Details(vec![vec![9, 9]])
            } else {
                FakeAction::Retval(0)
            }
        });
        let mut client = VppApiClient::new(fake.path.clone(), "test");
        assert!(client.has_message("known_call").unwrap());
        assert!(!client.has_message("absent_call").unwrap());
        assert_eq!(fake.connections(), 1);
        fake.drop_connections();
        assert!(client.has_message("known_call").unwrap());
        assert_eq!(fake.connections(), 2);
        fake.drop_connections();
        let rows = client.dump("thing_dump", "thing_details", &[]).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(fake.connections(), 3);
    }

    #[test]
    fn second_connection_failure_surfaces_named_with_both_causes() {
        // F51: the peer dies on every call, so the one
        // reconnect-and-retry also fails. The error
        // names the call and carries both failures, and
        // exactly one retry happened (two connections,
        // two received calls -- not a retry loop).
        use test_support::{FakeAction, FakeVpp};
        let fake = FakeVpp::start(&["known_call"], |_, _| FakeAction::Drop);
        let mut client = VppApiClient::new(fake.path.clone(), "test");
        let err = client.call("known_call", &[]).unwrap_err();
        let text = err.to_string();
        assert!(text.contains("known_call"), "{text}");
        assert!(text.contains("connection lost"), "{text}");
        assert!(text.contains("reconnect and retry failed"), "{text}");
        assert_eq!(fake.connections(), 2);
        assert_eq!(fake.call_names().len(), 2);
    }

    #[test]
    fn non_connection_errors_are_not_retried() {
        // F51 retry boundary: a retval answer and a
        // protocol error (message absent from the
        // server's table) are VPP's answer, not a dead
        // socket -- no reconnect, no re-send.
        use test_support::{FakeAction, FakeVpp};
        let fake = FakeVpp::start(&["known_call"], |_, _| FakeAction::Retval(-73));
        let mut client = VppApiClient::new(fake.path.clone(), "test");
        let reply = client.call("known_call", &[]).unwrap();
        let err = check_retval("known_call", &reply, 6).unwrap_err();
        assert_eq!(err.retval_code(), Some(-73));
        assert_eq!(fake.connections(), 1);
        assert_eq!(fake.call_names().len(), 1);
        let err = client.call("missing_call", &[]).unwrap_err();
        assert!(err.to_string().contains("missing_call"), "{err}");
        assert_eq!(fake.connections(), 1);
        assert_eq!(fake.call_names().len(), 1);
    }

    #[test]
    fn connection_error_classification_is_exact() {
        // F51: only the connection class retries. A
        // timeout (wedged VPP, request possibly still
        // executing) and other I/O errors do not.
        for kind in [
            io::ErrorKind::BrokenPipe,
            io::ErrorKind::ConnectionReset,
            io::ErrorKind::ConnectionAborted,
            io::ErrorKind::ConnectionRefused,
            io::ErrorKind::NotConnected,
            io::ErrorKind::UnexpectedEof,
        ] {
            assert!(
                VppApiError::Io(io::Error::from(kind)).is_connection_error(),
                "{kind:?} must be connection-class"
            );
        }
        for kind in [
            io::ErrorKind::TimedOut,
            io::ErrorKind::WouldBlock,
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::InvalidData,
        ] {
            assert!(
                !VppApiError::Io(io::Error::from(kind)).is_connection_error(),
                "{kind:?} must not be retried"
            );
        }
        assert!(!VppApiError::Protocol("x".into()).is_connection_error());
        assert!(!VppApiError::Retval {
            call: "x".into(),
            code: -73
        }
        .is_connection_error());
    }
}
