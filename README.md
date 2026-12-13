# reflexion

**reflexion** (Rust Enhanced FLEXIwan based Overlay Network) is a
clean-room Rust reimplementation of the flexiWAN SD-WAN stack —
the flexiManage management plane and the flexiEdge router — built
to stay wire- and API-compatible with the system it replaces.

It exists because the original stack's cost is no longer the
features but the upkeep: a Node.js management backend and a
Python edge agent, each with a large dependency tree to keep
secure, a MongoDB database under the SSPL, and a closed-source
VPP plugin at the heart of its multilink feature. reflexion
rebuilds the same system in Rust, component by component, against
contracts pinned down from the original's measured behaviour —
and opens up the parts that were closed.

## What is improved over flexiWAN

- **One language, small dependency surface.** The Node.js backend
  and the Python agent are replaced by Rust crates (management
  backend, Dioxus frontend, edge agent, VPP plugin). The security
  maintenance burden of two large interpreted dependency trees —
  the project's stated reason for the rewrite — goes away.
- **No MongoDB, no SSPL.** The document store is PostgreSQL with
  JSONB payloads (extracted key columns + one JSON column per
  document, mirroring the MongoDB shapes). A single-binary form
  with embedded SQLite is available for small installs; the same
  `Store` type serves both.
- **One frontend codebase for web and desktop.** The management
  UI is a Dioxus application: the same Rust code builds for the
  browser (wasm) and for desktop.
- **The multilink plugin is open and specified.** flexiWAN's
  fwabf VPP plugin is closed source; reflexion reimplements it in
  Rust (`vpp-plugin-multilink` + the VPP-independent `ml-core`)
  with its semantics written down in a design document, an
  fwabf-compatible CLI and binary API, and unit tests.
- **Quality-based routing is a documented model, not a black
  box.** flexiWAN documents its QBR only as "fully autonomous,
  no thresholds to configure", with the formula inside the closed
  plugin. reflexion uses threshold eligibility: per-service-class
  requirement profiles whose defaults are derived from ITU-T
  G.1010, replaceable at runtime, with hysteresis against
  flapping. The management UX stays threshold-free, exactly as
  flexiWAN documents it — the table ships as built-in defaults,
  not as user-facing settings.
- **Selectable control plane and data plane.** The routing
  daemon is FRR (vtysh text) or zebra-rs (YANG-shaped YAML); the
  forwarding plane is VPP+DPDK, VPP+AF_XDP, the kernel FIB, or
  cradle-rs (eBPF). The original fixes one combination.
- **Component-wise licensing.** Instead of one monolithic AGPL,
  each component carries the license its provenance requires
  (Apache-2.0 / AGPL-3.0-or-later) with a one-line SPDX header
  per file. See `LICENSING.md`.
- **The API contract is a tested artifact.** Compatibility is
  not a promise but a golden master
  (`reference/golden-master.yaml`: 155 operations, 100 paths,
  171 schemas) that the backend's contract tests, the API
  client's model tests and the frontend are all checked against.

## What stays compatible

- The Northbound REST API: all 155 golden-master operations,
  including the behaviours the upstream OpenAPI does not
  describe (login is `POST /api/users/login`, the JWT travels in
  the `Refresh-JWT` response header, an `APIKEY` header alone
  does not authenticate).
- The device protocol: registration at
  `POST /api/connect/register`, the WebSocket device channel,
  the `{entity, message, params}` job vocabulary, the
  `sync-device` request-set model, and the original agent's
  response format — zlib+base64 compression (`compressed: 1`)
  with 8192-character chunking included.
- The edge configuration flow: routes are installed by the
  routing daemon into the kernel FIB and reach VPP through
  linux-cp, as on the original flexiEdge (which used VPPSB
  tap-inject for the same job).

## Components

| Component | What it is | License |
|---|---|---|
| `backend/` | Management backend (Northbound API, device channel, store) | Apache-2.0 |
| `frontend/` | Management UI in Dioxus (web + desktop) | Apache-2.0 |
| `api-client/` | Hand-written Rust client for the Northbound API | Apache-2.0 |
| `edge/agent/` | Edge agent: registration, channel, translator, sync engine | AGPL-3.0-or-later |
| `edge/ml-core/` | Multilink selection engine (VPP-independent) | AGPL-3.0-or-later |
| `edge/vpp-plugin-multilink/` | The `reflexion-fwabf` VPP plugin (Rust) | AGPL-3.0-or-later |
| `ansible/edge/` | Edge host setup (Ubuntu 26.04 VM) | Apache-2.0 |

The agent's AGPL components contain the parts ported from the
flexiWAN (AGPL) agent; the plugin is AGPL because it combines
with `ml-core`. The full audit is `LICENSING.md`.

## Documentation

Start with the user guide; developers should read the
architecture (external design) and internal design documents.
Every document has a Japanese twin (`*.ja.md`) with the same
content.

| Document | Audience |
|---|---|
| `docs/user-guide.md` | Operators: deployment, the agent CLI, the management workflow, operations |
| `docs/architecture.md` | Developers: components, contracts, the sync and plan models, plane matrix |
| `docs/internal-design.md` | Developers: per-component internals, with pointers to the full specifications |
| `docs/edge/phase5/phase5-design.md` | The Phase 5 edge design (translator, sync/applier, plane selection) |
| `docs/edge/phase5/phase5-multilink-node-design.md` | The multilink node specification (semantics, CLI/API, G.1010 defaults) |
| `docs/edge/phase5/ed18-wan-af-packet-tc-design.md` (+ `.ja.md`) | ED-18 design: WAN af-packet + tc HTB egress scheduling, LAN on DPDK (design only) |
| `docs/edge/phase5/phase5-frr-vpp-sync-findings.md` | How the original flexiEdge syncs FRR routes into VPP (VPPSB) |
| `docs/edge/phase5/phase5-dataplane-comparison.md`, `phase5-dataplane-performance.md` | Data-plane comparison and measured/literature performance notes |
| `docs/golden-master-decisions.md`, `golden-master-diffs.md` | How the API contract was fixed, item by item |
| `docs/aikonlee-vs-upstream-diff.md` | The reference fork (aikonlee v6.5.1) vs upstream flexiWAN v6.3.37 |
| `docs/auth-verification.md` | Measured authentication behaviour of the original backends |
| Per-crate `README.md` files | Component-level usage and verification notes |
| `docs/compatibility.md` | Versioning, the flexiWAN baseline, pinned component versions, the plane matrix, known limitations |
| `docs/sqlite-standalone.md` | Measured fleet-size ceiling of the embedded SQLite store form, and when to migrate to PostgreSQL |
| `CHANGELOG.md` | Release notes and the entry discipline; the pre-release state until the first tag |
| `docs/phase6-validation-runbook.md` | Phase 6 real-traffic validation: lab topology, ordered test procedures P6-01–P6-21, evidence and results recording |
| `docs/open-items.md` | The register of everything deferred, undecided or not yet validated |
| `LICENSING.md`, `reference/README.md` | License layout and the provenance of the reference material |

The design documents are the current specification; the
investigation records under `docs/` are the evidence they
rest on and are referenced from them.

## Project status

The implementation is complete through Phase 5 in the
development environment: backend, frontend, API client, agent
(translator, sync engine, real multilink target), the ml-core
engine and the VPP plugin are implemented and tested, and the
plugin has been exercised live against VPP 26.06 and the pinned
27.02 daily up to the control plane and the agent's binary-API
round-trip. What remains is Phase 6: verification on real
hardware / a real VM — actual traffic through the multilink
node, DPDK on physical NICs, the Edge Ansible run end to end.
Until then, do not treat the edge data plane as
production-verified. Project history and day-to-day decisions
live in the maintainer's project journal (`PLAN.md`, kept
outside this repository).
