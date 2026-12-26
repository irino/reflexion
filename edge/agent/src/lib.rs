// SPDX-License-Identifier: AGPL-3.0-or-later
//! reflexion-agent: the Rust flexiEdge-side agent (Phase 4).
//!
//! The agent registers with a flexiManage-compatible backend
//! using an organization registration token, then holds the
//! device channel (WebSocket) open: it applies the
//! configurations the backend pushes — transactionally, against
//! a dummy target for now — and reports device statistics.
//!
//! The wire protocol is documented in [`protocol`], from the
//! Node backend's own implementation.

/// The device-protocol (agent API) version this agent
/// implements: the flexiManage 6.5.1 line, per the project's
/// golden master. This is what the agent presents to the
/// backend — in the channel `User-Agent` and at registration —
/// where the backend checks it against its own
/// `agentApiVersion` window. It is deliberately *not* the crate
/// version: the crate is 0.1.0, the protocol it speaks is 6.5.1.
pub const PROTOCOL_VERSION: &str = "6.5.1";

pub mod afpacket;
pub mod applications;
pub mod applier;
pub mod carrier;
pub mod cli;
pub mod client;
pub mod config;
pub mod control;
pub mod cradleml;
pub mod cradlepunt;
pub mod daemonconf;
pub mod defaultroute;
pub mod dump;
pub mod edge;
pub mod fwabf;
pub mod healing;
pub mod ikev2cert;
pub mod inject;
pub mod kernelml;
pub mod linkmonitor;
pub mod localcfg;
pub mod monitor;
pub mod multilink;
pub mod nm;
pub mod protocol;
pub mod realtarget;
pub mod recovery;
pub mod simulate;
pub mod stats;
pub mod sync;
pub mod sysinfo;
pub mod ui;
pub mod upgrade;
pub mod vppapi;
pub mod vppgen;
pub mod watchdog;
pub mod zebrawatchdog;
