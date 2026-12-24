// SPDX-License-Identifier: AGPL-3.0-or-later
//! The multilink quality monitor (ML-07): the producer side
//! of the per-interface quality values that ml-core and the
//! fwabf plug-in consume through
//! [`FwabfTransport::set_quality`]. Until this module, that
//! consumer chain was complete but had no production caller:
//! quality values only changed when an external caller fed
//! them.
//!
//! The model is the original agent's two monitors
//! (`fwwan_monitor.py`, `fwtunnel_stats.py`), measured from
//! the reference sources:
//!
//! - one ICMP echo probe per link per 1-second tick, with a
//!   1000 ms timeout (the original shells out to
//!   `fping -C 1 -t 1000`; this implementation hand-rolls the
//!   probe over a raw socket instead — see [`IcmpProbe`]);
//! - a sliding loss window per link: 30 samples for tunnels,
//!   20 for WAN links, loss = the window's failure rate;
//! - RTT smoothed as an EWMA with divisor 16
//!   (`rtt += (sample - rtt) / 16`, the original's
//!   `APPROX_FACTOR`); the first successful sample seeds the
//!   EWMA outright, as in the original;
//! - values are fed to the dataplane only on change:
//!   Δloss ≥ 1 point or ΔRTT ≥ 30 ms against the last fed
//!   values (the original's hysteresis), **plus always on a
//!   link's first cycle** — an un-probed interface reads as
//!   perfect quality (all zeros) to ml-core, so a link that
//!   was never fed would silently win every quality
//!   selection — **and re-fed unconditionally every
//!   [`REFEED_TICKS`] ticks**: the hysteresis record is
//!   agent-side, so a VPP restart under a running agent
//!   resets the plugin's quality values to perfect while
//!   the tracker believes its last feed still stands, and
//!   without the periodic re-feed nothing would correct
//!   that until the measured values happened to cross a
//!   hysteresis threshold (the dump-reconcile audit,
//!   design `phase5-multilink-dump-reconcile`).
//!
//! Probe targets come from the persisted
//! [`MultilinkState::links`]: a tunnel link (`tunnel-<id>`
//! plan key) probes its `next_hop` (the peer loopback), a
//! WAN link probes its `next_hop` (the gateway), and a
//! dual-stack WAN's IPv6 link (`{dev_id}#v6`, F57) probes
//! its `gateway6` as a separate target feeding the
//! per-family quality slot -- the two families' samples
//! never overwrite each other. A link-local `gateway6`
//! is probed with the interface as scope (the kernel
//! name on kernel-family planes, the linux-cp host name
//! resolved from the applied plan on VPP planes). A link
//! whose next hop is `0.0.0.0` or unparseable has nothing to
//! probe and is skipped. The monitor only runs while some
//! applied policy carries a `link-quality` group — the
//! original feeds only while its quality-rule count is
//! non-zero.
//!
//! Two conscious deviations from the original, recorded in
//! the multilink design document (section 2.4):
//!
//! 1. **Jitter is real.** The original always feeds
//!    `jitter 0`, which makes the G.1010 jitter bound in the
//!    policy table dead. This monitor estimates jitter with
//!    the RFC 3550 estimator (probes leave at a fixed 1 s
//!    interval, so the send-side difference is constant and
//!    the estimator runs on successive RTT differences) and
//!    feeds the estimate with every feed. The feed *trigger*
//!    stays the original's (loss / RTT hysteresis); jitter
//!    rides along.
//! 2. **A failed probe never touches the EWMA.** The
//!    original's WAN monitor folds a failed probe's 0 ms
//!    into its RTT EWMA, dragging the reported delay toward
//!    zero exactly while the link is failing. Unified with
//!    the tunnel side's usable behaviour here: a failure
//!    adds one drop point to the loss window and nothing
//!    else.
//!
//! The loss window starts empty (the original's tunnel
//! side; its WAN side pre-fills with successes — not
//! reproduced), so early loss values are coarse: the first
//! failure reads 100 % until more samples land. That is the
//! honest value for the samples taken, and the first-cycle
//! feed makes sure it is what the plug-in sees.
//!
//! Everything except [`IcmpProbe`] is pure logic over the
//! [`ProbeTransport`] / [`QualityFeed`] seams and is unit
//! tested against fakes. The ICMP transport itself is
//! code-reviewed only: this sandbox has no real tunnel peer
//! and raw sockets are not exercisable here. Live probing
//! against a real tunnel peer, re-selection under real
//! traffic, the coexistence of the feeder's second
//! binary-API connection with the target's, and dual-WAN
//! source binding (the original binds `fping -I <dev>`;
//! this probe does not bind a source device) all remain
//! with ML-01 / Phase 6 on the user's VM.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::applier::Applier;
use crate::fwabf::{ApiTransport, CliTransport, FwabfTransport};
use crate::multilink::MultilinkState;

/// The probe tick: one probe per link per second (the
/// original monitors run on their thread's 1 s tick).
pub const TICK: Duration = Duration::from_secs(1);

/// Per-probe timeout (the original's
/// `WAN_MONITOR_PROBE_TIMEOUT`, also the tunnel default).
pub const PROBE_TIMEOUT: Duration = Duration::from_millis(1000);

/// The DSCP the probe socket marks its echo requests
/// with: CS6 (48), the network-control codepoint —
/// the control-signaling queue's conventional rewrite.
/// ED-18a step 3 (design section 3.8) checked this:
/// the probe previously set no TOS/traffic-class at
/// all, so on a shaped WAN (the hybrid plane's tc HTB
/// tree, or the kernel plane's) probes carried DSCP 0
/// and queued in the best-effort/default class behind
/// bulk data — measurement reporting the queue, not
/// the path. The socket now marks CS6 at origin. Two
/// bounds are recorded, not hidden: the
/// control-signaling queue's rewrite is
/// policy-configured, so a policy rewriting it to
/// something other than CS6 does not capture the
/// probes (they land in the default class); and
/// whether VPP's qos egress mark preserves a
/// locally-originated probe's DSCP at WAN egress, or
/// rewrites it from the packet's QoS metadata, is a
/// live question for ED-18a.3 — translation cannot
/// prove it.
pub const PROBE_DSCP: u32 = 48;

/// Sliding-window size for tunnel links
/// (`fwtunnel_stats.WINDOW_SIZE`).
pub const TUNNEL_WINDOW: usize = 30;

/// Sliding-window size for WAN links
/// (`WAN_MONITORING_WINDOW_SIZE`).
pub const WAN_WINDOW: usize = 20;

/// EWMA divisor for RTT and jitter smoothing (the
/// original's `APPROX_FACTOR`).
pub const EWMA_DIVISOR: f64 = 16.0;

/// Feed trigger: loss moved at least this many points
/// (the original's `HYSTERESIS_LOSS`).
pub const HYSTERESIS_LOSS_PTS: f64 = 1.0;

/// Feed trigger: RTT moved at least this many
/// milliseconds (the original's `HYSTERESIS_DELAY`).
pub const HYSTERESIS_DELAY_MS: f64 = 30.0;

/// Unconditional re-feed interval, in probe ticks (one
/// tick per second): bounds how long a dataplane-side
/// quality reset (a VPP restart under a running agent)
/// can leave the plugin reading perfect quality for a
/// link whose measured values sit inside the hysteresis
/// band. One `set_quality` per link per minute is
/// negligible against the one-probe-per-second cost the
/// monitor already pays.
pub const REFEED_TICKS: u32 = 60;

// ----------------------------------------------------------------
// The probe seam.
// ----------------------------------------------------------------

/// One ICMP echo probe. `Some(rtt)` when a reply arrived
/// within `timeout`, `None` on no reply, timeout, or any
/// probe error (a broken probe path reads as loss, exactly
/// as a failed `fping` did in the original). The target's
/// family selects ICMP or ICMPv6 (the ML-02 extension:
/// IPv6 tunnel peers are probed with ICMPv6 echo).
pub trait ProbeTransport: Send {
    /// Probes `target` once. `scope` names the host
    /// interface a link-local IPv6 target is reached
    /// through (its zone); ignored for other targets.
    fn probe(&mut self, target: IpAddr, scope: Option<&str>, timeout: Duration)
        -> Option<Duration>;
}

/// The production probe: hand-rolled ICMP echo over a raw
/// socket (`socket2`), no external `fping`. Needs
/// `CAP_NET_RAW` (the daemon runs privileged, as the
/// original did). One socket per probe: at one probe per
/// link per second the cost is irrelevant, and a transient
/// socket failure can never wedge a cached socket.
pub struct IcmpProbe {
    identifier: u16,
    sequence: u16,
}

impl IcmpProbe {
    /// A probe whose ICMP identifier is this process's PID
    /// (the usual ping convention).
    pub fn new() -> Self {
        IcmpProbe {
            identifier: (std::process::id() & 0xFFFF) as u16,
            sequence: 0,
        }
    }
}

impl Default for IcmpProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl ProbeTransport for IcmpProbe {
    fn probe(
        &mut self,
        target: IpAddr,
        scope: Option<&str>,
        timeout: Duration,
    ) -> Option<Duration> {
        use socket2::{Domain, Protocol, SockAddr, Socket, Type};
        self.sequence = self.sequence.wrapping_add(1);
        let sequence = self.sequence;
        // The two families differ in the socket, the
        // request's type/checksum handling and the reply
        // framing: a raw ICMPv4 socket delivers the whole
        // IPv4 packet (and the request's checksum is ours
        // to compute), while a raw ICMPv6 socket delivers
        // the ICMPv6 message only and the kernel computes
        // its checksum (the pseudo-header needs the
        // addresses, which the kernel owns) — the request
        // leaves the checksum field zero.
        let (socket, packet, dest): (Socket, Vec<u8>, SockAddr) = match target {
            IpAddr::V4(target) => (
                Socket::new(Domain::IPV4, Type::RAW, Some(Protocol::ICMPV4)).ok()?,
                build_echo_request(self.identifier, sequence, &[0u8; 24]),
                std::net::SocketAddrV4::new(target, 0).into(),
            ),
            IpAddr::V6(target) => {
                // A link-local gateway6 (F57) is only
                // reachable through its interface: the
                // scope (zone) is that interface's index.
                // Without a resolvable scope the probe
                // cannot leave, and reads as loss -- the
                // honest value, never a guess at another
                // interface's gateway.
                let scope_id = if target.is_unicast_link_local() {
                    interface_index(scope?)?
                } else {
                    0
                };
                (
                    Socket::new(Domain::IPV6, Type::RAW, Some(Protocol::ICMPV6)).ok()?,
                    build_echo_request6(self.identifier, sequence, &[0u8; 24]),
                    std::net::SocketAddrV6::new(target, 0, 0, scope_id).into(),
                )
            }
        };
        // Bind to the named host device when it exists
        // (F60): the original binds `fping -I <dev>`, and
        // per-WAN verdicts are only truthful when the
        // probe cannot egress another link. A scope that
        // is not a host netdev (a VPP name, a tunnel
        // routing host without a device) leaves the probe
        // unbound, as before; callers that actuate on the
        // verdict check bindability themselves.
        if let Some(device) = scope {
            if std::path::Path::new("/sys/class/net").join(device).exists() {
                socket.bind_device(Some(device.as_bytes())).ok()?;
            }
        }
        // Mark the probe with the control-signaling
        // DSCP (see `PROBE_DSCP`): a shaped WAN must
        // not queue measurement behind bulk data. A
        // marking failure reads as a failed probe,
        // like every other socket error here — never
        // an unmarked probe pretending to measure the
        // path.
        mark_probe_socket(&socket, target).ok()?;
        socket.send_to(&packet, &dest).ok()?;
        let started = Instant::now();
        let deadline = started + timeout;
        let mut raw = [std::mem::MaybeUninit::<u8>::uninit(); 2048];
        loop {
            let remaining = deadline.checked_duration_since(Instant::now())?;
            socket.set_read_timeout(Some(remaining)).ok()?;
            match socket.recv(&mut raw) {
                Ok(n) => {
                    // SAFETY: the first `n` bytes were just
                    // written by the kernel into `raw`.
                    let bytes: &[u8] =
                        unsafe { std::slice::from_raw_parts(raw.as_ptr().cast::<u8>(), n) };
                    let matched = match target {
                        IpAddr::V4(_) => is_echo_reply(bytes, self.identifier, sequence),
                        IpAddr::V6(_) => is_echo_reply6(bytes, self.identifier, sequence),
                    };
                    if matched {
                        return Some(started.elapsed());
                    }
                    // Some other ICMP packet (or another
                    // prober's reply): keep waiting until
                    // the deadline.
                }
                Err(_) => return None,
            }
        }
    }
}

/// The kernel interface index of `name` (the IPv6
/// scope/zone ID), from sysfs; `None` when no such host
/// interface exists.
fn interface_index(name: &str) -> Option<u32> {
    std::fs::read_to_string(format!("/sys/class/net/{name}/ifindex"))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Sets the probe socket's TOS (IPv4) / traffic
/// class (IPv6) to [`PROBE_DSCP`] in the DSCP field
/// (ECN bits zero).
fn mark_probe_socket(socket: &socket2::Socket, target: IpAddr) -> std::io::Result<()> {
    match target {
        IpAddr::V4(_) => socket.set_tos_v4(PROBE_DSCP << 2),
        IpAddr::V6(_) => socket.set_tclass_v6(PROBE_DSCP << 2),
    }
}

/// The RFC 1071 internet checksum over `data`.
fn internet_checksum(data: &[u8]) -> u16 {
    let (words, remainder) = data.as_chunks::<2>();
    let mut sum: u32 = words
        .iter()
        .map(|pair| u32::from(u16::from_be_bytes(*pair)))
        .sum();
    if let Some(&last) = remainder.first() {
        sum += u32::from(last) << 8;
    }
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

/// Builds an ICMP echo-request packet (type 8) with the
/// checksum filled in.
fn build_echo_request(identifier: u16, sequence: u16, payload: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(8 + payload.len());
    packet.push(8); // type: echo request
    packet.push(0); // code
    packet.extend_from_slice(&[0, 0]); // checksum, filled below
    packet.extend_from_slice(&identifier.to_be_bytes());
    packet.extend_from_slice(&sequence.to_be_bytes());
    packet.extend_from_slice(payload);
    let checksum = internet_checksum(&packet);
    packet[2..4].copy_from_slice(&checksum.to_be_bytes());
    packet
}

/// Whether `packet` (a full IPv4 packet, as a raw socket
/// delivers it) is the echo reply matching
/// `identifier`/`sequence`.
fn is_echo_reply(packet: &[u8], identifier: u16, sequence: u16) -> bool {
    if packet.len() < 20 {
        return false;
    }
    let header_len = usize::from(packet[0] & 0x0F) * 4;
    if header_len < 20 || packet.len() < header_len + 8 {
        return false;
    }
    if packet[9] != 1 {
        return false; // not ICMP
    }
    let icmp = &packet[header_len..];
    icmp[0] == 0 // type: echo reply
        && icmp[1] == 0 // code
        && u16::from_be_bytes([icmp[4], icmp[5]]) == identifier
        && u16::from_be_bytes([icmp[6], icmp[7]]) == sequence
}

/// Builds an ICMPv6 echo-request packet (type 128). The
/// checksum field stays zero: on a raw ICMPv6 socket the
/// kernel computes it (it covers the IPv6 pseudo-header).
fn build_echo_request6(identifier: u16, sequence: u16, payload: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(8 + payload.len());
    packet.push(128); // type: echo request
    packet.push(0); // code
    packet.extend_from_slice(&[0, 0]); // checksum: the kernel's
    packet.extend_from_slice(&identifier.to_be_bytes());
    packet.extend_from_slice(&sequence.to_be_bytes());
    packet.extend_from_slice(payload);
    packet
}

/// Whether `packet` (an ICMPv6 message, as a raw ICMPv6
/// socket delivers it — no IPv6 header) is the echo reply
/// matching `identifier`/`sequence`.
fn is_echo_reply6(packet: &[u8], identifier: u16, sequence: u16) -> bool {
    if packet.len() < 8 {
        return false;
    }
    packet[0] == 129 // type: echo reply
        && packet[1] == 0 // code
        && u16::from_be_bytes([packet[4], packet[5]]) == identifier
        && u16::from_be_bytes([packet[6], packet[7]]) == sequence
}

// ----------------------------------------------------------------
// The feed seam.
// ----------------------------------------------------------------

/// The slice of the dataplane the monitor needs: the
/// interface dump (name → index resolution) and the
/// quality feed. Implemented by both fwabf transports;
/// the production feeder uses its own [`ApiTransport`]
/// (a second binary-API connection, separate from the
/// multilink target's).
pub trait QualityFeed: Send {
    /// The dataplane's interfaces as `(sw_if_index, name)`
    /// pairs.
    fn interfaces(&mut self) -> Result<Vec<(u32, String)>, String>;
    /// Feeds one interface's measured quality values
    /// for one family (F57: the per-family slot).
    fn set_quality(
        &mut self,
        sw_if_index: u32,
        v6: bool,
        loss_pct: f64,
        delay_ms: f64,
        jitter_ms: f64,
    ) -> Result<(), String>;
}

impl QualityFeed for ApiTransport {
    fn interfaces(&mut self) -> Result<Vec<(u32, String)>, String> {
        FwabfTransport::interfaces(self).map_err(|err| err.to_string())
    }

    fn set_quality(
        &mut self,
        sw_if_index: u32,
        v6: bool,
        loss_pct: f64,
        delay_ms: f64,
        jitter_ms: f64,
    ) -> Result<(), String> {
        if v6 {
            FwabfTransport::set_quality6(self, sw_if_index, loss_pct, delay_ms, jitter_ms)
        } else {
            FwabfTransport::set_quality(self, sw_if_index, loss_pct, delay_ms, jitter_ms)
        }
        .map_err(|err| err.to_string())
    }
}

impl QualityFeed for CliTransport {
    fn interfaces(&mut self) -> Result<Vec<(u32, String)>, String> {
        FwabfTransport::interfaces(self).map_err(|err| err.to_string())
    }

    fn set_quality(
        &mut self,
        sw_if_index: u32,
        v6: bool,
        loss_pct: f64,
        delay_ms: f64,
        jitter_ms: f64,
    ) -> Result<(), String> {
        if v6 {
            FwabfTransport::set_quality6(self, sw_if_index, loss_pct, delay_ms, jitter_ms)
        } else {
            FwabfTransport::set_quality(self, sw_if_index, loss_pct, delay_ms, jitter_ms)
        }
        .map_err(|err| err.to_string())
    }
}

// ----------------------------------------------------------------
// Targets and per-link tracking (pure logic).
// ----------------------------------------------------------------

/// Which original monitor a link belongs to; decides the
/// loss-window size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// A routing tunnel: probes the peer loopback, window
    /// [`TUNNEL_WINDOW`].
    Tunnel,
    /// A WAN link: probes the gateway, window
    /// [`WAN_WINDOW`].
    Wan,
}

impl LinkKind {
    /// The sliding-window size for this kind.
    pub fn window(self) -> usize {
        match self {
            LinkKind::Tunnel => TUNNEL_WINDOW,
            LinkKind::Wan => WAN_WINDOW,
        }
    }
}

/// One link to probe, derived from the persisted state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeTarget {
    /// The link's plan key in [`MultilinkState::links`].
    pub key: String,
    /// The VPP interface name the link was programmed on
    /// (what the feed addresses, via the interface dump).
    pub if_name: String,
    /// The address to probe: the tunnel peer's loopback,
    /// or the WAN gateway (either family; an IPv6 peer is
    /// probed with ICMPv6).
    pub address: IpAddr,
    /// The link's family: which per-family quality slot
    /// the sample feeds (F57).
    pub v6: bool,
    /// Tunnel or WAN (window size).
    pub kind: LinkKind,
}

/// Whether the monitor runs at all: the original feeds
/// quality only while at least one quality rule exists;
/// here, while some applied policy carries a
/// `link-quality` group.
pub fn quality_gate_open(state: &MultilinkState) -> bool {
    state.policies.values().any(|policy| {
        policy
            .groups
            .iter()
            .any(|(order, _)| order == "link-quality")
    })
}

/// The probe targets implied by the persisted multilink
/// state, sorted by plan key for determinism. Links whose
/// next hop is the unspecified address of either family
/// (a direct link) or unparseable have no probe target
/// and are skipped.
pub fn probe_targets(state: &MultilinkState) -> Vec<ProbeTarget> {
    let mut targets: Vec<ProbeTarget> = state
        .links
        .iter()
        .filter_map(|(key, link)| {
            let address: IpAddr = link.next_hop.parse().ok()?;
            if address == IpAddr::V4(Ipv4Addr::UNSPECIFIED)
                || address == IpAddr::V6(Ipv6Addr::UNSPECIFIED)
            {
                return None;
            }
            Some(ProbeTarget {
                key: key.clone(),
                if_name: link.if_name.clone(),
                address,
                v6: address.is_ipv6(),
                kind: if key.starts_with("tunnel-") {
                    LinkKind::Tunnel
                } else {
                    LinkKind::Wan
                },
            })
        })
        .collect();
    targets.sort_by(|a, b| a.key.cmp(&b.key));
    targets
}

/// The values last fed for one link, rounded as fed (the
/// original compares and feeds rounded integers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FedValues {
    loss: i64,
    delay: i64,
    jitter: i64,
}

/// Per-link measurement state: the loss window, the RTT
/// EWMA, and the RFC 3550 jitter estimator.
#[derive(Debug)]
struct LinkTracker {
    window_size: usize,
    /// One entry per probe, newest last: `true` = reply.
    window: VecDeque<bool>,
    /// RTT EWMA in ms; `None` until the first reply.
    rtt_ewma_ms: Option<f64>,
    /// RFC 3550 jitter estimate in ms.
    jitter_ms: f64,
    /// The previous successful sample, for the jitter
    /// estimator's successive difference.
    prev_rtt_ms: Option<f64>,
    /// What was last fed; `None` until the first feed
    /// (which always happens — see the module doc).
    last_fed: Option<FedValues>,
    /// Probe ticks recorded since the last successful
    /// feed; drives the unconditional [`REFEED_TICKS`]
    /// re-feed.
    ticks_since_fed: u32,
}

impl LinkTracker {
    fn new(window_size: usize) -> Self {
        LinkTracker {
            window_size,
            window: VecDeque::new(),
            rtt_ewma_ms: None,
            jitter_ms: 0.0,
            prev_rtt_ms: None,
            last_fed: None,
            ticks_since_fed: 0,
        }
    }

    /// Records one probe outcome. A failure adds a drop
    /// point to the loss window only — it never touches
    /// the EWMA or the jitter estimator (deviation 2 in
    /// the module doc).
    fn record(&mut self, outcome: Option<Duration>) {
        self.ticks_since_fed = self.ticks_since_fed.saturating_add(1);
        self.window.push_back(outcome.is_some());
        while self.window.len() > self.window_size {
            self.window.pop_front();
        }
        let Some(rtt) = outcome else {
            return;
        };
        let sample_ms = rtt.as_secs_f64() * 1000.0;
        self.rtt_ewma_ms = Some(match self.rtt_ewma_ms {
            None => sample_ms,
            Some(prev) => prev + (sample_ms - prev) / EWMA_DIVISOR,
        });
        if let Some(prev_sample) = self.prev_rtt_ms {
            let diff = (sample_ms - prev_sample).abs();
            self.jitter_ms += (diff - self.jitter_ms) / EWMA_DIVISOR;
        }
        self.prev_rtt_ms = Some(sample_ms);
    }

    /// The window's failure rate, in percent (0 with no
    /// samples yet).
    fn loss_pct(&self) -> f64 {
        if self.window.is_empty() {
            return 0.0;
        }
        let failures = self.window.iter().filter(|ok| !**ok).count();
        100.0 * failures as f64 / self.window.len() as f64
    }

    /// The current quality triple `(loss %, delay ms,
    /// jitter ms)`; delay is 0 until the first reply (the
    /// original's initial value too).
    fn quality(&self) -> (f64, f64, f64) {
        (
            self.loss_pct(),
            self.rtt_ewma_ms.unwrap_or(0.0),
            self.jitter_ms,
        )
    }

    /// The values to feed now, if the feed rule fires:
    /// always on the first cycle, then on Δloss ≥
    /// [`HYSTERESIS_LOSS_PTS`] points or ΔRTT ≥
    /// [`HYSTERESIS_DELAY_MS`] ms against the last fed
    /// (rounded) values, and unconditionally once
    /// [`REFEED_TICKS`] ticks have passed since the last
    /// feed (the dataplane may have forgotten it — see
    /// the module doc). Returned rounded, as the
    /// original fed them.
    fn feed_values(&self) -> Option<(f64, f64, f64)> {
        let (loss, delay, jitter) = self.quality();
        let current = FedValues {
            loss: loss.round() as i64,
            delay: delay.round() as i64,
            jitter: jitter.round() as i64,
        };
        let feed = match self.last_fed {
            None => true,
            Some(last) => {
                (current.loss - last.loss).abs() as f64 >= HYSTERESIS_LOSS_PTS
                    || (current.delay - last.delay).abs() as f64 >= HYSTERESIS_DELAY_MS
                    || self.ticks_since_fed >= REFEED_TICKS
            }
        };
        feed.then_some((
            current.loss as f64,
            current.delay as f64,
            current.jitter as f64,
        ))
    }

    /// Marks `values` (as returned by
    /// [`LinkTracker::feed_values`]) as fed.
    fn mark_fed(&mut self, values: (f64, f64, f64)) {
        self.ticks_since_fed = 0;
        self.last_fed = Some(FedValues {
            loss: values.0 as i64,
            delay: values.1 as i64,
            jitter: values.2 as i64,
        });
    }
}

// ----------------------------------------------------------------
// The monitor cycle.
// ----------------------------------------------------------------

/// What one [`QualityMonitor::cycle`] did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CycleSummary {
    /// Links probed this cycle.
    pub probed: usize,
    /// Quality feeds issued this cycle.
    pub fed: usize,
}

/// The quality monitor: owns the probe transport and the
/// per-link trackers, and runs one probe/feed cycle per
/// call against a snapshot of the persisted multilink
/// state.
pub struct QualityMonitor<P: ProbeTransport> {
    probe: P,
    trackers: HashMap<String, LinkTracker>,
}

impl<P: ProbeTransport> QualityMonitor<P> {
    /// A monitor probing through `probe`.
    pub fn new(probe: P) -> Self {
        QualityMonitor {
            probe,
            trackers: HashMap::new(),
        }
    }

    /// One cycle: probe every target link once and feed
    /// the values the feed rule selects. Does nothing
    /// (and forgets all trackers, so a later re-open starts
    /// with fresh first-cycle feeds) while the quality
    /// gate is closed. A failed feed is not marked fed, so
    /// the next cycle retries it.
    pub fn cycle(
        &mut self,
        state: &MultilinkState,
        feed: &mut dyn QualityFeed,
    ) -> Result<CycleSummary, String> {
        self.cycle_scoped(state, feed, &HashMap::new())
    }

    /// One cycle with host-interface scopes for
    /// link-local probe targets, keyed by the link's
    /// dataplane interface name (the VPP feeder resolves
    /// linux-cp host names from the applied plan; on
    /// kernel-family planes the link's interface name
    /// already is the host name and no map is needed).
    pub fn cycle_scoped(
        &mut self,
        state: &MultilinkState,
        feed: &mut dyn QualityFeed,
        scopes: &HashMap<String, String>,
    ) -> Result<CycleSummary, String> {
        if !quality_gate_open(state) {
            self.trackers.clear();
            return Ok(CycleSummary::default());
        }
        let targets = probe_targets(state);
        self.trackers
            .retain(|key, _| targets.iter().any(|t| &t.key == key));
        let indexes: HashMap<String, u32> = feed
            .interfaces()?
            .into_iter()
            .map(|(index, name)| (name, index))
            .collect();
        let mut summary = CycleSummary::default();
        for target in &targets {
            let tracker = self
                .trackers
                .entry(target.key.clone())
                .or_insert_with(|| LinkTracker::new(target.kind.window()));
            let scope = scopes
                .get(&target.if_name)
                .map(String::as_str)
                .unwrap_or(&target.if_name);
            let outcome = self.probe.probe(target.address, Some(scope), PROBE_TIMEOUT);
            tracker.record(outcome);
            summary.probed += 1;
            let Some(&sw_if_index) = indexes.get(&target.if_name) else {
                continue; // not in the dataplane (yet): nothing to feed
            };
            if let Some(values) = tracker.feed_values() {
                if feed
                    .set_quality(sw_if_index, target.v6, values.0, values.1, values.2)
                    .is_ok()
                {
                    tracker.mark_fed(values);
                    summary.fed += 1;
                }
            }
        }
        Ok(summary)
    }

    /// The current measured quality of every tracked
    /// link, keyed by probe-target key (`tunnel-<id>`
    /// / WAN keys, as in the multilink state): the
    /// `(loss %, delay ms, jitter ms)` triple each
    /// tracker would feed now. Published for consumers
    /// that evaluate quality without a dataplane feed
    /// of their own — the healing engine (ED-17) reads
    /// it through [`load_quality_state`].
    pub fn quality_snapshot(&self) -> BTreeMap<String, (f64, f64, f64)> {
        self.trackers
            .iter()
            .map(|(key, tracker)| (key.clone(), tracker.quality()))
            .collect()
    }
}

// ----------------------------------------------------------------
// The published quality snapshot (ED-17).
// ----------------------------------------------------------------

/// The runtime-state file the quality snapshot is
/// published to, in the agent state directory.
pub const QUALITY_STATE_FILE: &str = "quality-state.json";

/// One link's published quality: the ML-07 monitor's
/// current measurement for a probe target, with the
/// time it was published (unix seconds) so consumers
/// can refuse stale data.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct QualityEntry {
    /// Loss, percent.
    pub loss_pct: f64,
    /// RTT EWMA, milliseconds.
    pub delay_ms: f64,
    /// Jitter estimate, milliseconds.
    pub jitter_ms: f64,
    /// When the monitor published this entry (unix
    /// seconds).
    pub at_unix: u64,
}

fn quality_state_path(state_dir: &Path) -> PathBuf {
    state_dir.join(QUALITY_STATE_FILE)
}

/// Loads the published quality snapshot (empty when
/// no monitor has published yet, or the file cannot
/// be read or parsed).
pub fn load_quality_state(state_dir: &Path) -> BTreeMap<String, QualityEntry> {
    match std::fs::read_to_string(quality_state_path(state_dir)) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => BTreeMap::new(),
    }
}

/// Publishes the quality snapshot with the store's
/// stage + fsync + rename discipline.
pub fn save_quality_state(
    state_dir: &Path,
    state: &BTreeMap<String, QualityEntry>,
) -> Result<(), String> {
    let staging = state_dir.join(format!("{QUALITY_STATE_FILE}.staging"));
    let target = quality_state_path(state_dir);
    let write = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&staging)?;
        use std::io::Write;
        file.write_all(serde_json::to_string(state).unwrap_or_default().as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&staging, &target)
    })();
    write.map_err(|err| format!("cannot publish quality state: {err}"))
}

/// Stamps a monitor's current snapshot with `now`
/// (unix seconds) and publishes it. Called by the
/// production loops that run a [`QualityMonitor`]
/// (the VPP feeder below and the kernel steering
/// loop) so the healing engine sees the same quality
/// whichever of them is running.
pub fn publish_quality_snapshot<P: ProbeTransport>(
    monitor: &QualityMonitor<P>,
    state_dir: &Path,
    now_unix: u64,
) {
    let state: BTreeMap<String, QualityEntry> = monitor
        .quality_snapshot()
        .into_iter()
        .map(|(key, (loss_pct, delay_ms, jitter_ms))| {
            (
                key,
                QualityEntry {
                    loss_pct,
                    delay_ms,
                    jitter_ms,
                    at_unix: now_unix,
                },
            )
        })
        .collect();
    if let Err(err) = save_quality_state(state_dir, &state) {
        eprintln!("quality monitor: {err}");
    }
}

// ----------------------------------------------------------------
/// The linux-cp host name per VPP interface name in a
/// plan (`lcp create <vpp> host-if <host>` lines): the
/// scope a link-local gateway6 probe leaves through on
/// VPP planes (F57), where the link's interface name is
/// VPP's and names no host device.
pub(crate) fn lcp_host_names(plan: &crate::edge::EdgePlan) -> HashMap<String, String> {
    let mut names = HashMap::new();
    for line in &plan.vpp_cli {
        let toks: Vec<&str> = line.split_whitespace().collect();
        if let ["lcp", "create", vpp_name, "host-if", host_name] = toks.as_slice() {
            names.insert(vpp_name.to_string(), host_name.to_string());
        }
    }
    names
}

// The production feeder thread.
// ----------------------------------------------------------------

/// Spawns the production quality-monitor thread: every
/// [`TICK`] it re-reads the persisted applied state from
/// `state_dir` (so it follows whatever the sync engine
/// last converged, across restarts and re-applies) and
/// runs one monitor cycle, feeding through its **own**
/// [`ApiTransport`] on `vpp_api_socket` — a second
/// binary-API connection, separate from the multilink
/// target's, so probing never contends with plan applies.
/// All probe/feed IO happens on this dedicated thread,
/// never inside the channel-loop task.
///
/// The thread runs for the daemon's lifetime; errors are
/// reported on stderr and the next tick retries.
///
/// `carrier` is `Some` only on the AF-XDP plane: the
/// host-carrier feeder (crate::carrier) then runs on
/// the same tick and connection, independent of the
/// quality gate. Other planes pass `None` -- DPDK's
/// hardware flag already is the carrier, and the
/// kernel/cradle loops read operstate themselves.
pub fn spawn_quality_monitor(
    state_dir: PathBuf,
    vpp_api_socket: PathBuf,
    carrier: Option<crate::carrier::CarrierFeedConfig>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let applier = match Applier::new(&state_dir) {
            Ok(applier) => applier,
            Err(err) => {
                eprintln!("quality monitor: cannot open state dir: {err}");
                return;
            }
        };
        let mut feed = ApiTransport::new(vpp_api_socket);
        let mut monitor = QualityMonitor::new(IcmpProbe::new());
        // Carrier-down failover: on the AF-XDP plane the
        // host-carrier feeder rides this thread's 1 s
        // tick (its own gate: multilink applied, any
        // selection order -- not the quality gate).
        let mut carrier_feeder = carrier.map(crate::carrier::CarrierFeeder::new);
        loop {
            match applier.applied_state() {
                Ok(Some(state)) => {
                    let scopes = lcp_host_names(&state.plan);
                    if let Err(err) = monitor.cycle_scoped(&state.multilink, &mut feed, &scopes) {
                        eprintln!("quality monitor: cycle failed: {err}");
                    }
                    if let Some(feeder) = carrier_feeder.as_mut() {
                        let summary = feeder.cycle(&state.multilink, &mut feed);
                        for warning in &summary.warnings {
                            eprintln!("{warning}");
                        }
                        for failure in &summary.failures {
                            eprintln!("{failure}");
                        }
                    }
                    publish_quality_snapshot(
                        &monitor,
                        &state_dir,
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0),
                    );
                }
                Ok(None) => {
                    // No applied state: clear anything the
                    // carrier feeder fed earlier.
                    if let Some(feeder) = carrier_feeder.as_mut() {
                        let summary = feeder.cycle(&MultilinkState::default(), &mut feed);
                        for failure in &summary.failures {
                            eprintln!("{failure}");
                        }
                    }
                }
                Err(err) => {
                    eprintln!("quality monitor: cannot read applied state: {err}");
                }
            }
            std::thread::sleep(TICK);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::multilink::{AppliedLink, AppliedPolicy};
    use std::collections::VecDeque;

    // -- fakes ------------------------------------------------

    /// A probe with scripted per-address outcomes; an
    /// address with no scripted outcome left never
    /// replies.
    #[derive(Default)]
    struct FakeProbe {
        script: HashMap<IpAddr, VecDeque<Option<Duration>>>,
        calls: Vec<IpAddr>,
        scopes: Vec<Option<String>>,
    }

    impl FakeProbe {
        fn scripted(mut self, address: &str, outcomes: &[Option<u64>]) -> Self {
            self.script.insert(
                address.parse().unwrap(),
                outcomes
                    .iter()
                    .map(|o| o.map(Duration::from_millis))
                    .collect(),
            );
            self
        }
    }

    impl ProbeTransport for FakeProbe {
        fn probe(
            &mut self,
            target: IpAddr,
            scope: Option<&str>,
            _timeout: Duration,
        ) -> Option<Duration> {
            self.calls.push(target);
            self.scopes.push(scope.map(str::to_string));
            self.script
                .get_mut(&target)
                .and_then(VecDeque::pop_front)
                .flatten()
        }
    }

    /// A feed recording every `set_quality` call, with a
    /// fixed interface dump.
    #[derive(Default)]
    struct FakeFeed {
        interfaces: Vec<(u32, String)>,
        fed: Vec<(u32, bool, f64, f64, f64)>,
        fail_feeds: bool,
    }

    impl QualityFeed for FakeFeed {
        fn interfaces(&mut self) -> Result<Vec<(u32, String)>, String> {
            Ok(self.interfaces.clone())
        }

        fn set_quality(
            &mut self,
            sw_if_index: u32,
            v6: bool,
            loss_pct: f64,
            delay_ms: f64,
            jitter_ms: f64,
        ) -> Result<(), String> {
            if self.fail_feeds {
                return Err("injected feed failure".to_string());
            }
            self.fed
                .push((sw_if_index, v6, loss_pct, delay_ms, jitter_ms));
            Ok(())
        }
    }

    // -- state builders ----------------------------------------

    fn link(if_name: &str, next_hop: &str) -> AppliedLink {
        AppliedLink {
            if_name: if_name.to_string(),
            next_hop: next_hop.to_string(),
            labels: vec!["gold".to_string()],
        }
    }

    fn policy(groups: Vec<(&str, Vec<&str>)>) -> AppliedPolicy {
        AppliedPolicy {
            policy_id: 1,
            acl_index: None,
            rules: vec![],
            priority: 10,
            attach_wan: false,
            fallback_drop: false,
            order: "priority".to_string(),
            override_route: false,
            class: "default".to_string(),
            requirements: None,
            groups: groups
                .into_iter()
                .map(|(order, labels)| {
                    (
                        order.to_string(),
                        labels.into_iter().map(str::to_string).collect(),
                    )
                })
                .collect(),
            attached: vec![],
            attached6: vec![],
        }
    }

    fn state_with_quality_group() -> MultilinkState {
        let mut state = MultilinkState::default();
        state
            .links
            .insert("tunnel-1".to_string(), link("loop1", "10.100.0.2"));
        state
            .links
            .insert("dev-1".to_string(), link("wan1", "192.168.1.1"));
        state.policies.insert(
            "r1".to_string(),
            policy(vec![("link-quality", vec!["gold"])]),
        );
        state
    }

    // -- packet helpers ----------------------------------------

    #[test]
    fn checksum_matches_the_rfc1071_example() {
        let data = [0x00, 0x01, 0xF2, 0x03, 0xF4, 0xF5, 0xF6, 0xF7];
        assert_eq!(internet_checksum(&data), 0x220D);
        // Odd length: the trailing byte is the high half.
        assert_eq!(internet_checksum(&[0x01]), 0xFEFF);
    }

    #[test]
    fn echo_request_is_well_formed_and_reply_matches() {
        let packet = build_echo_request(0x1234, 7, &[0u8; 8]);
        assert_eq!(packet[0], 8);
        assert_eq!(internet_checksum(&packet), 0);
        // Wrap it in an IPv4 header (20 bytes, protocol 1)
        // and flip the type to reply: it must match.
        let mut ip = vec![0x45u8; 20];
        ip[9] = 1;
        let mut reply = ip.clone();
        let mut icmp = packet.clone();
        icmp[0] = 0;
        icmp[2] = 0;
        icmp[3] = 0;
        let sum = internet_checksum(&icmp);
        icmp[2..4].copy_from_slice(&sum.to_be_bytes());
        reply.extend_from_slice(&icmp);
        assert!(is_echo_reply(&reply, 0x1234, 7));
        // Wrong sequence / identifier / still a request:
        assert!(!is_echo_reply(&reply, 0x1234, 8));
        assert!(!is_echo_reply(&reply, 0x9999, 7));
        let mut request = ip;
        request.extend_from_slice(&packet);
        assert!(!is_echo_reply(&request, 0x1234, 7));
    }

    #[test]
    fn echo_reply_honours_ip_options() {
        let packet = build_echo_request(1, 1, &[]);
        let mut icmp = packet;
        icmp[0] = 0;
        icmp[2] = 0;
        icmp[3] = 0;
        let sum = internet_checksum(&icmp);
        icmp[2..4].copy_from_slice(&sum.to_be_bytes());
        // IHL 6 (24-byte header with 4 bytes of options).
        let mut ip = vec![0x46u8; 24];
        ip[9] = 1;
        ip.extend_from_slice(&icmp);
        assert!(is_echo_reply(&ip, 1, 1));
        // Truncated packets never match.
        assert!(!is_echo_reply(&ip[..10], 1, 1));
    }

    // -- tracker math ------------------------------------------

    #[test]
    fn ewma_seeds_on_first_sample_then_smooths_by_16() {
        let mut tracker = LinkTracker::new(TUNNEL_WINDOW);
        tracker.record(Some(Duration::from_millis(160)));
        assert_eq!(tracker.quality().1, 160.0);
        tracker.record(Some(Duration::from_millis(80)));
        assert_eq!(tracker.quality().1, 155.0);
    }

    #[test]
    fn failure_adds_a_drop_point_and_never_touches_the_ewma() {
        let mut tracker = LinkTracker::new(TUNNEL_WINDOW);
        tracker.record(Some(Duration::from_millis(160)));
        tracker.record(None);
        // Delay is untouched (deviation 2); loss is 1/2.
        assert_eq!(tracker.quality(), (50.0, 160.0, 0.0));
        tracker.record(None);
        assert_eq!(tracker.quality().0, 200.0 / 3.0);
        assert_eq!(tracker.quality().1, 160.0);
    }

    #[test]
    fn loss_window_slides_at_the_kind_size() {
        let mut tracker = LinkTracker::new(WAN_WINDOW);
        for _ in 0..WAN_WINDOW {
            tracker.record(Some(Duration::from_millis(10)));
        }
        assert_eq!(tracker.quality().0, 0.0);
        tracker.record(None);
        // One failure in a full window of 20.
        assert_eq!(tracker.quality().0, 5.0);
        for _ in 0..WAN_WINDOW {
            tracker.record(None);
        }
        assert_eq!(tracker.quality().0, 100.0);
    }

    #[test]
    fn jitter_follows_the_rfc3550_estimator() {
        let mut tracker = LinkTracker::new(TUNNEL_WINDOW);
        for _ in 0..3 {
            tracker.record(Some(Duration::from_millis(100)));
        }
        assert_eq!(tracker.quality().2, 0.0);
        tracker.record(Some(Duration::from_millis(130)));
        // D = 30, J = 0 + (30 - 0) / 16.
        assert_eq!(tracker.quality().2, 1.875);
        tracker.record(Some(Duration::from_millis(130)));
        // D = 0, J decays: 1.875 + (0 - 1.875) / 16.
        assert_eq!(tracker.quality().2, 1.757_812_5);
    }

    #[test]
    fn feed_rule_first_cycle_then_hysteresis() {
        let mut tracker = LinkTracker::new(TUNNEL_WINDOW);
        tracker.record(Some(Duration::from_millis(100)));
        // First cycle always feeds.
        let values = tracker.feed_values().expect("first feed");
        assert_eq!(values, (0.0, 100.0, 0.0));
        tracker.mark_fed(values);
        // A 10 ms EWMA move is inside the 30 ms hysteresis.
        tracker.record(Some(Duration::from_millis(260)));
        assert_eq!(tracker.feed_values(), None);
        // A failure moves loss by 50 points: feeds.
        tracker.record(None);
        let values = tracker.feed_values().expect("loss feed");
        assert_eq!(values.0, 33.0);
        tracker.mark_fed(values);
        // Nothing changed since: no feed.
        assert_eq!(tracker.feed_values(), None);
    }

    #[test]
    fn feed_rule_refeeds_unconditionally_after_the_interval() {
        // Dump-reconcile audit: the hysteresis record is
        // agent-side, so a VPP restart resets the
        // plugin's quality to perfect while the tracker
        // believes its feed stands. Steady values inside
        // the hysteresis band must still re-feed once
        // REFEED_TICKS ticks pass, bounding the stale
        // window; the re-feed restarts the interval.
        let mut tracker = LinkTracker::new(TUNNEL_WINDOW);
        tracker.record(Some(Duration::from_millis(100)));
        let values = tracker.feed_values().expect("first feed");
        tracker.mark_fed(values);
        for _ in 1..REFEED_TICKS {
            tracker.record(Some(Duration::from_millis(100)));
            assert_eq!(tracker.feed_values(), None);
        }
        tracker.record(Some(Duration::from_millis(100)));
        let values = tracker.feed_values().expect("periodic re-feed");
        assert_eq!(values, (0.0, 100.0, 0.0));
        tracker.mark_fed(values);
        tracker.record(Some(Duration::from_millis(100)));
        assert_eq!(tracker.feed_values(), None);
    }

    // -- target derivation / gate -------------------------------

    #[test]
    fn targets_come_from_links_with_kind_by_key() {
        let state = state_with_quality_group();
        let targets = probe_targets(&state);
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].key, "dev-1");
        assert_eq!(targets[0].kind, LinkKind::Wan);
        assert_eq!(targets[0].address, "192.168.1.1".parse::<IpAddr>().unwrap());
        assert_eq!(targets[1].key, "tunnel-1");
        assert_eq!(targets[1].kind, LinkKind::Tunnel);
        assert_eq!(targets[1].address, "10.100.0.2".parse::<IpAddr>().unwrap());
        assert_eq!(LinkKind::Tunnel.window(), 30);
        assert_eq!(LinkKind::Wan.window(), 20);
    }

    #[test]
    fn direct_and_unparseable_links_have_no_target() {
        let mut state = MultilinkState::default();
        state
            .links
            .insert("dev-9".to_string(), link("wan9", "0.0.0.0"));
        state
            .links
            .insert("dev-8".to_string(), link("wan8", "not-an-ip"));
        assert!(probe_targets(&state).is_empty());
    }

    #[test]
    fn ipv6_links_probe_their_peer_with_icmpv6() {
        let mut state = MultilinkState::default();
        state
            .links
            .insert("tunnel-6".to_string(), link("tun6", "2001:db8::1"));
        state.links.insert("dev-6".to_string(), link("wan6", "::"));
        let targets = probe_targets(&state);
        // The v6 tunnel peer is a target; the direct (::)
        // link is skipped, like 0.0.0.0 on the v4 side.
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].key, "tunnel-6");
        assert_eq!(targets[0].kind, LinkKind::Tunnel);
        assert_eq!(targets[0].address, "2001:db8::1".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn probe_socket_marks_the_control_signaling_dscp() {
        // ED-18a step 3 (design 3.8): probes carry
        // CS6 at origin so a shaped WAN does not queue
        // measurement behind bulk data. Exercised on
        // datagram sockets (raw sockets need
        // CAP_NET_RAW); the production probe marks
        // through the same helper.
        use socket2::{Domain, Protocol, Socket, Type};
        assert_eq!(PROBE_DSCP, 48);
        let v4 = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).unwrap();
        mark_probe_socket(&v4, IpAddr::V4(Ipv4Addr::LOCALHOST)).unwrap();
        assert_eq!(v4.tos_v4().unwrap(), 48 << 2);
        let v6 = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP)).unwrap();
        mark_probe_socket(&v6, IpAddr::V6(Ipv6Addr::LOCALHOST)).unwrap();
        assert_eq!(v6.tclass_v6().unwrap(), 48 << 2);
    }

    #[test]
    fn icmpv6_echo_packets_round_trip() {
        let request = build_echo_request6(0x1234, 7, &[0u8; 4]);
        assert_eq!(request[0], 128);
        assert_eq!(&request[2..4], &[0, 0]); // kernel fills the checksum
        let mut reply = request.clone();
        reply[0] = 129;
        assert!(is_echo_reply6(&reply, 0x1234, 7));
        assert!(!is_echo_reply6(&reply, 0x1234, 8));
        assert!(!is_echo_reply6(&request, 0x1234, 7));
        assert!(!is_echo_reply6(&reply[..4], 0x1234, 7));
    }

    #[test]
    fn gate_needs_a_link_quality_group() {
        let mut state = MultilinkState::default();
        assert!(!quality_gate_open(&state));
        state
            .policies
            .insert("r1".to_string(), policy(vec![("priority", vec!["gold"])]));
        assert!(!quality_gate_open(&state));
        state.policies.insert(
            "r2".to_string(),
            policy(vec![("link-quality", vec!["gold"])]),
        );
        assert!(quality_gate_open(&state));
    }

    // -- the cycle, end to end over fakes ------------------------

    #[test]
    fn cycle_probes_and_feeds_initial_values_first_cycle() {
        let state = state_with_quality_group();
        let probe = FakeProbe::default()
            .scripted("10.100.0.2", &[Some(40)])
            .scripted("192.168.1.1", &[Some(20)]);
        let mut monitor = QualityMonitor::new(probe);
        let mut feed = FakeFeed {
            interfaces: vec![(3, "loop1".to_string()), (5, "wan1".to_string())],
            ..FakeFeed::default()
        };
        let summary = monitor.cycle(&state, &mut feed).unwrap();
        assert_eq!(summary, CycleSummary { probed: 2, fed: 2 });
        // Sorted by key: dev-1 (wan1, index 5) first.
        assert_eq!(feed.fed[0], (5, false, 0.0, 20.0, 0.0));
        assert_eq!(feed.fed[1], (3, false, 0.0, 40.0, 0.0));
    }

    #[test]
    fn dual_stack_links_probe_and_feed_per_family() {
        // F57: one interface, two links (dev / dev#v6),
        // two probe targets, two quality slots. The
        // link-local gateway6 is probed through the
        // linux-cp host scope the feeder resolved.
        let mut state = MultilinkState::default();
        state
            .links
            .insert("dev".to_string(), link("wan1", "192.168.1.1"));
        state
            .links
            .insert("dev#v6".to_string(), link("wan1", "fe80::1"));
        state.policies.insert(
            "r1".to_string(),
            policy(vec![("link-quality", vec!["gold"])]),
        );
        let probe = FakeProbe::default()
            .scripted("192.168.1.1", &[Some(20), Some(20)])
            .scripted("fe80::1", &[Some(10), Some(10)]);
        let mut monitor = QualityMonitor::new(probe);
        let mut feed = FakeFeed {
            interfaces: vec![(5, "wan1".to_string())],
            ..FakeFeed::default()
        };
        let scopes = HashMap::from([("wan1".to_string(), "vpp0".to_string())]);
        let summary = monitor.cycle_scoped(&state, &mut feed, &scopes).unwrap();
        assert_eq!(summary, CycleSummary { probed: 2, fed: 2 });
        assert!(
            feed.fed.contains(&(5, false, 0.0, 20.0, 0.0)),
            "{:?}",
            feed.fed
        );
        assert!(
            feed.fed.contains(&(5, true, 0.0, 10.0, 0.0)),
            "{:?}",
            feed.fed
        );
        // Both probes carried the host scope.
        assert_eq!(
            monitor.probe.scopes,
            vec![Some("vpp0".to_string()), Some("vpp0".to_string())]
        );
        let snapshot = monitor.quality_snapshot();
        assert!(snapshot.contains_key("dev"));
        assert!(snapshot.contains_key("dev#v6"));
        // Removing gateway6 removes only the v6 target.
        state.links.remove("dev#v6");
        let summary = monitor.cycle_scoped(&state, &mut feed, &scopes).unwrap();
        assert_eq!(summary.probed, 1);
        assert!(!monitor.quality_snapshot().contains_key("dev#v6"));
    }

    #[test]
    fn lcp_host_names_reads_create_lines() {
        let plan = crate::edge::EdgePlan {
            vpp_cli: vec![
                "lcp create wan1 host-if vpp0".to_string(),
                "set interface state wan1 up".to_string(),
            ],
            ..Default::default()
        };
        assert_eq!(
            lcp_host_names(&plan).get("wan1").map(String::as_str),
            Some("vpp0")
        );
    }

    #[test]
    fn cycle_feeds_loss_when_a_link_starts_failing() {
        let state = state_with_quality_group();
        let probe = FakeProbe::default()
            .scripted("10.100.0.2", &[Some(40), None])
            .scripted("192.168.1.1", &[Some(20), Some(20)]);
        let mut monitor = QualityMonitor::new(probe);
        let mut feed = FakeFeed {
            interfaces: vec![(3, "loop1".to_string()), (5, "wan1".to_string())],
            ..FakeFeed::default()
        };
        monitor.cycle(&state, &mut feed).unwrap();
        feed.fed.clear();
        let summary = monitor.cycle(&state, &mut feed).unwrap();
        // Only the tunnel link changed (loss 0 -> 50).
        assert_eq!(summary.fed, 1);
        assert_eq!(feed.fed, vec![(3, false, 50.0, 40.0, 0.0)]);
    }

    #[test]
    fn quality_snapshot_is_published_for_other_consumers() {
        // ED-17: the snapshot carries the trackers'
        // current quality by probe-target key, and
        // the published file round-trips.
        let state = state_with_quality_group();
        let probe = FakeProbe::default()
            .scripted("10.100.0.2", &[Some(40), None])
            .scripted("192.168.1.1", &[Some(20), Some(20)]);
        let mut monitor = QualityMonitor::new(probe);
        let mut feed = FakeFeed {
            interfaces: vec![(3, "loop1".to_string()), (5, "wan1".to_string())],
            ..FakeFeed::default()
        };
        monitor.cycle(&state, &mut feed).unwrap();
        monitor.cycle(&state, &mut feed).unwrap();
        let snapshot = monitor.quality_snapshot();
        let (loss, delay, _jitter) = snapshot["tunnel-1"];
        assert_eq!(loss, 50.0);
        assert_eq!(delay, 40.0);

        let dir = tempfile::tempdir().unwrap();
        publish_quality_snapshot(&monitor, dir.path(), 1234);
        let loaded = load_quality_state(dir.path());
        assert_eq!(loaded["tunnel-1"].loss_pct, 50.0);
        assert_eq!(loaded["tunnel-1"].at_unix, 1234);
    }

    #[test]
    fn cycle_is_silent_while_the_gate_is_closed() {
        let mut state = state_with_quality_group();
        state.policies.clear();
        let probe = FakeProbe::default().scripted("10.100.0.2", &[Some(40)]);
        let mut monitor = QualityMonitor::new(probe);
        let mut feed = FakeFeed::default();
        let summary = monitor.cycle(&state, &mut feed).unwrap();
        assert_eq!(summary, CycleSummary::default());
        assert!(monitor.probe.calls.is_empty());
        assert!(feed.fed.is_empty());
    }

    #[test]
    fn a_failed_feed_is_retried_on_the_next_cycle() {
        let state = state_with_quality_group();
        let probe = FakeProbe::default()
            .scripted("10.100.0.2", &[Some(40), Some(40)])
            .scripted("192.168.1.1", &[Some(20), Some(20)]);
        let mut monitor = QualityMonitor::new(probe);
        let mut feed = FakeFeed {
            interfaces: vec![(3, "loop1".to_string()), (5, "wan1".to_string())],
            fail_feeds: true,
            ..FakeFeed::default()
        };
        let summary = monitor.cycle(&state, &mut feed).unwrap();
        assert_eq!(summary.fed, 0);
        feed.fail_feeds = false;
        // Same measurements, but nothing was marked fed, so
        // the first-cycle feed fires again.
        let summary = monitor.cycle(&state, &mut feed).unwrap();
        assert_eq!(summary.fed, 2);
    }

    #[test]
    fn a_vanished_link_is_forgotten_and_a_new_one_feeds_at_once() {
        let mut state = state_with_quality_group();
        let probe = FakeProbe::default()
            .scripted("10.100.0.2", &[Some(40)])
            .scripted("192.168.1.1", &[Some(20), Some(20)])
            .scripted("10.100.0.9", &[Some(60)]);
        let mut monitor = QualityMonitor::new(probe);
        let mut feed = FakeFeed {
            interfaces: vec![
                (3, "loop1".to_string()),
                (5, "wan1".to_string()),
                (4, "loop2".to_string()),
            ],
            ..FakeFeed::default()
        };
        monitor.cycle(&state, &mut feed).unwrap();
        // tunnel-1 vanishes, tunnel-2 appears.
        state.links.remove("tunnel-1");
        state
            .links
            .insert("tunnel-2".to_string(), link("loop2", "10.100.0.9"));
        feed.fed.clear();
        let summary = monitor.cycle(&state, &mut feed).unwrap();
        assert_eq!(summary.probed, 2);
        // Only the new link feeds (the WAN link is unchanged
        // inside its hysteresis, the old tracker is gone).
        assert_eq!(feed.fed, vec![(4, false, 0.0, 60.0, 0.0)]);
    }

    #[test]
    fn links_missing_from_the_dump_are_probed_but_not_fed() {
        let state = state_with_quality_group();
        let probe = FakeProbe::default()
            .scripted("10.100.0.2", &[Some(40)])
            .scripted("192.168.1.1", &[Some(20)]);
        let mut monitor = QualityMonitor::new(probe);
        let mut feed = FakeFeed {
            interfaces: vec![(5, "wan1".to_string())], // no loop1
            ..FakeFeed::default()
        };
        let summary = monitor.cycle(&state, &mut feed).unwrap();
        assert_eq!(summary.probed, 2);
        assert_eq!(summary.fed, 1);
        assert_eq!(feed.fed, vec![(5, false, 0.0, 20.0, 0.0)]);
    }
}
