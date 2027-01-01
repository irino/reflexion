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
- `openapi.rs` — the backend's own OpenAPI document,
  generated from the handlers with utoipa (BE-03; see the
  closing paragraphs of this section).
- `store.rs` — one `Store` enum over two typed sqlx pools
  (`PgPool` / `SqlitePool`; no `AnyPool`). Documents are
  stored as extracted key columns (ids, login name, account
  link, user state) plus one JSON payload column — JSONB on
  PostgreSQL, TEXT on SQLite — mirroring the MongoDB shapes.
  Dialect differences are confined to marked spots: the
  payload column type in the DDL, and the placeholder style,
  including the load-bearing detail that PostgreSQL payload
  writes bind as `$n::jsonb` (a text bind is not implicitly
  converted). The SQLite form is the standalone deployment:
  connecting creates a missing database file and selects WAL
  journalling (BE-05), so first boot needs no pre-created
  file and the user guide's online-backup procedure can take
  a consistent `VACUUM INTO` copy while the backend runs.
  `examples/load_harness.rs` is the rerunnable fleet-size
  measurement behind `docs/sqlite-standalone.md` (compiled
  under `--all-targets`, never run by the test gate); it
  seeds each device's statistics document to the retention
  cap, because a statistics poll rewrites that whole
  document, and parks the periodic poll through the
  `statsPollPeriod` config key (the fork's key, 30 s
  default) so rounds are deterministic.
- `config.rs` — a `configs.js`-compatible loader: the Node
  key names, a JSON overlay (`REFLEXION_CONFIG`, profiles
  selected by `NODE_ENV`), and environment overrides via the
  dedicated aliases plus the generic UPPER_SNAKE_CASE rule.
  Defaults are the union of the official and fork defaults,
  the fork winning — the fork is the reference version.
- `secrets.rs` — the OP-06 startup hardening over the
  loader: an explicitly configured placeholder token secret
  refuses startup (the only bypass is the dedicated
  `ALLOW_DEVELOPMENT_SECRETS` flag), an unset secret is
  generated from the OS RNG and persisted mode-0600 next to
  the database (environment and overlay values take
  precedence and the file is untouched when both secrets are
  provided), a group/other-readable secrets file refuses
  rather than being silently tightened, and the
  previous-key slots (`USER_SECRET_KEY_PREVIOUS` /
  `DEVICE_SECRET_KEY_PREVIOUS`) are what rotation verifies
  against while signing uses the current secret. The loader
  tracks which keys were set explicitly to make the
  placeholder distinction, and its `Debug` rendering redacts
  secret values.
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

The backend also generates its own OpenAPI document
(utoipa, `src/openapi.rs`; committed artifact
`backend/openapi.json`, regenerated with `cargo run --bin
gen-openapi -- openapi.json`), and `tests/openapi_diff.rs`
diffs it against the golden master in CI (BE-03, the
PLAN §6 step-2 mechanism). The diff is structural: the
operation set must match the golden master's (and the
literal router in `app.rs`), and for the annotated
surface the request/response schema shapes and success
statuses must match. The annotated surface is where real
Rust types exist — the auth handlers, the typed
create/select bodies, device registration, and the
fixed-shape responses modelled as DTOs in `openapi.rs`.
Everything else is a document operation whose handlers
exchange schemaless JSON payloads; the generated document
lists those operations with deliberately empty (free-form)
schemas and the diff compares only their paths and
methods — no precision is claimed that the types do not
prove. Every shape divergence on the annotated surface is
recorded in `backend/openapi-deviations.yaml` with a
reason: `deliberate` entries are the measured or designed
backend contract (required-ness enforced in validation
code rather than types, the recorded
`docs/api-client-coverage.md` disagreements, response
bodies the golden master leaves undeclared), and
`undecided` entries — currently one, the member-invite
request shape — are maintainer decisions, printed by the
test run and listed in `docs/golden-master-decisions.md`.
Unrecorded divergences and stale records both fail the
diff.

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

- `models/` — the wire types, mirroring the frontend's
  models (which were verified against both real backends):
  tolerant `Option` fields, `_id` renamed to `id`, plain
  `String`s where the backend is the validation authority.
  Each type's doc comment names the golden master schema it
  mirrors; unit tests pin the exact wire shapes. Types live
  in one module per resource group; a schema several
  resources embed is defined once, in the module of the
  resource that owns it.
- `client/` / `error.rs` — the transport and the endpoint
  methods (one module per resource group, mirroring
  `models/`). The transport stores the JWT from the
  `Refresh-JWT` header at login, adopts rotations from any
  response, **ignores empty `Refresh-JWT` values** (the Node
  auth middleware sets the header empty when not rotating;
  adopting it would erase the session), decodes an empty 2xx
  body as JSON `null`, and surfaces backend errors as
  `ApiError::Http { status, message }` with the backend's own
  `error` text.

Coverage is complete: every one of the golden master's 155
operations has a method on the client (BE-02, patch 26). The
operation-by-operation checklist — typing per operation and
every place where the Rust backend's measured behaviour
diverges from the golden master — is
`docs/api-client-coverage.md`. Bodies the golden master
leaves free-form are passed through as `serde_json::Value`
and marked "untyped-by-spec" there rather than given
invented types.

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
  collections (path selection and QoS policies, firewall,
  IPsec peers, application identifications, VRRP groups, jobs,
  app store, invoices) listed by name with a per-field editor
  (`frontend/src/editor.rs`, FE-02): the modelled fields —
  names, scalar types, enum values, required markers — come
  from the golden master, which stays the authoritative shape
  for those resources. An edit operates on a draft clone of
  the fetched document and controls mutate only the paths
  they model, so fields the editor does not model survive an
  edit round-trip verbatim (the backend is permissive generic
  CRUD for most of these collections; losing unmodelled fields
  would be data loss). Subtrees the golden master itself
  declares free-form (QoS `outbound`/`inbound`, ML/firewall
  `classification`, a purchased application's `configuration`,
  job payloads) are edited as JSON inside the structured form,
  and the raw-JSON document view remains as an advanced
  fallback. Collections with no write endpoint (jobs, the app
  store catalog, invoices) get the same form read-only; the
  catalog additionally offers purchase. Validation is not
  stricter than the backend's acceptance: required markers
  are shown, saving is always attempted, and backend errors
  surface as-is.
- The management dashboards (FE-05) are three screens over
  existing reads only: network connectivity (device documents
  plus the tunnel list; per-interface `internetAccess` from
  the link monitor when reported), the world map (device
  `coords` on a self-contained equirectangular coordinate
  plot — no tile service and no bundled coastline dataset,
  so the plot is an honest graticule with markers, and
  devices without valid coordinates are listed), and traffic
  PPS/BPS (per-device stored-statistics series aggregated
  client-side into inline-SVG rate charts; the backend's
  `rx_bps`/`tx_bps` are byte rates and are labelled B/s).
  Projection, aggregation, downsampling and axis scaling are
  pure functions in `frontend/src/dashboard.rs`, unit-tested
  on the host. Healing state is not presented: it rides in
  the agents' statistics entries, which the backend's
  stored-statistics conversion does not retain, so no API
  read carries it. The api-client gained the two shapes the
  dashboards genuinely need: `Device.coords` and the rate
  fields on `DeviceStatistics` rows.

## 4. agent (`edge/agent/`, AGPL-3.0-or-later)

The edge agent is one binary; its modules split along the
protocol / translation / application seams:

- `main.rs` — the CLI entry point and dispatcher
  (`register`, `run`/`daemon`, `start`, `stop`, `reset`,
  `show`, `dump`, `cli`, `simulate`, `configure`, `status`,
  `rollback`, `plan`, `ui`, `version`); global
  `--state-dir` / `--machine-name`. The option parser and
  the fwagent-parity handlers live in `cli.rs`.
- `cli.rs` — the argument parser shared by every subcommand
  (the original's underscore option spellings are normalized
  to kebab-case; short options mirror the original's letters
  and may be bundled) and the fwagent-parity command handlers
  (`start`, `stop`, `reset`, `show`, `dump`, `cli`,
  `configure`, the `version` table), each returning
  (exit code, output) so tests assert on both. Also a
  self-contained SHA-256 (FIPS 180-4, known-answer tested)
  for the configuration signature — no hash crate is in the
  dependency set.
- `control.rs` — local control of the persisted state,
  shared by the CLI and the web UI's Advanced page: clearing
  the applied state, resetting the device, the
  connection-stopped flag the channel loop polls (the
  `stop`/`start` mechanism), PPPoE clearing in the UI's
  netplan edit store, and data-plane service start/stop.
- `dump.rs` — the support archive (the original's
  `fwdump`): a hand-rolled ustar writer plus gzip over the
  existing flate2 dependency, and the member collection
  whose redaction is by construction (see the parity table
  below). Shared by the UI's log download and
  `reflexion-agent dump`.
- `simulate.rs` — the load simulator: a persisted registry
  of fake devices under `<state-dir>/simulate/`, each with
  its own machine id, registration, and file-target sync
  engine, held connected until interrupted.
- `config.rs` — `AgentConfig` and the persisted `Identity`
  (the `machine-id` file, `identity.json` at mode 0600).
- `client.rs` — registration and the channel loop:
  handshake headers (`User-Agent`, `Origin` set to the
  broker's own origin), reconnect handled by `run`'s backoff
  loop in `main.rs`, and the job dispatch
  (`sync-device`, `get-device-stats`, `get-router-stats`).
  The loop also polls the connection-stopped flag
  (`control.rs`) once a second and drops the channel when it
  appears — the `stop` mechanism. Registration sends the
  host's real interface inventory: `sysinfo` derives each
  interface's devId from its canonical sysfs path (PCI
  `pci:DDDD:BB:SS.FF` with the function zero-padded to two
  hex digits, USB `usb:usb<N>/<port>/<port>:<c>.<i>`, and
  the name-based VLAN form `vlan.<tag>.<parent devId>` for
  `<parent>.<tag>` names over a PCI parent), and
  registration reports the usable interfaces (loopback and
  devId-less interfaces are excluded, duplicates by devId
  dropped) with driver, MAC, MTU, link state and addresses,
  plus an `ip_list` built from their addresses. A host with
  no usable interface registers with the placeholder pair
  and a warning on stderr; the list is never padded.
  `get-device-info` and `get-device-stats` re-probe the
  same inventory per call and report the same interfaces
  (the placeholder pair when the fallback applies). Known
  limitation: registration sends no gateway, so the
  backend classifies every reported interface as LAN.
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
  service states), System Checker at `/checker`
  (requirement checks evaluated by `sysinfo::evaluate`;
  since patch 53, the safely-fixable lines offer a per-check
  auto-fix behind a POST confirmation page — raise
  `vm.nr_hugepages` to 1024 at runtime (withheld while the
  `vpp` service runs, since a running VPP only takes pages
  at start), and start a probed unit — `vpp` / `frr` /
  `zebra-rs` / `reflexion-agent` — that is inactive or
  failed. Fixes are decided by `evaluate` from the gathered
  facts, need root, and run only on the operator's explicit
  confirmed action, after which the line is re-evaluated and
  its fresh verdict reported. Everything else stays
  advice-only: no package operations, no network or NIC
  changes, nothing reboot-bound), Interfaces (real
  inventory from `sysinfo`, static IPv4 editing when running
  as root), Settings (registration state plus a form that
  registers through `client::register`, the CLI's own code
  path), Troubleshoot (the agent units' journals through
  `sysinfo::journal`, plus a `.tar.gz` log archive from
  `dump.rs` — the identity, the UI password and tokens are
  never read into it), and Advanced (a whitelisted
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
  a non-loopback address. Transport (AG-04): plain HTTP by
  default. With an HTTPS certificate pair — the `--https-cert`
  / `--https-cert-key` flags, or the
  `REFLEXION_UI_HTTPS_CERT` / `REFLEXION_UI_HTTPS_CERT_KEY`
  environment variables — the same single port serves HTTPS
  instead: TLS is terminated with rustls (provider pinned to
  `ring`, as in the backend) in front of the unchanged
  hand-rolled HTTP/1.1 handling. The tri-state mirrors the
  backend's `httpsCert` / `httpsCertKey` scheme: neither set
  → plain HTTP only, stated in the startup log; both set and
  loadable → HTTPS; only one set, or a file that cannot be
  read or paired → startup fails with the file named. The
  backend's analogue has two listeners and an HTTP→HTTPS
  redirect; the UI has one port, so while a pair is
  configured the port speaks TLS only — no plain HTTP
  alongside, no redirect. The session cookie gains the
  `Secure` attribute while TLS is active. TLS is orthogonal
  to the bind rules above: a password-less UI with a pair
  still binds loopback only, now over HTTPS.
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
- `defaultroute.rs` — the WAN default-route candidate
  model (F60): candidate derivation inputs, the runtime
  overlay (`default-route-runtime.json`: monitor verdicts,
  carrier, learned gateways), effective-metric ranking
  (carrier exclusion, 2,000,000,000 monitor watermark,
  equal-metric ECMP), and the pure per-plane renderers
  (VPP path preference ranks, kernel forwarding table 199
  routes/rules, zebra-rs winning-group entries). The
  translator (`edge.rs`) derives candidates; the real
  target converges them (VPP direct FIB under the agent's
  own FIB source via the route-v2 binary API in
  `vppgen.rs`, kernel table/rules, cradle document merge
  in `cradleml.rs`); observers in `linkmonitor.rs` write
  only the overlay and ask the sync engine to re-converge.
  Since patch 191 that request runs a dedicated runtime
  re-convergence (`reconverage_runtime` handing the
  applied plan to `converge_runtime` under the target
  lock; failure or cross-plane state escalates to the
  ordinary full sync) instead of the request-set diff,
  whose empty-diff Noop absorbed overlay changes in
  tranche 25 (F61), and candidate carrier is resolved Tranche 27 PASSed F65/F67 and plane-switch residue and left F66 cradle `fwd` VRF PARTIAL (IPv4 PASS, IPv6 FAIL F68); tranche 28 FAILed cold-state ND again (F68 continued, IPv4 PASS, management default unchanged; flower rendered but pref-1 counter flat over 12 NS, no WAN escape, no NA; legs 3-4 not run by the stop condition) and exposed F69 (every apply after the first 502 on the ingress/clsact teardown name mismatch, retract included; fixed in code patch 201). Ordering analysis: cradle TC is a tcx link attach, not a clsact filter (aya 0.14 auto-selects tcx on kernel >= 6.6), tcx ingress runs before clsact filters, XDP passes the NS and tcx `l3_forward_v6` consumes it, so the flower pref 1 is behind it and unreachable -- not a match-condition problem (high confidence; bpftool measurement not yet taken, confirmation pending tranche 29). An own tcx prepend is the leading workaround but needs embedded eBPF and link lifecycle work, is locally unproven and is not implemented; the upstream datapath punt remains the proper fix. Tranche 29 confirmed the tcx placement by bpftool measurement (cradle_tc/cradle_egress link attach, kernel 7.0.0-48-generic), F69 re-apply/retract passed but recovery failed on new F70 (post-retract empty-hook Invalid handle absent shape; fixed in code patch 203 by a qdisc-show readback gate, empty cradle shapes no longer render the fwd VRF in patch 204), cold-state ND FAILed F68 continued and leg 4 was FAIL/unproven; tranche 30 ran all legs (after one deployment-scp approval-timeout stop and resume): leg 1 F70 PARTIAL (Invalid handle resolved, recovery applies 200 in both cycles, retract cand-off 502 four times on new F71), kernel QoS same-shape PASS, leg 2 A tcx-prepend PARTIAL with the core proven (order, cold-state ND, no WAN escape, unicast unregressed; pin adopt and SVI unproven, strict criteria unmet, no B switch), leg 3 cold-state ND / same-shape PARTIAL (all shapes 5/5, retract 502 F71, MLD unproven), direct-.deb not run, VM cleanup done configVersion 1031 with the br1 residue resolved. F71 was declaration-vs-nested-reference confusion (a trimmed `vrf:` match let a nested reference satisfy the top-level declaration, and `routing_yaml` rendered nested references unconditionally); patch 206 drives both halves from one shared predicate, gates the show-vrf assertion on the declaration pair, and applies the same distinction to the candidate/steering merge and readback. F72: a zebra-rs restart evaporated the applied document, forwarding VRF and tcx attachments with no re-convergence path; patch 207 adds a zebra watchdog that restores the saved plan through the engine full sync, keeping the single applier -- tranche 31 measured the reservation: the post-restart running-config is empty {} and the leg PASSed with no manual apply. F73: the bridge addr6 never crossed the add-switch boundary; patch 208 carries it syncgen -> add-switch -> cradle/VPP SVI rendering, while the kernel plane rendering no switch bridge at all stays a named parity residue. A production implementation still needs: the predicate extension (multicast-only punt lets the unicast NA be consumed; link-local-destination plus NS/NA made cold state pass end to end), a bpffs pin answer (pins uniformly EPERM in tranche 30 but a prog pin succeeded in tranche 31, cause undetermined; hold the link fd and re-attach in order on restart), a VLAN-local-destination unicast decision, and an eBPF license decision kept consistent with the agent's AGPL-3.0-or-later layout. Tranche 32 ran all legs as judged: leg 1 F74 PARTIAL (SVI echo IPv4/IPv6 5/5 in both rounds, SVI half resolved; bridge transit both directions and iperf all 0/5, LAN frames L2-flooded to another bridge member instead of L3-forwarded via the WAN), leg 2 A cold-state ND PASS (gateway/client2/reverse ping6, IPv4 both directions and the WAN gateway all 5/5, no WAN-B escape, iperf about 373/395 Mbit/s sender SUM single-VM veth; F68 resolved), leg 3 same-shape PARTIAL (ARP and ff02::1/ff02::2 answered, no broadcast/DHCP/multicast WAN escape, plain DIA all 5/5, kernel QoS HTB retract/re-apply all 5/5, RS captured on the LAN, RA response unproven), leg 4 MLD unproven (no report in the join/query capture windows; one delayed MLDv2 report observed during leg 5, not judged a product defect), leg 5 VLAN FAIL as recorded limitation F75 (tagged ARP/NS punted and answered; tagged local-destination unicast echo not punted, forwarded out WAN-A, 0/5), leg 6 restart order PASS (both orders, no manual apply, iperf about 456/426 Mbit/s), leg 7 retract residue PASS (no VRF/br1/punt-or-cradle tc/bpffs residue), direct-.deb not run, VM cleanup done configVersion 1106. F74's transit mechanism is narrowed by the evidence: bridge-port ingress L3 transit is absorbed by cradle L2 forwarding and never rises to the SVI/FIB path. Patch 214 implements the transit fix in code: a local_macs map in reflexion_punt punts destination-MAC frames for bridge SVI MACs only, collected at converge time from the plan's svi_interfaces; routed-port MACs stay out so WAN transit keeps cradle's L3 stage, and kernel bridge local delivery plus fwd-VRF forwarding then carry transit. VRRP virtual-MAC transit is not covered. Limits stay named: tranche 33 proved the patch 214 datapath effect for the transit core live (both directions 5/5, iperf about 338/296 Mbit/s, TTL/hop-limit decrement), but one LAN ARP request and one NS flooded to the other bridge member, assessed near-conclusively as post-punt kernel-bridge flooding (cradle XDP does not flood plain-bridge BUM per pinned disassembly; TC l2_switch is not reached because the punt TCX_PASS ends the tcx chain; one host-originated BUM non-leak remains unexplained). BUM flooding to all members is the switch semantics shared by the VPP bridge domain, cradle L2_MEMBERS and the kernel bridge, so the 'no LAN ARP/NS leak' criterion cannot be met under switch semantics; member isolation would be a semantics change from the original/VPP form; by maintainer decision (2026-12-26) switch semantics are accepted and member isolation is not implemented, so the F74 remainder was proved by the tranche-34 member-to-member L2 leg (leg 1 member-to-member L2 PASS and leg 2 direct mechanism proof PASS, leg 3 MLD/RA PARTIAL/unproven, leg 4 direct-.deb fallback not run, leg 5 F75 recorded limitation only, no new finding, VM cleanup done configVersion 1171; F74 closed on the tranche-32 SVI half, tranche-33 transit core and tranche-34 member L2/mechanism proof under accepted switch semantics, MLD/RA and F75 separated as remainders, no parent closes, 21 parents unchanged), with no datapath change made and F74 closed. MLD capture and RA response stay unproven (tranche 33 legs 2-3; no RA daemon present), and F75 (VLAN tagged local-destination unicast forwarded out the WAN; saved VLAN deviceType deferred) is a recorded limitation only, fix not started, decision at VLAN implementation time. ED-02b.1/b.2, ML-01a and ED-02a.4/b.4 not closed; no parent closes, 21 parents unchanged.
  from the physical netdev through sysfs, not the
  linux-cp tap. The kernel table-199 read treats the
  absent table as empty through the classifier shared
  with the multilink band table (F62, patch 192), and
  both zebra-rs writers verify the native-YAML readback
  (`show running-config yaml`; the vtysh form answers
  brace syntax) and reject an `error reply:` apply
  result by name (F63, patch 193).
  Tranche 35 record (F76-F81): Tranche 35 (2026-12-27, cradle completion legs) ran: A2 IPv6 PASS, B1 multilink core PASS, B2 quality PASS, B3 carrier PASS, B5 ECMP PASS; A1 NAT/firewall FAIL (F76), A4 LAN-NAT FAIL (F76), A3 tunnel FAIL (F77), A7 IKEv2 FAIL (F78), A5 QoS FAIL (F79: HTB caps effective, DSCP marking and reverse-policer distinction absent), A6 PARTIAL, B4 IPv6 multilink PARTIAL (priority leg unproven; lab peer address loss), B6 tunnel egress blocked (A3 premise), B7 PARTIAL with BGP FAIL (F80: zebra-rs document rejection), B8 blocked. Disclosure notes appeared in no apply (F81). VM cleanup done, configVersion 1270. No closure is claimed (ED-02a.4/b.4, ED-08, ED-02f.4, ED-04d and AG-09b are not all-legs-pass); 21 parents unchanged. Maintainer decision 2026-12-27 (recommended form, no exceptions): the F76-F78 fail-open shapes get named fail-closed refusal -- firewall deny, LAN-NAT (1:1 and port-forward), tunnel and IKEv2 (PSK and certificate) immediate; masquerade alone is disclosed and watched until the bridge-punt probe; the bridge punt is the mainline fix and a failed probe formalises the restriction; cradle stays a required variant; the upstream report is draft-only (separate owner); F79 stays in the disclosed-acceptance frame. Live re-verification is tranche 36 after push.

  Tranche 36 record: Tranche 36 (2026-12-27, F76-F78 bridge-punt probe; a probe tranche -- manual establishment is method proof only, not a product pass) ran: leg 0 guard/F81 established (masquerade alone applies with its disclosure note matching reality; firewall deny / LAN-NAT / tunnel / IKEv2 refused by name with HTTP 502, configVersion unchanged, no partial apply, DIA kept); F76 PARTIAL -- bridge core established (manual tcx punt of routed-port-destination IPv4 ahead of cradle_tc made masquerade and LAN-NAT work in both directions, fragment/ICMP-error, priority/swap steering and bridge regression established, no plaintext or untranslated egress in the relevant captures), but firewall deny in the product rendering did not work: under the fwd VRF the nftables forward hook sees IN=fwd rather than the physical ingress name, so the iifname rendering must be corrected (F76 sub-mechanism, no new finding number); load-balancing did not distribute (single-nexthop kernel table, egress WAN-B only; disclosed, not established); with punt combined DSCP marking reached the wire (EF) while reverse-policer distinction remained absent (F79 remainder), HTB caps stayed effective; transition leak-window quantification was not run (disclosed). F77 not established: tunnel decapsulation is consumed at the XDP stage (cradle_xdp) and never reaches the TC punt, and enslavement / static-neighbour / port / GRE forms all failed to carry traffic. F78 PARTIAL: charon started in the fwd VRF established the SA and re-established after restart, but inner traffic failed (F77-dependent) and peer-origin initiate did not establish; fail-closed held (no plaintext egress). No new findings. VM cleanup done, configVersion 1388, all interfaces unassigned, AF-XDP restored, no residue. No closure is claimed; 21 parents unchanged, and the guard is not lifted. Concurrent product work (separate owner) implements the F76 punt extension A -- routed-port-destination IPv4 punted to the kernel via reflexion_punt, with the nftables forward/input/classify iifname rendering corrected to work under the fwd VRF -- but guard lifting waits for that implementation plus a passing re-verification; the tunnel/IKEv2 guards stay. F77/F78 remain a next-stage decision (D probe, disabling eBPF on routed ports, or formalising the restriction), undecided here.

  Tranche 37 record: Tranche 37 (2026-12-27, F76 punt re-verification; the guard was temporarily lifted only in a verification build, the product build guard intact) ran all legs: leg 0 guard PASS (deny outbound/inbound, port-forward, LAN-NAT, tunnel none and IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept); leg 1 masquerade PASS; leg 2 punt direct proof PASS (tcx order reflexion_punt before cradle_tc, routed_macs, run_cnt rising); leg 3 QoS PASS (HTB caps effective, DSCP EF on the wire; reverse-policer distinction appeared and is recorded only, with no upgrade of F79); leg 4 steering PASS after a lab-shape supplement (priority/swap), load-balancing single-egress only as a disclosed remainder; leg 5 bridge PASS; leg 6 transition/restart PASS; leg 7 transition leak window: leak present, no pass claimed (1,044 packets in 10 clusters of about 0.19-0.24 s each, all untranslated, steady-state deny effective, mechanism undetermined); leg 8a deny PASS, 8b LAN-NAT 1:1 PASS, 8c inbound deny-all PASS, 8d port-forward FAIL (new F82), 8e deny+LAN-NAT PASS. F82: backend syncgen flattened `classification.destination.ipProtoPort`'s contents into `destination` while the agent reads `destination.ipProtoPort.interface`, so port-forward (and nat1to1 in the same shape) in the saved shape always failed apply on every plane; fixed in patch 225, live re-verification pending, no pass claimed. VM cleanup done, configVersion 1482, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay); the transition leak-window mechanism and the guard-lifting decision are the next stage.
  Tranche 38 record: Tranche 38 (2026-12-28, F82 live re-verification, transition leak-window mechanism, F83) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); cradle (verification build, deny/LAN-NAT guard only lifted) port-forward PASS and nat1to1 PASS with no untranslated LAN source on the wire, edgeAccess PARTIAL; kernel port-forward PASS, nat1to1 PASS, edgeAccess PARTIAL; AF-XDP traffic established on all three shapes but PARTIAL. F82 is resolved live on all three planes. edgeAccess on the non-designated WAN passes through on every plane (the ACL binds only the designated interface; the other WAN carries no inbound policy) — recorded as a semantics observation with no finding number; whether inbound deny-all extends to every WAN is a maintainer decision, not decided here. Leg 2 transition leak window: mechanism proven on the nft side, no pass claimed (1,276 packets, 12 clusters, about 0.185-0.242 s each, all untranslated; the punt run count stayed at full rate through the clusters while the nft sampler caught the table absent or incomplete — the rebuild_nft flush, delete, then line-by-line re-add sequence; steady-state deny effective). Fixed in patch 227 (single atomic nft -f - transaction), live re-quantification pending. New F83: AF-XDP inbound ACL withdrawal answered 502 acl_del retval -142 ACL_IN_USE_INBOUND on every withdrawal (plan-order retraction deleted each ACL while still applied; the object stayed behind unapplied); fixed in patch 228 (detach before delete), live re-verification pending. VM cleanup done, configVersion 1613, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay). Guard lifting and the edgeAccess other-WAN semantics are the next decisions, after the tranche 39 re-verification.
Tranche 39 (2026-12-28, leak-window re-quantification, AF-XDP ACL withdrawal, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); leg 1 leak-window re-quantification PASS (deny-target UDP 500 pps plus masquerade 500 pps across 12 rebuild applies: 0 untranslated leak packets, 39,924 masquerade captures all translated, no LAN source, nft sampler 4,512 samples with the table never absent -- patch 227 closed the window live); leg 2 AF-XDP ACL withdrawal: withdrawal PASS (port-forward / nat1to1 / edgeAccess withdrawal applies all 200, no ACL residue, traffic refused after withdrawal -- F83 resolved live; edgeAccess other-WAN reachability 607 Mbit/s recorded as the same semantics observation, not mixed into the judgement), outbound policy withdrawal 200 with no residue but deny enforcement itself failed, so the leg is PARTIAL (new F85); leg 3 regression PARTIAL (cradle verification-build deny / LAN-NAT / port-forward / nat1to1 and kernel port-forward / nat1to1 PASS with no untranslated egress; bridge member L2 v4 and transit v4 blackholed on the unassigned-to-bridge transition, new F84; multilink steering with wanNatEnabled egressed untranslated with the LAN source and replies undelivered, new F86, while wanNat off passed); leg 4 multilink rules-to-empty probe clean (apply 200, no ml ACL residue, ping recovered). F84: entering a cradle bridge from the WAN-B unassigned (link DOWN) state left cradle_tc/cradle_egress/XDP attached to the bridge member and blackholed member L2 v4 and transit v4 (ARP resolved, v6/SVI fine, apply 200); entering from an assigned state worked, and a zebra-rs restart plus apply recovered -- convergence depended on transition history; fixed in patch 231 (bridge members render ebpf disabled), live re-verification pending. F85: the VPP outbound deny ACL was created but not applied to the LAN (deny-target iperf passed at 489 Mbit/s): applying fw-default-allow after the rule ACL replaced the interface input ACL list; fixed in patch 230 (one chain ACL per interface, inbound likewise), live re-verification pending. F86: AF-XDP multilink steering combined with wanNatEnabled egressed steered packets untranslated (LAN source on the wire, replies undelivered, apply 200, no disclosure note) because the steered packet leaves the feature arc by DPO imposition ahead of NAT44 in2out; fixed in patch 232 (NAT44 output-feature translation plus fwabf arc-order pin), live re-verification pending. Guard-lifting material is in place (leak window zero, F83 resolved, cradle steady-state deny/LAN-NAT/port-forward/nat1to1 enforced and withdrawn cleanly in the verification build), but the guard is not lifted: guard lifting and the edgeAccess other-WAN semantics remain maintainer decisions, undecided here, and whether F84 joins that bundle is part of the same decision; the tunnel/IKEv2 guards stay. VM cleanup done, configVersion 1775, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.
Tranche 40 (2026-12-28, F84 transition, F85 deny enforcement, F86 multilink + wanNat, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA v4/v6 kept; refusal re-confirmed after the product build was restored); leg 1 F84 transition PASS (unassigned-to-bridge and assigned-to-bridge both apply 200, bpftool shows bridge members carrying reflexion_punt only with no cradle_tc/cradle_egress/XDP, member L2 and SVI and transit v4/v6 all 5/5 both directions, withdrawal clean -- with the reservation that the unassigned WAN-B was link UP, so tranche 39's link DOWN condition itself was not reproduced; attach state and traffic are directly proven both ways); leg 2 F85 deny enforcement PARTIAL (outbound PASS: one chain ACL with deny 5201 refused by timeout, permit 5202 at 348 Mbit/s, default 5203 at 344 Mbit/s, withdrawal clean and 5201 recovered at 520 Mbit/s; inbound single-chain PASS: edgeAccess allow 5201 at 633 Mbit/s, 5202 refused by the deny-all tail; inbound multiple -- edgeAccess allow plus portForward -- unproven, its apply failed with F87; no upgrade of the partial result); leg 3 F86 multilink + wanNat FAIL, unproven (apply 502 with F87 under both priority and swap, ping 0/5; steering itself and carrier failover established in the wanNat-off shape, and the fwabf arc order directly proven behind the ACL, QoS, LAN-NAT, local-control and nat-pre-out2in features; egress source translation and reply delivery unproven, F86 not closed); leg 4 regression PARTIAL (AF-XDP port-forward/nat1to1 apply 502 with F87, traffic unproven, withdrawal 200; kernel port-forward/nat1to1 traffic unproven through lab plane-switch residue, not counted as a pass here; DIA alone 5/5, QoS DSCP EF on the wire, LAN-NAT alone inbound 578 Mbit/s, LAN-NAT with steering 0/5 mechanism undetermined, tunnel VXLAN traffic unproven with no plaintext egress observed, multilink rules-to-empty unproven, cradle verification-build deny/port-forward/nat1to1/LAN-NAT established with no untranslated egress, plane switching partial through F87). F87 (product defect, mechanism proven, caused by patch 232): on VPP planes every WAN NAT shape (wanNatEnabled DIA, multilink + wanNat, portForward/nat1to1) failed apply with 502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`, leaving the feature-out registration behind as partial-apply residue. The pinned-VPP probe (27.02-rc0~975-g84d995637) established: feature-out alone does not enable postrouting (in2out untranslated, port-forward out2in works); the output registration alone enables both arcs (in2out translated, session replies, port-forward out2in and unsolicited-drop all established, including under ABF-steering simulation; fwabf itself unprobed); the two registrations are mutually exclusive, whichever is added second answers -81, so -81 must never be blindly classified as idempotent success -- it means either the safe output registration or the dangerous feature-only state; recovery from the feature-only state is feature delete then output add, in that order only; cross deletes do not clear the other registration. Fixed in code in patch 234 (output registration only rendered; -81 decided by the `nat44_ed_output_interface_get` readback, feature-only residue recovered once with a named error on failure; the port-forward path still renders the output registration on a wanNatEnabled=false WAN, which needs the out2in arc regardless of the general WAN NAT toggle -- a recorded reservation -- while kernel-owned WANs render no VPP NAT line, aligning with the general-NAT rendering), live re-verification pending in tranche 41, no pass claimed. F88 candidate (mechanism probe-proven, separate from F87, no speculative fix): with two WAN pools the translated source is not bound to the egress interface -- the first registered pool is chosen -- refuting patch 232's egress-pool-selection claim; tranche 41 checks the source per egress, failover included, and F86 stays open until then. The guard is not lifted and the edgeAccess other-WAN semantics remain a maintainer decision, undecided here. VM cleanup done, configVersion 1905, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.
Tranche 41 (2026-12-29, F87 re-verification, F88 observation, regression) ran all legs, with a VM outage and restart mid-tranche and the remaining legs completed after recovery: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged; cradle DIA v4/v6 recovered 5/5 after a manual XDP detach, recorded as a lab plane-transition artifact with the apply-200 observation kept unnumbered); leg 1 F87 re-verification FAIL through new F89 (wanNat DIA first apply 200 with translation, reply delivery, iperf 392 Mbit/s and unsolicited inbound dropped, but the identical second apply 502; multilink + wanNat priority egress wan-a with translated source 10.10.2.1, the wan-b pool, iperf 482 Mbit/s, swap apply 502 and steering unmoved; port-forward traffic established under the 502 partial apply while withdrawal did not take, nat1to1 inbound unproven in the wanNat shape; partial-apply recovery and plane-switch return PARTIAL; port-forward/nat1to1 with wanNatEnabled=false PASS, inbound multiple edgeAccess allow 5201 not established with port-forward 15201 established and 5202 refused, the edgeAccess allow failure kept unnumbered as an F85 inbound remainder, mechanism undetermined); leg 2 F88 observation complete (priority egress wan-a source 10.10.2.1, swap egress wan-b source 10.10.2.1, carrier failover egress wan-b source 10.10.2.1, LAN source never on the wire, ping 5/5, iperf 412-473 Mbit/s; observation only, fix direction undecided); leg 3 regression: DIA PASS, outbound deny PARTIAL (enforcement established, apply 502 partial), QoS FAIL (F89 partial apply, no DSCP marking, policing distinction unstable, and new F90 below), LAN-NAT alone and with steering FAIL and multilink rules-to-empty FAIL (F89 partial apply), tunnel VXLAN PARTIAL (encapsulation egress proven, no plaintext LAN source, end-to-end unproven with no peer termination in the lab), kernel port-forward/nat1to1 PARTIAL (XDP dispatcher residue after plane switch, lab artifact or product residue undetermined, unnumbered); leg 4 cleanup PASS (configVersion 2092, all interfaces unassigned, AF-XDP, management path intact, no residue; evidence secret scan clean). F89 (product defect, mechanism proven, caused by patch 234): the nat44_ed_output_interface_get readback sent an empty body missing the defined u32 cursor, the pinned VPP logged a truncated message and answered nothing, so a registered output interface was never proven and every convergent re-apply of a WAN NAT shape wedged at 502 with partial apply; fixed in code in patch 236 (cursor sent and followed, same-shape dump/get audit clean elsewhere), live re-verification pending tranche 42, no pass claimed. F90 (product defect, reproduced twice): QoS withdrawal followed by ping crashed VPP with SIGSEGV in policer_plugin.so, and watchdog recovery dropped the name-book pci: records against the restarted VPP's empty dump (F29 residue drop misfiring), wedging every recovery apply; the crash mechanism is unproven (qos-on was an F89 502 partial apply, half-programmed policer state suspected), the code-provable record/order/name-book parts are fixed in patch 237, live re-verification pending tranche 42, no pass claimed. F87/F86 are not closed; F88 stays an observation with its fix direction undecided; guard lifting, the edgeAccess other-WAN semantics and the edgeAccess allow / XDP-residue remainders stay maintainer decisions, undecided here. No closure is claimed; 21 parents unchanged.
Tranche 42 (2026-12-29, F89 convergent re-apply, F90 QoS withdrawal and plane switch, F87/F86 re-verification, regression) ran all legs: leg 0 product guard PASS (seven cradle shapes refused by name with 502, configVersion unchanged) but cradle DIA FAIL (VPP XDP driver program residual after AF-XDP -> cradle switch blackholed traffic; manual detach plus zebra-rs restart recovered, recovery factor not separated); leg 1 core PASS with F89 resolution confirmed (after lab name-book surgery, wanNat DIA first plus identical second/third applies all 200, translated source, iperf, unsolicited inbound dropped; multilink + wanNat priority/swap established with F88 observation continuing, priority egress wan-a with translated source 10.10.2.1; port-forward with wanNat PASS; nat1to1 with wanNat FAIL, inbound connection refused while outbound established and wanNat=false inbound established; inbound multiple port-forward 15201 established and 5202 refused but edgeAccess allow 5201 timed out; plane-switch return FAIL, AF-XDP -> kernel applies 200 with ping 0/5 from XDP residue and kernel -> AF-XDP every apply 502 from name-book drop, reproduced three times without manual recovery); leg 2 FAIL, F90 reproduced three times (QoS apply/re-apply 200 and DSCP EF marking captured, withdrawal crashed VPP with SIGSEGV in policer_plugin.so with and without wanNat; VPP-restart name-book records retained and watchdog/agent-restart applies 200, but traffic recovery PARTIAL through stale ARP after the VPP MAC change); leg 3 F87/F86 re-verification PASS with no closure claimed (multilink + wanNat priority/swap/carrier, port-forward/nat1to1 with wanNat=false); leg 4 regression PASS/PARTIAL (DIA, outbound deny single chain, LAN-NAT alone/combined, multilink rules-to-empty PASS; tunnel VXLAN PARTIAL with encapsulation egress and no plaintext, end-to-end unproven; kernel port-forward/nat1to1 affected by XDP residue); leg 5 cleanup PASS (configVersion 2299, all interfaces unassigned, AF-XDP, management enp0s17 + tailscale0 intact, no residue, secret scan clean). Patches 239-241 fix the probe-proven parts (duplicate policer-input attach crashing on withdrawal after re-apply, name-book plane-switch conversion, residual XDP detach with readback, nat1to1 identity suppression, edgeAccess identity rendering as original parity); live re-verification pending tranche 43, no pass claimed. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.
Tranche 43 (2026-12-29/30, F90 re-verification at patch 244, product guard, QoS withdrawal, plane switches, nat1to1/edgeAccess inbound, regression) ran all legs: leg 0 PARTIAL (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with 502, configVersion unchanged, guard PASS; withdrawal and DIA re-applies that had wedged ten times in the first attempt now all 200, assigned-interface residual XDP detached by the agent through its bpf_link, DIA ping v4/v6 5/5 and iperf established; but the unassigned interface's residual XDP was not detached and stayed through every plane switch until lab teardown, so the leg is PARTIAL and that scope remains unresolved); leg 1 FAIL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 502 with `policer_input` retval -2, configVersion unchanged, no crash and VPP pid unchanged, ping/iperf established, policer left behind unattached, DSCP tos 0 with no EF marking -- the F90 QoS face unresolved, mechanism since probe-proven as detach answering -2 on an interface with no policer-input feature config at all, which patch 239's detach-before-attach meets on every first apply); leg 2 PARTIAL (AF-XDP -> kernel: assigned XDP detached and name-book converted without manual surgery, applies 200, but DIA ping v4/v6 0/5 and iperf unreachable, mechanism undetermined in this tranche's evidence and unresolved; kernel -> AF-XDP and AF-XDP -> cradle -> AF-XDP both converged without manual surgery with ping 5/5 and iperf, management path intact throughout); leg 3 PARTIAL (nat1to1 with wanNat resolved: apply/re-apply/withdrawal/re-apply 200, inbound and outbound established, identity mapping beside the static mapping suppressed; inbound multiple: port-forward established and the deny side unreachable as expected, but edgeAccess allow unreachable and outbound ping 0/5 while combined, recovering after withdrawal, identity mapping and ACL permit rendered -- edgeAccess allow unresolved, other-WAN semantics not mixed into the judgement; wanNat=false port-forward/nat1to1 no regression); leg 4 PASS (DIA alone, multilink rules-to-empty, outbound deny single chain, LAN-NAT alone and with multilink steering all apply/re-apply 200 with traffic established and no LAN-source leak; multilink + wanNat priority egress wan-a carried translated source 10.10.2.1, the F88 pool-not-bound-to-egress observation continuing, not mixed into the judgement); leg 5 PASS (cleanup: all interfaces unassigned, lab removed, no NAT44/ACL/policer/classify/BPF/VRF residue, plane.conf removed, management path intact, AF-XDP, final configVersion 2404; evidence secret scan clean, no rotation needed). Patch 245 fixes the probe-proven QoS mechanism (delete-intent `policer_input` -2 and same-shape `qos_mark` disable -54 classified success); live re-verification pending tranche 44, no pass claimed. Kernel DIA unreachability, edgeAccess allow and the unassigned-interface residual XDP scope stay unresolved; guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.
Tranche 44 (2026-12-30, F90 QoS policer_input re-verification at patch 246, product guard, regression) ran legs 0-3: leg 0 PASS (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK all refused by name with 502, configVersion unchanged per refusal, withdrawal and DIA re-applies all 200, DIA ping v4/v6 5/5 each and iperf 489 Mbit/s; the unassigned p6-wan-b residual XDP remains a continuing observation outside the pass bar, unresolved); leg 1 PARTIAL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 200 with configVersion advancing, 23 applies 200 and no 502 in the leg -- the tranche 43 policer_input -2 is resolved live; policer present while enabled, DSCP EF marking reached the wire at tos 0xb8 (323 packets with wanNat, 274 without), no LAN-source leak with wanNat, ping/iperf established, policer conform counter increasing; after withdrawal no policer/classify residue, marking gone (tos 0x0 only, 400 packets) and traffic restored; withdrawal from a partial state after manual policer deletion also 200 without wedging, VPP active with no restart, MainPID unchanged; PARTIAL because policing rate distinction stayed unproven in this shape -- ports 5201/5202 both about 500 Mbit/s with exceed 0, the egress side being a transmit-all marking policer, not a shape that produces rate distinction); leg 2 PARTIAL (DIA alone PASS, outbound deny single chain PASS with 5201 unreachable, 5202 and ping established and recovery after withdrawal, nat1to1 with wanNat PASS with inbound established, unreachable after withdrawal and outbound established, no regression; LAN-NAT alone and with multilink both applied 200 but traffic unreachable, ping 0/5 and inbound iperf unreachable, reproduced on re-check, yet translated egress was proven -- echo requests with source 10.10.1.10 captured at peer wan-a, reflexion-lannat translated counter increasing, identity mapping 10.10.1.10 present -- and no reply packet left the peer, which had no route to 10.10.1.10/32 (connected 10.10.1.0/30 only), so a missing peer return route is the likely cause; LAN-NAT had established in tranche 43 leg 4 and this driver derives from a tranche 41 copy, so this is not determined to be a product defect and no new defect number is assigned -- re-verification with the peer return route in place is required next tranche; multilink + wanNat F88 observation continuing, priority egress wan-a carried translated source 10.10.2.1 from the wan-b pool and swap egress wan-b carried 10.10.2.1, no LAN-source leak, traffic established, fix direction undecided; plane-switch round trip AF-XDP -> cradle -> AF-XDP established traffic, but the first DIA apply right after switching to cradle answered 502 on the residual XDP (p6-wan-b, xdpgeneric) and converged at 200 on the next apply, the F90 residual-XDP observation continuing, with no manual detach or surgery; one driver HTTP timeout during leg 2d withdrawal while SSH was also unreachable under high VM load, converging on the next apply in 8.2 s with state recovered, mechanism undetermined and not material for a speculative fix; kernel DIA and edgeAccess allow were not legs in this tranche and stay unresolved remainders); leg 3 PASS (cleanup and secret scan: all interfaces unassigned, lab removed with no namespaces, no policer/classify/NAT44/ACL/VRF/BPF residue, plane.conf removed, AF-XDP restored, management path enp0s17 + tailscale0 intact, final configVersion 2492; secret scan found no private keys, Authorization, Bearer or api key material, password/secret strings only in bindgen-generated code in build.log and PSK only in guard-refusal message text, no secret values, no redaction or rotation needed). No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
Tranche 45 equivalent on the new KVM lab (2027-01-01, patch 247 arrival and blob match confirmed, Ansible build complete; a new lab, not a resume of tranche 45 on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM, and this result does not substitute for it) ran legs 0-4: leg 0 LAN-NAT alone with the peer return route asserted (10.10.1.10/32 via 10.10.1.1, route table and route get checked) FAIL -- applies all 200, identity mapping present, translated egress and the reply both captured at the peer, no LAN-source leak, ping 0/5 and iperf unreachable both ways; wanNat=false passed both ways, wanNat=true made the identity mapping install a FIB `10.10.1.10/32 local receive on p6-wan-a/1` (nat-low) ahead of the LAN-NAT loopback receive route, so the reply never returned to the LAN, and a non-overlapping mapped prefix reproduced it -- tranche 44's missing-return-route explanation is refuted for this shape; leg 1 LAN-NAT with multilink FAIL by the same identity local FIB mechanism (priority/swap applies 200, no LAN-source leak, ping 0/5; multilink + wanNat alone also ping 0/5 with the F88 observation continuing, not mixed into the judgement, and driver-reconstruction shape differences reserved); leg 2 QoS policing rate distinction PASS (inbound policer shape: reverse iperf 9.85 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward 1.85 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer/classify residue, VPP MainPID unchanged, no policer_input -2 recurrence; EF marking unobserved in this shape, tos 0x0 only, which does not refute tranche 44's EF wire arrival); leg 3 regression and guard PASS with part not run (DIA ping v4/v6 5/5 and iperf 1.90 Gbit/s, outbound deny single chain, nat1to1 with wanNat inbound/outbound; cradle guard five shapes -- port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT -- refused by name with 502 and configVersion unchanged, tunnel VXLAN/IKEv2 guard shapes not run for want of a driver, cradle DIA established, unassigned p6-wan-b residual XDP observed outside the pass bar, first cleanup apply after AF-XDP return answered the F23 named 502 and cleared on VPP restart); leg 4 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL residue, AF-XDP restored, management enp1s0 + tailscale0 intact, final configVersion 36; no secret material, no redaction or rotation needed). The leg 0/1 mechanism is numbered F91 (product defect, mechanism proven live and re-probed on the extracted pinned VPP with pg injection: identity only local-delivers, a per-address /32 rx-ip4 route only drops `no translation` in out2in, both together translate back and egress the LAN); patch 248 pairs every LAN-NAT identity mapping with that /32 rx-ip4 route, live re-verification on the KVM lab pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
Tranche 46 on the KVM lab (2027-01-01, patches 248-249 arrival and touched-file blob match confirmed at origin/main afa84f4; a KVM lab, not a substitute for tranche 45 proper on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM) ran legs 0-5 exactly as judged, no upgrades: leg 0 LAN-NAT alone with the peer return route asserted PASS, F91 resolved live (apply/re-apply/withdrawal/re-apply all 200, identity mapping with the loopback-rx FIB forwarding, ping 5/5 both ways including inbound to the mapped address, iperf about 1.67 Gbit/s outbound and 2.22 Gbit/s inbound, translated egress captured, no LAN-source leak; wanNat=false and a non-overlapping mapped prefix also passed, no residue after withdrawal); leg 1 LAN-NAT with multilink FAIL (priority and swap applies 200, translated egress and the reply captured at the peer, but ping 0/5 and iperf unreachable both ways, the reply re-egressing the WAN with the LAN destination unchanged; the isolation probe reproduced it with the multilink policy alone, wanNat=false and no LAN-NAT, so it is neither F91 nor F88, the latter remaining a separate observation in the multilink + wanNat shape); leg 2 nat1to1 regression and overlap shape PARTIAL (nat1to1 with wanNat inbound/outbound ping 5/5 and iperf established, withdrawal behaviour correct, so the F90 identity suppression is unbroken; the overlapping LAN-NAT + nat1to1 shape keeps nat1 inbound working but the nat1 inbound ACL deny-all tail drops the LAN-NAT reply, a combined-semantics remainder for the maintainer, not numbered); leg 3 QoS policing distinction and EF PASS (EF marking tos 0xb8 observed on the wire, reverse iperf 9.78 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward about 1.60 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer_input -2 recurrence, no residue after withdrawal); leg 4 cradle guard PASS (tunnel VXLAN and IKEv2 shapes refused by name with the F77/F78 fail-closed messages, configVersion unchanged, no plaintext or LAN-source egress; the other five guard shapes likewise named 502; separately observed, not numbered: cradle DIA apply answers 502 on the IPv6 static route whose destination renders empty, and unassigned-interface residual XDP continues outside the pass bar); leg 5 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL or mapped-FIB residue, AF-XDP restored, management intact, final configVersion 72, no secret material). The leg 1 mechanism is numbered F92 (product defect, proven from the code and a failing probe: nothing recorded the WAN category in the multilink interface inventory -- classify_interface had no caller and lcp-create/link-line defaults classified every WAN as LAN -- so a lan-rx policy attached on WAN ingress and re-steered replies matching the classification prefix back out the WAN; the kernel form's unrestricted to-prefix ip rule shared the mechanism, the cradle static-route form does not); patch 250 classifies physical interfaces from the plan's typed records and restricts kernel steering rules per ingress interface, live re-verification pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
  Backend metric validation lives in `syncgen.rs`
  (save-time and apply-time, `0 <= metric <
  2,000,000,000`).

### fwagent CLI parity

The original Python `fwagent` command set (from
`fwagent.py`, `fwagent_cli.py`, the `cli/` modules and
`tools/`) is the agent's operator surface, and the Rust CLI
mirrors it. The mapping below is normative: where the
reflexion equivalent differs from the original's semantics,
the deviation is conscious and stated.

Cross-cutting differences:

- **Daemon control.** The original drives a resident daemon
  over a Pyro4 RPC channel (`FWAGENT_DAEMON_URI`); `start`,
  `stop`, parts of `reset`/`show` and the whole `cli` /
  `configure` surface are RPC calls. This agent has no RPC:
  CLI commands act on the state directory directly, the
  running daemon observes the connection-stopped flag
  (polled every second) and re-reads the applied state from
  disk on every sync, and systemd owns the process
  lifecycle (`reflexion-agent.service` ↔ the original's
  `flexiwan-router`).
- **Local configuration (the `configure` tree).** The
  original's `configure router …` commands are imperative
  RPC writes to the running router. Here they are a
  second *producer* of desired state, never a second
  writer: the commands edit a local request store
  (`local-requests.json` in the state directory) and
  converge the union of the applied set and the store
  through the sync engine — the one applier — using new
  local-only verbs (`add-local-*` / `remove-local-*`)
  that render through the normal translation layer.
  Precedence mirrors the original's actual relationship
  to flexiManage, whose stored configuration knows
  nothing of these commands (a configuration rebuild
  drops them): the backend's configuration is
  authoritative, its next `sync-device` push supersedes
  and retracts the local slice and clears the store,
  while incremental jobs leave it in place.
- **Applications (AG-06).** The original's add-on
  subsystem is a job-driven lifecycle beside its router
  configuration (a separate API in the Python agent),
  and it is one here too: the five verbs
  (`add-app-install` / `remove-app-install` /
  `add-app-config` / `remove-app-config` /
  `exec-app-action`, plus the backend's `aggregated`
  wrapper and the application requests a sync set can
  carry) run against a registry persisted in the state
  directory (`applications.json`); nothing enters the
  applied configuration set or an EdgePlan. Two kinds,
  decided 2026-12-09 after an obtainability survey
  found no living application store (the catalog is a
  backend database behind flexiWAN's defunct cloud
  service; only the two bundled applications exist,
  and both are Python plug-ins whose installers use
  apt-key and a dead package repository, so neither
  runs as-is on Ubuntu 26.04). *Host-resident* —
  monitorntop only: the ntop package set and the
  PF_RING kernel module are host provisioning (the
  opt-in Edge Ansible role, keyring + deb822 sources);
  the agent manages the ntopng service, its
  configuration file and the tap/SPAN mirroring
  through the local request store, and install fails
  with an explicit error when the packages are absent
  — the agent never installs packages at runtime.
  PF_RING is used when the module is loaded and noted
  as a plain-capture fallback when it is not.
  *Container* — remotevpn and general add-ons: Docker
  (provisioned by the same playbook), driven through
  the `docker` CLI; the agent generates the
  application's configuration directory — for
  remotevpn, the OpenVPN server configuration and
  certificate files from the job parameters, the hook
  scripts and a client-routes snapshot — and manages
  the container lifecycle. The OpenVPN user
  authentication hook is a shell port of the
  original's `auth.py`: it posts the login to the
  flexiWAN account service named by the token's
  `server` claim, with the device info merged in,
  exactly as the original does. Conscious deviations,
  recorded so they are not rediscovered as bugs: an
  aggregated job stops at the first failing
  sub-request without the original's cross-API
  rollback; a sync set's application requests run
  after the configuration converged (no revert of
  either side); client routes are a
  configure/start-time snapshot of the applied set's
  LAN networks and redistributed statics, where the
  original queries the live routing protocols per
  connection (OSPF/BGP-learned routes are not
  pushed); monitorntop's uninstall leaves the host
  packages in place — they are the playbook's shared
  provisioning — where the original removed them;
  and the remotevpn container image defaults to
  `kylemanna/openvpn` (the install job's `image`
  parameter and `REFLEXION_REMOTEVPN_IMAGE` override
  it), unverified because no Docker daemon exists in
  the development environment. Application statistics
  ride the `get-device-stats` entry as
  `application_stats`, as the original's do.
- **Root.** The original refuses to run most commands
  without root. There is no explicit gate here; the state
  directory's permissions govern, which in the playbook
  install amounts to the same thing.
- **Missing subsystems.** None remain in this
  section: the connection-recovery watchdog exists
  (AG-10, see "Connection recovery" below). LTE/WiFi
  *ownership* is absent by a different mechanism — by
  design (AG-08,
  decided 2026-12-09): modem and WiFi control is
  delegated to the kernel, the agent has no modem
  tooling (no ModemManager/QMI/AT, no SIM/APN/band
  control, no WiFi mode/SSID management), and a
  modem or WiFi device the kernel presents as a
  network interface is configured as a plain
  kernel-owned interface through `add-interface`
  (host `ip` addressing and link state on every data
  plane); `add-lte` is answered with the policy, and
  the LTE/WiFi read verbs keep the backend's
  no-modem shapes by design. Using NetworkManager
  as the channel for instructing the kernel is
  permitted by the same decision; it is registered
  as AG-11 for when a concrete bring-up need
  appears, since the emitted range is covered by
  the existing host path today.

| Original | reflexion |
| --- | --- |
| `version` — component table from a packaged versions file | `version` — same table shape; components are probed from the host (`vppctl version`, `vtysh show version`, os-release), so the table cannot go stale |
| `daemon [-c fwagent_conf.yaml] [-d debug_conf.yaml]` — daemon + Pyro RPC service + connection watchdog | `daemon` (alias of `run`); `-c`/`-d` are read (AG-07, see "Daemon configuration files" below): the settings with an equivalent here are applied (`agent.server`, `agent.uuid`, the chunk delay, `daemon.standalone`, `agent.requests.ignored`, the connection watchdog's two settings), settings that merely restate this agent's fixed behaviour are noted, and every other setting fails the start by name and reason — nothing is silently dropped. The Pyro RPC service itself is not reproduced (the state-dir + stop-flag + systemd architecture stands) |
| `start [-r] [-a]` — RPC: (re)connect, optionally start router / applications | `start` — clears the stop flag; `-r` also `systemctl start vpp frr`; `-a` also starts the installed applications. If the daemon process is down, the flag is still cleared and the operator is told how to launch it (the original's RPC failed silently) |
| `stop [-r/--dont_stop_vpp] [-a] [-q]` — RPC: disconnect; by default also stop router and applications; shell-kills VPP if the RPC fails | `stop` — sets the stop flag (a connected daemon drops its channel within ~1 s and idles); by default also `systemctl stop vpp frr` and stops the installed applications; `-r` keeps the services; `-a` is accepted (applications stop by default) |
| `reset` — prompt, stop daemon, clear config DBs + PPPoE (daemon side), reset applications, delete the device token, netplan apply, restart daemon | `reset` — same prompt (waived by `-q`); uninstalls the installed applications (best-effort), sets the stop flag, removes identity + applied state (the UI Advanced page's code path). A running daemon exits once the identity is gone; the operator restarts the service after re-registering |
| `reset -s` — clear router configuration only; refused while VPP runs | `reset -s` — clears the applied state, registration kept. The VPP refusal is unnecessary: the sync engine re-reads the state files on every sync, so clearing them under a running daemon is consistent |
| `reset -p` — also clear the PPPoE subsystem's interfaces | also clears PPPoE entries from the UI's netplan edit store (`ppp*` interfaces, a `pppoe` section) and re-applies the UI netplan file. There is no PPPoE subsystem; that store is the only place PPPoE-shaped state can live |
| `show --agent version` | the agent + protocol version line |
| `show --agent cache` — dump of the daemon's in-memory cache DB | a summary of the persisted state (registration, broker, applied version/request count, router and stop flags). No in-memory cache exists; the device token is never shown |
| `show --agent threads` — Python threads with stack traces | the systemd MainPID's real `/proc/<pid>/task` list (names + TIDs). No fabricated stacks |
| `show --configuration all/router/system` | the applied request set / the last backend apply record (`current.json`) |
| `show --configuration multilink-policy` | the multilink requests in the applied set plus the target's persisted registry state |
| `show --configuration signature` | SHA-256 of the canonical applied request set (implemented in `cli.rs`; the original's signature serves the same compare-with-backend purpose) |
| `show --configuration router-pending` | the applier's staging file, when a sync is mid-flight; normally "no pending configuration" |
| `show --networks all/lan/wan` — configured interfaces with roles | the host interface inventory, plus the configured interfaces by dev_id with the roles the applied configuration declares (`type` in add-interface params); roles are unknown when the configuration carries none |
| `show --database router/system/general/frr/multilink/firewall/qos` — sqlite DB dumps | the file-based equivalents: applied request set / backend record / identity summary (no token) / generated FRR text in the applied plan / multilink registry / the firewall and qos slices of the applied set |
| `show --database jobs` | reported as nonexistent: jobs live in the backend |
| `show --database applications` | the installed-application registry with live run-state probes (service / container state) |
| `show --status daemon` — Pyro ping | `systemctl is-active reflexion-agent`, plus the local stop flag |
| `show --status router` | the router-running flag (backend start/stop-router) plus the VPP service state |
| `show --watchdog connection` — recovery watchdog state | the persisted recovery record's state name (IDLE / IN_PROGRESS / FAILED / RECOVERED) with its counters and timestamps, plus the daemon's local state. The original answers over RPC from the live machine; here the daemon persists the record on every transition and `show` reads it back (AG-10, see "Connection recovery" below) |
| `cli [-f script] [-t template] [-I] [-c] [-i api] [-l] [-q]` — execute agent APIs against the running daemon over RPC; `inject_requests` applies a request file to the live router | live injection (AG-07, see "Live injection" below): the set is dropped into the state-dir inbox and the running daemon processes it through the same job path as backend jobs; the CLI waits up to 10 s for the result record, reports per-request results (`-I`) and prints the original's `return-value-start … return-value-end` line for `-i` (a single request returns its reply, as the original; a set returns `{"ok": 1}`). A set no daemon answers in time stays queued and is processed at the next daemon start — the documented difference from the original's synchronous RPC, which refuses when the daemon is down. `-t` templates accept the original's YAML (structural substitution, hardware-section selection from DMI) as well as JSON objects. `-c` cleans the local request store (the applied state) on exit, as the original cleans its request DB. `-l` accepted (the inbox needs no local instance). Offline validation remains `plan`'s job |
| `dump [-f] [-p] [-c] [--full]` — ~100 shell probes into `fwdump-<host>-<ts>.tar.gz`; normal = common subset, full = everything incl. coredumps; `-c` truncates the agent log; the caller keeps the last 3 dumps | `dump` — same naming and flags. Normal members: the agent units' journals, checker results, interface inventory, versions (the UI archive). `--full` widens the journals and adds the applied configuration documents (`current.json`, applied requests, rendered plan) — never identity/token/password material. `-c` rotates and vacuums the systemd journal (the journal has no per-unit clear). Since AG-07 the original's full probe set (111 probes) is reproduced through the command-runner seam: VPP probes are gated on VPP running exactly as the original, except the skip is recorded; probes whose subsystem does not exist here (autosense, PPPoE, hostapd, LTE, tap-inject, DPDK HQoS, the fwabf link/attach listings) are recorded in the archive as unavailable with the reason, and `probe-index.txt` lists every probe's disposition. Copies are capped at 16 MiB per file (recorded as skipped). Full dumps are named `fwdump-<host>-full-<ts>.tar.gz` and copy VPP core dumps as a listing only, never the binaries. The caller's keep-last-3 retention per dump type is implemented in `write_dump` (after the write, so the on-disk count never exceeds 3) |
| `simulate [-c N] [-r] [-d]` — register N fake devices, hold them connected; `-d` clears the local device list | `simulate` — same, with a persisted registry under `<state-dir>/simulate/`. `-d` clears the local registry only; the original likewise never deletes the devices server-side |
| `configure agent connection recovery stop` | implemented (AG-10): disarms the watchdog's persisted record and, when a rollback is in effect, re-applies the request set it displaced through the sync engine — the original's standalone "restore what recovery displaced" operation over this agent's stores |
| `configure jobs update …` | not supported: no local jobs database |
| `configure pppoe interfaces create/delete …` | not supported: no PPPoE subsystem (see `reset -p`) |
| `configure router interfaces create/delete …`, `configure router span create/delete …` | implemented (AG-05) via the local request store + sync engine (see "Local configuration" above) — never as direct writes. The interface renders as a tapv2 device with a store-allocated id (`create tap id <n>`, so its name `tap<n>` is deterministic) or a kernel `ip tuntap` device; OSPF/BGP announcements attach to the set's routing configuration. Deliberate differences, each noted in the affected plan: the fork's VPPSB tun flavour and `--no-vppsb` have no upstream equivalent (tapv2 is always a tap with a host side); the original's create-time feature attach is imperative — here features are declarative, so policies naming the dev_id attach through their own requests; delete is keyed by `--dev-id` (the original's `--vpp-if-name` spelling is accepted and resolved against the store); a BGP announcement with no BGP configuration in the set is noted, not announced |
| `--appl_id` (internal) | accepted, ignored |
| `fwkill` (`tools/common/fwkill.py`) — stop daemon + VPP, restore startup.conf, optional config reset | `ansible/edge/fwkill.sh`, installed to `/usr/local/sbin/fwkill`: `reflexion-agent stop -r -q`, stop the agent/UI/VPP/FRR services, restore `startup.conf.baseline`, `netplan apply`; `--clean_cfg` maps to `reflexion-agent reset -s -p -q` |

### Daemon configuration files and live injection (AG-07)

The daemon's two files are read by `edge/agent/src/daemonconf.rs`.
The agent conf (`-c`, the original's `fwagent_conf.yaml`, read by
its `FwConfiguration`) carries the management server, the device
identity and the subsystem knobs; the debug conf (`-d`,
`debug_conf.yaml`, deep-updated over defaults by
`load_debug_configuration_from_file`) carries the standalone
switch, feature switches, the ignored-requests list and the
profiler. Every setting found in either file is disposed of
explicitly:

- **Applied** (7): `agent.server` (the `--server` flag wins),
  `agent.uuid` (the machine-id override),
  `agent.message_transmission.delay_between_chunks` (clamped to
  the original's 10–5000 ms validation range; paces the channel's
  chunked replies), `daemon.standalone` (no management
  connection; injections are still processed, and no
  registration is required), `agent.requests.ignored` (verbs the
  channel and the injection inbox answer `ok: 1` without
  processing, checked at the receive point as in the original),
  and `agent.watchdog.connection.enabled` /
  `agent.watchdog.connection.router_cfg_window` (the
  connection-recovery watchdog, AG-10 — see "Connection
  recovery" below; the defaults are the original's: on,
  240 s).
- **Accepted as noted** when a setting requests the state this
  agent is already in: `agent.bypass_certificate: false` (TLS
  verification is always on), `agent.debug: false`,
  `edgeui.enabled: true` (the UI is a separate command/unit),
  the deadlock-watchdog and feature switches in their off position for
  subsystems that do not exist here, empty
  `network.debugger_interface.ethernets`, `profiling` off.
- **Rejected, failing the start**, each naming the setting and
  the reason: `agent.token` (no token file is read; registration
  is the `register` command), `agent.bypass_certificate: true`,
  `agent.debug: true` (no log-level mechanism),
  `agent.daemon_socket` (there is no RPC service),
  `agent.logical_interface_ip` (no advertisement slot in the
  translation layer), `agent.monitor_wan.*` (the quality monitor
  is fixed-scope: applied multilink links, 1 s interval),
  `agent.fqdn_resolver.*` (no FQDN resolver),
  `agent.watchdog.deadlock.*` (no deadlock watchdog),
  `agent.vrouter.api_read_timeout` (the VPP
  API I/O timeout is a fixed constant with no slot),
  `edgeui.enabled: false` (the UI is not the daemon's to
  disable), the feature switches for STUN / PPPoE / autosense in
  either position and `agent.features.wan_monitor` likewise (no
  such subsystems, and no flag slot), a non-empty
  debugger-interface list, and `profiling.enabled: true`. An
  unknown key at any depth likewise fails, naming the key.

Live injection (`edge/agent/src/inject.rs`) is the no-RPC
architecture's answer to the original's Pyro call: `cli` writes
the request set to `<state-dir>/inbox/<id>.json` (stage + rename,
so a partial drop is never picked up); the daemon's watcher
thread dispatches each request through `client::handle_request`
— the same entry as a backend job, so a set takes exactly the
effect a backend push would — and writes
`<id>.result.json` with the per-request replies and the return
value in the original's shapes. Three semantic differences from
the synchronous RPC remain, by construction: the inbox is a
*queue* (a set injected while no daemon runs is processed at the
next daemon start instead of refused with "Device management not
running"; the CLI's wait is a reporting timeout, not a
cancellation), delivery is at-least-once (a daemon dying between
processing and result-writing reprocesses the set — every verb
is idempotent through the sync engine), and the *daemon*
translates the set with its own plane settings (the CLI's
`--plane`/`--dataplane`/`--ifname` no longer tune an injection;
they are validated and noted, and offline validation is `plan`).

### Connection recovery (AG-10)

The connection-recovery watchdog lives in
`edge/agent/src/recovery.rs`. The original's shape
(`fwwatchdog.py` + `fwrecover_connection.py`): the
connection loop reports every connect attempt's outcome
to the watchdog; a persisted failure counter ignores the
first failure; from the second, a ladder of recoveries
starts — stop the router (only when the configuration
changed within `watchdog.connection.router_cfg_window`,
default 240 s, 0 disabling the whole recovery), apply a
known-good recovery netplan (regenerated on every
successful connection), reset autosense to factory
settings, reboot — each rung granted two further failed
attempts before the next runs, the machine's state
persisted throughout.

Here the ladder collapses to the one recovery this
architecture has. The sync engine snapshots the displaced
applied state on every successful configuration change
(`applied-previous.json` in the state directory) and
fires a hook the daemon uses to stamp the watchdog's
configuration-change time. The channel feeds each
connection attempt's outcome to the watchdog (the record
is re-read from `recovery.json` on every feed and
persisted on every transition, so an armed episode
survives an agent restart); from the second consecutive
failure, when the last configuration change is inside
the window and a snapshot exists, the watchdog fires its
single rung — re-converging to the snapshot through the
sync engine (`SyncEngine::rollback_to_previous`, which
neither rotates the snapshot nor fires the hook) — and
judges it by the reconnect outcomes that follow: two
more failures mark the episode FAILED, a success settles
it RECOVERED (the device runs on the rolled-back
configuration until a backend push supersedes it, which
clears the record). `show --watchdog connection` reports
the persisted state; `configure agent connection
recovery stop` disarms the record and, while a rollback
is in effect, re-applies the displaced request set
through the engine — the original's standalone
stop-recovery operation over this agent's stores.

Conscious deviations, recorded in the module as well:
the netplan / autosense / reboot rungs have no equivalent
(no agent-owned netplan files, no autosense, no
host-reboot authority) — when the rollback rung cannot
start or exhausts its trials the machine lands in FAILED,
the original's exhausted-ladder state; the original's
WAN-monitor veto (no recovery while the internet is
reachable) has no probe to consult here, so recovery
proceeds on reconnect failures alone; every failed
handshake counts as a failed attempt, where the original
counts only attempts that drew no response; and RECOVERED
arms like IDLE for a fresh failure sequence, where the
original's update path has no active rung left to feed
(its dispatcher swallows the resulting exception, so
nothing happens there either).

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
