# reflexion internal design

Per-component internals at summary level: the module layout,
the load-bearing decisions, and where the full specification
lives. The external contracts are in `architecture.md`. Two
documents carry most of the detailed design and are referenced
throughout: `docs/edge/phase5/phase5-design.md` (the
Phase 5 edge design — translator, sync/applier, plane
selection) and
`docs/edge/phase5/phase5-multilink-node-design.md` (the
multilink node). Project history and day-to-day decisions are
in the maintainer's journal (`PLAN.md`), which is deliberately
not part of this repository.

## 1. backend (`backend/`, Apache-2.0)

An axum service in a handful of modules:

- `app.rs` — the router: every Northbound route, the login /
  register / verify handlers, and the response-shaping layer
  (the `Refresh-JWT` header and pagination counters are exposed
  through CORS exactly as the Node backends' `routes/cors.js`
  exposes them, so browser clients can read rotated tokens).
- `resources.rs` / `generic.rs` — the resource collections
  (accounts, organizations, members, tokens, devices,
  tunnels, labels, policies, ...). Most collections share the
  generic document machinery; the ones with server-side
  behaviour (organization creation, account/org selection,
  device listing) have dedicated handlers.
- `device_api.rs` — the device-facing half: registration
  (`POST /api/connect/register`), the WebSocket channel
  (connection registry, job dispatch with strict `ok === 1`
  comparison, statistics polling), and the compressed-frame
  decoding for agent responses.
- `store.rs` — one `Store` enum over two typed sqlx pools
  (`PgPool` / `SqlitePool`; no `AnyPool`). Documents are
  stored as extracted key columns (ids, login name, account
  link, user state) plus one JSON payload column — JSONB on
  PostgreSQL, TEXT on SQLite — mirroring the MongoDB shapes.
  Dialect differences are confined to marked spots: the
  payload column type in the DDL, and the placeholder style,
  including the load-bearing detail that PostgreSQL payload
  writes bind as `$n::jsonb` (a text bind is not implicitly
  converted).
- `config.rs` — a `configs.js`-compatible loader: the Node
  key names, a JSON overlay (`REFLEXION_CONFIG`, profiles
  selected by `NODE_ENV`), and environment overrides via the
  dedicated aliases plus the generic UPPER_SNAKE_CASE rule.
  Defaults are the union of the official and fork defaults,
  the fork winning — the fork is the reference version.
- `auth.rs` — HS256 JWTs signed with `userTokenSecretKey`.
  The token the API accepts as Bearer and the token returned
  in `Refresh-JWT` are the same mechanism; rotation happens
  on login and on account/organization selection.
- `captcha.rs` / `mail.rs` — Turnstile verification with the
  fork's fail-closed semantics (enforced + empty key rejects
  everything), and the SMTP mailer for verification mail
  (sender defaults deliberately use an RFC 2606 address, not
  the fork's own domain).

Auth behaviour, including every quirk in this list, was
measured against both Node backends first:
`docs/auth-verification.md`. The contract the handlers
implement is the golden master; `tests/contract.rs` and
`tests/agent_e2e.rs` (an end-to-end run of the real agent
against the real backend, in-process) hold it.

## 2. api-client (`api-client/`, Apache-2.0)

**Hand-written; there is no generated code and no
regeneration step.** This is a deliberate, evidence-based
decision: the Phase 1b spike (recorded in
`reference/api-client-spike/FINDINGS.md`) showed the standard
generators (progenitor, typify) failing on the golden master
as published — missing `operationId`, `_id`/`id` collisions,
YAML-contaminated enums, proc-macro panics — and producing
tens of thousands of lines whose shapes mismatch measured
backend behaviour where they did compile.

- `models.rs` — the wire types, mirroring the frontend's
  models (which were verified against both real backends):
  tolerant `Option` fields, `_id` renamed to `id`, plain
  `String`s where the backend is the validation authority.
  Each type's doc comment names the golden master schema it
  mirrors; unit tests pin the exact wire shapes.
- `client.rs` / `error.rs` — the transport. It stores the JWT
  from the `Refresh-JWT` header at login, adopts rotations
  from any response, **ignores empty `Refresh-JWT` values**
  (the Node auth middleware sets the header empty when not
  rotating; adopting it would erase the session), decodes an
  empty 2xx body as JSON `null`, and surfaces backend errors
  as `ApiError::Http { status, message }` with the backend's
  own `error` text.

Scope today is the authentication surface plus an
authenticated read (`list_devices`); the models and transport
are the reusable part.

## 3. frontend (`frontend/`, Apache-2.0)

A Dioxus application whose first job was to be the
**reference client**: built against the Node backends before
the Rust backend existed, it pinned the real behaviour the
backend then had to match (see the "Backend behaviour this
client relies on" list in `frontend/README.md` — the
`Refresh-JWT` header, the empty-header trap, the flattened
`user__name`-style member fields, the defaultOrg 500s, and
several upstream endpoints that fail their own validation).

- Navigation is in-memory state, not a router. Styling is a
  single dependency-free stylesheet (`assets/main.css`)
  compiled into the binary, so web and desktop builds render
  identically without external requests.
- The session persists in browser local storage on the web
  build, adopts rotated JWTs, and drops to the login form on
  a 401.
- Resource screens fall into two tiers: fully modelled
  screens (devices, organizations, tokens, members, tunnels,
  path labels, accounts, notifications) and loosely-typed
  collections shown by name with a raw-JSON detail view
  (path selection and QoS policies, firewall, IPsec peers,
  application identifications, VRRP groups, jobs, app store,
  invoices). The second tier is a deliberate staging choice,
  not an oversight: the golden master is the authoritative
  shape for those resources.

## 4. agent (`edge/agent/`, AGPL-3.0-or-later)

The edge agent is one binary; its modules split along the
protocol / translation / application seams:

- `main.rs` — the CLI (`register`, `run`, `status`,
  `rollback`, `plan`, `ui`) with a hand-rolled option parser;
  global `--state-dir` / `--machine-name`.
- `config.rs` — `AgentConfig` and the persisted `Identity`
  (the `machine-id` file, `identity.json` at mode 0600).
- `client.rs` — registration and the channel loop:
  handshake headers (`User-Agent`, `Origin` set to the
  broker's own origin), reconnect handled by `run`'s backoff
  loop in `main.rs`, and the job dispatch
  (`sync-device`, `get-device-stats`, `get-router-stats`).
  Registration currently sends placeholder interface entries;
  real interface discovery has not landed yet.
- `sysinfo.rs` — host facts for the local web UI, split into a
  probing layer (file reads under `/proc` and `/sys`, plus
  `systemctl` / `ip -json addr` / `df` / `journalctl`
  subprocesses — the
  mechanisms the agent already uses) and a pure evaluation
  layer: the system-checker thresholds (the flexiWAN system
  requirements), the parsers, the interface inventory merge
  (`/sys/class/net` link data + `ip` addresses), and the
  netplan editing model. UI interface edits are persisted as
  JSON in the state directory (`ui-interfaces.json`) and
  rendered wholesale to `/etc/netplan/60-reflexion-ui.yaml`;
  the edge playbook does not manage netplan, so the UI owns
  that file (timestamped backup, `netplan generate` gate
  before `apply`, restore on failure).
- `ui.rs` — the local web UI (`reflexion-agent ui`), the
  counterpart of the original flexiEdge's :8080 setup UI. A
  separate long-running mode, independent of registration
  state (initial setup is its purpose; `run` refuses to start
  unregistered). A hand-rolled HTTP/1.1 server on tokio with
  server-rendered pages embedded in the binary — no web
  framework, no frontend build. The presentation follows the
  original's design language (dark-navy sidebar, white topbar,
  pale mint background, white cards, orange primary buttons,
  pill status badges) from one embedded stylesheet; the
  branding is reflexion's own. Pages: Home (device
  information: versions, device ID, registration state,
  service states), System Checker at `/checker` (read-only;
  no auto-fix, unlike the original), Interfaces (real
  inventory from `sysinfo`, static IPv4 editing when running
  as root), Settings (registration state plus a form that
  registers through `client::register`, the CLI's own code
  path), Troubleshoot (the agent units' journals through
  `sysinfo::journal`, plus a `.tar.gz` log archive assembled
  from the journals, checker results, interface inventory
  and versions — a hand-rolled ustar writer over the existing
  flate2 dependency; the identity, the UI password and tokens
  are never read into it), and Advanced (a whitelisted
  service-restart table, and the danger zone: clear the
  applied configuration files, or reset identity + applied
  state, both behind POST confirmation pages). Auth/bind
  model: with an admin password (`REFLEXION_UI_PASSWORD` or
  the `ui-password` state file) the UI serves a form login at
  `/login` (user `admin`) and holds the session server-side
  (random token, HttpOnly + SameSite=Strict cookie, 12-hour
  expiry, logout invalidates); unauthenticated requests
  redirect to `/login`, and the UI may bind any address. With
  no password the bind is forced to loopback and the login
  wall is skipped — the UI is never served unauthenticated on
  a non-loopback address. Plain HTTP only; TLS is out of
  scope for a setup tool on the management segment.
- `protocol.rs` — the frame envelope and the original
  agent's response packaging: zlib+base64 with
  `compressed: 1` and 8192-character `chunk`/`lastChunk`
  splitting, plus the matching decode.
- `edge.rs` — **the translator**: a pure function from a
  request set plus a dev_id → interface-name resolver map to
  an `EdgePlan`. Deterministic, side-effect-free, and total:
  an unknown verb fails the whole translation. It renders
  per-plane variants from one pass (FRR text vs zebra-rs
  YAML; VPP sections vs kernel host commands), including the
  kernel-family tunnel/NAT/firewall renderings (VXLAN,
  GRE + xfrm with algorithm names translated from VPP
  spellings, one nftables table) and the multilink group
  structure. Design: phase5-design.md sections 4–5, 11.7, 12.
- `sync.rs` — **the sync engine** and the `PlanTarget` trait
  (the seam between "what to apply" and "apply it"):
  `interface_names` (resolution through the target),
  `apply_full`, `apply_delta`, plus the multilink hooks
  (`multilink_state`, `router_stats`). The engine implements
  the diff / full-sync / rollback ladder of
  `architecture.md` section 4, and forces a full sync when
  the plane or dataplane in the applied state differs.
  `FileTarget` is the bundled target: it persists the
  resulting plan as `plan-current.txt` (stage + fsync +
  rename) and resolves names by a placeholder convention —
  the seam the physical targets plug into.
- `applier.rs` — two things sharing the state directory: the
  transactional configuration store behind the CLI
  (`current.json` / `previous.json` / `staging.json`; stage →
  validate → atomic swap, previous retained for `rollback`),
  and `AppliedState` (`applied.json`): the last applied
  request set, its plan, the failed flag, and the multilink
  registry.
- `multilink.rs` — the D5 multilink target: the label
  registry (section 5 below) and `MultilinkTarget`, a real
  `PlanTarget` that converges the plugin to the plan's
  multilink lines over the fwabf transports in `fwabf.rs`
  (binary API primary; CLI transport for bring-up, which
  cannot create ACLs on this VPP build and says so), with
  interface resolution through the VPP API client in
  `vppapi.rs`. Attach sets are computed from the plan's
  interface inventory per the design's section 2.3.
- `examples/multilink_live.rs` — the live harness used to
  verify D5 against a running VPP through the agent's own
  code path.

## 5. The label registry (in `edge/agent/src/multilink.rs`)

A port of the original `FwMultilink` bookkeeping: label
name → u8 ID allocation with reference counts and a vacant
pool (fresh IDs smallest-first; a freed ID returns to the
front of the pool and is reused first; unknown-name release
and pool exhaustion are errors). Links are recorded by plan
key, policies by management rule ID, with both
`acl_index → rule id` and `policy_id → rule id` joins
(the plugin's policy dump carries no `acl_index`, so stats
join through the policy ID). The whole state persists inside
`AppliedState.multilink`, so a restart keeps ID assignments
stable.

## 6. ml-core (`edge/ml-core/`, AGPL-3.0-or-later)

The VPP-independent multilink engine: tables and the decision
algorithm, no VPP dependency, fully unit-tested (19 tests).

- Tables: links (label ID set, next hop, interface index, in
  programming order), policies (group lists with per-group
  `GroupOrder` — Priority / LoadBalancing / LinkQuality —
  plus fallback, the default-route override flag, and the
  service-class profile name), attach sets, per-interface
  quality inputs, and the section 2.5 counters.
- `Engine::decide` takes the ACL match result and the FIB
  disposition from the plugin (the plugin owns packet
  handling, the acl plugin lookup and the FIB lookup) and
  returns the decision: forward via a link (the plugin
  imposes that link's load-balance DPO), pass by destination,
  or drop — counting as it goes.
- Quality: threshold eligibility only. Requirement profiles
  default to the G.1010-derived table (design section 9.3)
  and are replaceable at runtime (`set_requirement` /
  `replace_requirements`). Eligibility is hysteresis-filtered
  per (policy, link): the first evaluation applies
  immediately; later flips need `HYSTERESIS_EVALUATIONS`
  (3) consecutive samples. Deleting a link clears its
  hysteresis state, since link indexes shift.

Full semantics: multilink design sections 2, 3 and 9.

## 7. vpp-plugin-multilink (`edge/vpp-plugin-multilink/`, AGPL-3.0-or-later)

The `reflexion-fwabf` plugin, built with the `vpp-plugin`
crate (0.3.0) over `ml-core`:

- **Node**: registered on the `ip4-unicast` feature arc in
  the ABF position (before `ip4-lookup`); attaching a policy
  to an interface enables the feature there, detaching the
  last one disables it. The packet path is a hand-written
  frame walker (`src/datapath.rs`) — the crate's generic
  feature walker cannot enqueue to a DPO's next node, which
  the ABF-style imposition requires.
- **Per packet**: attached policies in attach-priority
  order; ACL match through the acl plugin; first match wins;
  the node's own FIB lookup drives the default-route gate;
  `ml-core` decides; the chosen link's load-balance DPO
  (built once at link add) is imposed.
- **C shim** (`src/shim.c`): bridges what the crate's bindgen
  surface does not cover — the acl plugin's method table
  (via `vlib_get_plugin_symbol`), the FIB lookup and egress
  resolution, interface state, and per-link DPO construction
  (`dpo_copy()` pins the contributed DPO; `dpo_lock()` is
  not exported by 27.02's libvnet).
- **Control surface**: the fwabf CLI (`link`, `policy`,
  `attach ip4`, `quality`, `quality-requirements`, `show
  fwabf …`) and the binary API (`reflexion_fwabf.api`:
  control messages plus the stats dump/reset), sharing one
  control implementation over the `ml-core` engine. Plugin
  state sits behind a single mutex taken once per frame on
  the data path — a recorded simplification of the design's
  per-worker sharding (design section 4, D3 notes).
- **Builds**: the in-tree build targets the pinned VPP
  **27.02** daily; the pre-D4 tree builds against **26.06**.
  Three 27.02 incompatibilities are bridged outside or
  inside the vendored crates (the removed `vlibmemory`, a
  signature change in the vendored `vpp-plugin`, a struct
  change in the vendored `vpp-plugin-api-gen`), each
  documented in the vendored copies' `REFLEXION-PATCH.md`
  and in this crate's README. One robustness finding from
  D5 is recorded in the design: the vendored api-gen's
  dispatch casts the received buffer before length
  validation, so the agent's client always sends messages at
  exactly the generated size.

Verification state and the remaining hardware work are in
this crate's README and the multilink design's status lines.
