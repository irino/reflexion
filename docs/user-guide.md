# reflexion user guide

This guide covers operating a reflexion system: deploying the
management side (backend + frontend), deploying an edge with the
Edge Ansible, running the edge agent, and the day-to-day
management workflow in the frontend. For the contracts behind
what is described here, see `architecture.md`; for component
internals, `internal-design.md`.

A reflexion system has two halves:

- **Management**: the `reflexion-backend` service (Northbound
  REST API + the device channel the edges connect to) and the
  Dioxus frontend, used through a browser or the desktop build.
- **Edges**: hosts running `reflexion-agent`, which registers
  with the management side, holds the device channel open, and
  converges the host's routing/forwarding configuration to what
  the management side sends.

## 1. Deploying the management side

### Downloading a release

Tagged releases publish two tarballs plus a `SHA256SUMS` file
on the project's GitHub Releases page, grouped the way the
deployment shape dictates:

- `reflexion-management-<version>-x86_64-unknown-linux-gnu.tar.gz`
  — `bin/reflexion-backend` and `frontend/` (the static web
  bundle: `index.html`, JS glue and the wasm module), with the
  licence files and a README. These are the two pieces the
  management host runs.
- `reflexion-edge-<version>-x86_64-unknown-linux-gnu.tar.gz`
  — `bin/reflexion-agent`, with its licence files and a README.
  The edge host runs only the agent from reflexion itself; the
  data/control planes come from the Edge Ansible (section 2).

Verify the download before unpacking, and identify the
binaries after:

```sh
sha256sum -c SHA256SUMS
tar xzf reflexion-management-<version>-x86_64-unknown-linux-gnu.tar.gz
reflexion-management-<version>/bin/reflexion-backend --version
```

The binaries target `x86_64-unknown-linux-gnu` and link glibc
dynamically; release builds run on Ubuntu 24.04, so they need
glibc 2.39 or newer (the edge host's Ubuntu 26.04 is well past
that). Each tarball's README states the floor its build
produced. Release artifacts also carry GitHub build-provenance
attestations (`gh attestation verify <tarball> --owner <owner>`
checks one against the workflow that built it).

The tarballs feed the same routes the rest of this guide
describes — they change where the binaries come from, not how
they are configured. Manually: run the backend binary as in
1.1 and host `frontend/` with your own static server as in
1.2. With Ansible: point `reflexion_backend_src` and
`reflexion_frontend_dist_src` (`ansible/management/`) at the
management tarball's contents, and `reflexion_agent_src`
(`ansible/edge/`) at the edge tarball's binary. Building from
source remains an equally supported route; the packaging
script itself is `scripts/package-release.sh` in the
repository. There is no ISO installer or virtual-appliance
image yet (open item OP-07).

### 1.1 Backend

Build and run the binary (or unpack the management tarball
above and run its `bin/reflexion-backend`):

```sh
cd backend
cargo build --release
./target/release/reflexion-backend
```

On startup the backend loads its configuration, connects to the
store, creates the schema if needed, and listens on
`httpPort` (default **3000**, plain HTTP) — plus, when a TLS
certificate is configured, on `httpsPort` (default **3443**)
serving the same API over HTTPS, with the device channel as
WSS. The backend terminates TLS itself (rustls), as the Node
backends do; there is no reverse proxy in this topology.
Configuration is
compatible with the Node backends' `configs.js` conventions:

- An optional JSON overlay file names the same keys
  (`httpPort`, `userTokenSecretKey`, `databaseUrl`, ...). The
  file is named by the `REFLEXION_CONFIG` environment variable
  (default `./configs.json`, silently skipped when absent) and
  may be flat or nested per profile; the active profile is
  chosen by `NODE_ENV` (default `development`).
- Environment variables override the file: dedicated names
  (`USER_SECRET_KEY`, `DEVICE_SECRET_KEY`, `HTTP_PORT`,
  `DATABASE_URL`, `MAILER_PROVIDER`, ...) plus the generic rule
  that any key can be overridden by its UPPER_SNAKE_CASE form.

The two settings every install must make:

- **Store** — `DATABASE_URL` (key `databaseUrl`): a
  `postgres://…` URL selects PostgreSQL + JSONB; a `sqlite:`
  URL (default `sqlite://reflexion.db`) selects the embedded
  SQLite form. The SQLite file is created on first boot when
  missing and runs in WAL mode, so a standalone install needs
  no pre-created database; use an absolute path under systemd
  (the default is relative to the working directory). Which
  form fits which fleet size is measured, with conditions, in
  [sqlite-standalone.md](sqlite-standalone.md); backup and
  restore for the SQLite form are section 5.5. Connected
  devices are polled for statistics every `statsPollPeriod`
  milliseconds (key `statsPollPeriod`, env
  `STATS_POLL_PERIOD`, default 30000, the original's value;
  values under one second are clamped to one second).
- **Secrets** — `USER_SECRET_KEY` and `DEVICE_SECRET_KEY` sign
  the user and device tokens. Either set real values, or leave
  them unset and the backend generates strong ones on first
  boot (see "Token secrets and rotation" below). The built-in
  defaults are public development placeholders, and the
  backend refuses to start if one is configured explicitly.
- **TLS (optional)** — `HTTPS_CERT` and `HTTPS_CERT_KEY`
  (keys `httpsCert` / `httpsCertKey`) name the PEM certificate
  (chain) and private-key files for the HTTPS listener, the
  same keys the Node backends use. Set both to enable HTTPS
  on `httpsPort`; a fullchain file (server certificate first,
  then intermediates) is the expected certificate shape, as
  with the fork's Let's Encrypt layout. If the pair is set
  but unreadable, unparsable or mismatched, startup **fails
  with an error naming the file** — a configured HTTPS
  endpoint never silently degrades to plain HTTP. If neither
  is set, the backend serves plain HTTP only and logs that
  HTTPS is disabled (the Node backends instead default these
  keys to their vendor's certificate paths and serve nothing
  when the files are absent).

Two behaviours to know before first run:

- **Captcha fails closed.** Captcha counts as enforced when the
  profile is `production` or `captchaEnforced` is set. If it is
  enforced while `captchaKey` (`CAPTCHA_KEY`) is empty, the
  backend warns at startup and login/registration reject every
  attempt — matching the aikonlee fork. For a private install,
  set `CAPTCHA_ENFORCED=false` (and do not use the `production`
  profile), or configure a Turnstile key pair.
- **Mail is needed for account verification.** Registration
  sends a verification e-mail through the configured mailer
  (`mailerProvider` defaults to `smtp`, `mailerHost` /
  `mailerPort` / `mailerUser` / `mailerPassword`, sender
  `noreply@example.com` by default). Point these at a reachable
  SMTP server (a local capture server such as mailpit is fine
  for evaluation).
- **HTTP redirects to HTTPS while TLS is enabled.**
  `shouldRedirectHttps` defaults to `true` (the fork's base
  default): the HTTP listener then answers every request with
  a `307` redirect to `https://<host>:<redirectHttpsPort>`
  (key `redirectHttpsPort`, default **3443** — the port
  clients use to reach HTTPS, which may differ from the
  listen port behind port forwarding), exempting only
  `/.well-known/acme-challenge` paths. Set
  `SHOULD_REDIRECT_HTTPS=false` to serve the API on both
  listeners instead — the fork's production-profile
  behaviour. The switch has no effect while TLS is not
  configured.

For a repeatable install, this repository does carry an
Ansible playbook for the Rust management side —
`ansible/management/` installs the binary as a systemd service
under a dedicated user, renders the configuration above into
a mode-0600 EnvironmentFile (the secrets never enter the
unit), refuses to run with placeholder secrets, and can place
the TLS pair and a frontend dist. The manual route above and
the playbook configure the same binary the same way. (The
Ansible trees under `reference/` install the *original Node*
backends; they are kept as the compatibility reference, not
as the deployment route for reflexion itself.)

#### Token secrets and rotation

The two token secrets resolve at startup, before anything
binds, in this precedence order: environment variable, JSON
overlay value, generated-secrets file, and — only under the
explicit development flag — the placeholder.

- **Provided.** Set `USER_SECRET_KEY` / `DEVICE_SECRET_KEY`
  (or the `userTokenSecretKey` / `deviceTokenSecretKey`
  overlay keys) to real random values. This is the
  management-Ansible route: the playbook asserts real values
  and renders them into its mode-0600 EnvironmentFile, and
  the backend then never touches a secrets file.
- **Generated.** Leave a secret unset (or empty) and the
  backend generates 32 random bytes from the OS RNG on first
  boot and persists it to the secrets file, mode **0600**;
  later boots load it back, so tokens survive restarts. The
  file is `reflexion-secrets.json` next to the SQLite
  database file, or in the working directory for the
  PostgreSQL form; `REFLEXION_SECRETS_FILE` (key
  `secretsFile`) overrides the path. Back the file up with
  the database: losing it means a fresh secret is generated
  and every token signed with the old one stops verifying.
  A secrets file readable by group/other (mode wider than
  0600) refuses startup rather than being silently tightened
  — the secret may already have been exposed, so the choice
  between `chmod 600` and rotation is the operator's.
- **Placeholder refusal.** Configuring either secret — or a
  rotation slot below — to the built-in placeholder
  `CHANGE_ME_IN_PRODUCTION` fails startup with the variable
  named. The only bypass is `ALLOW_DEVELOPMENT_SECRETS=true`
  (key `allowDevelopmentSecrets`), for local development
  only; the `NODE_ENV` profile deliberately cannot carry
  this meaning, because it defaults to `development`.

**Rotation.** Each secret has a previous-key slot,
`USER_SECRET_KEY_PREVIOUS` / `DEVICE_SECRET_KEY_PREVIOUS`.
While a slot is set, tokens signed with the previous secret
still verify and new tokens are signed with the current
secret:

1. Set the `*_PREVIOUS` variable to the outgoing value and
   the main variable to a fresh random value; restart.
2. Wait out the outstanding tokens. User refresh tokens live
   7 days by default (`userRefreshTokenExpiration`), so a
   week covers every session. Device registration tokens do
   not expire: wait until every outstanding one has been
   used, or reissue/delete them to shorten the window.
   Already-registered devices are unaffected either way —
   the device channel compares the stored device token, it
   does not re-verify its signature.
3. Unset the `*_PREVIOUS` variable and restart. From then on
   only the new secret verifies.

On the Ansible route the same procedure runs through the
`reflexion_user_secret_key_previous` /
`reflexion_device_secret_key_previous` variables (see
`ansible/management/README.md`). On the generated route,
copy the current value out of the secrets file into the
`*_PREVIOUS` environment variable (through a mode-0600
environment file, not a command line), delete that entry
from the secrets file, and restart — the backend generates
the new current secret while the old one verifies from the
slot; then wait and drop the slot as above. If a secret is
believed compromised, skip the waiting step: drop the slot
(or never set it) and accept that outstanding tokens of
that family stop verifying — users log in again, unused
registration tokens must be reissued.

### 1.2 Frontend

Prerequisites (from `frontend/README.md`): a stable Rust
toolchain, the `wasm32-unknown-unknown` target and the Dioxus
CLI 0.7:

```sh
rustup target add wasm32-unknown-unknown
cargo install dioxus-cli --version 0.7.11
cd frontend
dx serve --platform web        # web build
```

The desktop build is the same code with `--features desktop`;
it needs the usual WebKit/GTK system libraries of the Dioxus
desktop stack (see `frontend/README.md`).

The login screen takes a **backend base URL** (default
`https://localhost:3443`, the original backend's HTTPS
address). Against the Rust backend of section 1.1, enter its
address instead — `https://localhost:3443` when its TLS
certificate is configured (see 1.1), or, with default
settings, `http://localhost:3000`.
On the web build the session persists in browser local storage.

![Management frontend login screen](images/frontend-login.png)

*The login screen. The screenshots in this guide are captures
of a local demo stack with fictional data (an invented
organization, devices and addresses), taken at a 1440×900
viewport; they show the screens as built, not a production
deployment.*

The backend does not serve the frontend dist — there is no
static-file serving in it. Host the built dist with your own
static server, and add that server's origin to the backend's
CORS whitelist (`CORS_WHITELIST`), or the browser will reject
the frontend's API calls. The `ansible/management/` playbook
can place a built dist on the management host
(`reflexion_frontend_dist_src`); serving it stays the static
server's job.

### 1.3 First-run sequence

1. Start the backend (with mail reachable, see above).
2. Open the frontend, register an account, and complete the
   e-mail verification link.
3. Log in. Create an **organization** (the create form requires
   a `group`, a plain name string) and make it the default
   organization — several device/token views dereference the
   default organization server-side and fail until one exists.
4. Under the organization, create a **registration token**.
   Token values are shown masked in the list; a freshly created
   token is shown in full once — that value is what an edge
   registers with.

## 2. Deploying an edge

The Edge Ansible (`ansible/edge/`) targets **Ubuntu 26.04**,
by default in a VM; baremetal is an explicit opt-in
(section 2.3). It installs, in boot order: VPP (for the VPP
data planes), the routing control plane, and the
`reflexion-agent` systemd unit ordered after both.

> **Status:** the playbook had its first live run on the
> maintainer's VirtualBox VM (Ubuntu 26.04) on 2026-12-05:
> all tasks converged, with the pinned VPP 27.02 daily and
> FRR 10.5 installed and running, and the procedure below is
> the one that ran. Two playbook bugs found by that run were
> fixed as patches 15 and 16. Real-traffic verification on
> the VM is still outstanding (Phase 6).

### 2.1 Select the planes

Two variables in `ansible/edge/group_vars/all.yml` (or `-e`
overrides) choose the stack:

`edge_control_plane`:

| Value | Routing daemon | How the agent configures it |
|---|---|---|
| `frr` (default) | FRR 10.5.x from the Ubuntu 26.04 archive (zebra, bgpd, ospfd, staticd; one integrated `/etc/frr/frr.conf`) | vtysh text |
| `zebrars` | zebra-rs 26.12.4, pinned, from the project's own apt repository | YANG-shaped YAML (`vtyctl apply`) |

`edge_dataplane`:

| Value | Forwarding | Notes |
|---|---|---|
| `vpp-dpdk` (default) | VPP with DPDK poll-mode drivers | Fastest on physical NICs; the original-compatible base |
| `vpp-af-xdp` | VPP attached via AF_XDP | The kernel keeps owning the NICs; list them in `edge_af_xdp_interfaces` |
| `vpp-dpdk-afpacket-wan` | Hybrid (ED-18a): LAN on DPDK, WAN kernel-owned via af-packet | WAN egress crosses the kernel transmit path so tc HTB can schedule it; list the WAN netdevs in `edge_af_packet_wan_interfaces`. See section 2.1.1 |
| `kernel` | No VPP; the routing daemon's kernel FIB forwards | The agent renders `ip` addressing, VXLAN / GRE+xfrm tunnels, nftables NAT/firewall and tc QoS as host commands, and steers multilink policies at route level with its own `ip rule`s and tables (section 4.1) |
| `cradle` | cradle-rs 1.1.10, the eBPF (XDP + TC) engine zebra-rs spawns and supervises | Requires `edge_control_plane: zebrars` |

For the VPP planes, `dpdk_mode` selects how VPP treats PCI
devices: `no-pci` (default; tap / af_packet / virtio-user only —
the variant that also works in restricted VMs) or `vm-nic`
(bind the PCI addresses in `vpp_pci_devices` through vfio-pci;
`vpp_vfio_noiommu` defaults to true for VMs without a vIOMMU).
Hugepages default to the original flexiEdge's 1024 × 2 MB
(`vpp_nr_hugepages`). The hybrid plane is the exception to the
default: it requires `dpdk_mode: vm-nic`, with `vpp_pci_devices`
listing the LAN devices only (section 2.1.1).

**Pinned versions** (apt will not drift them): VPP
`27.02-rc0~975-g84d995637` from the FD.io `master` packagecloud
repository — the stable FD.io repositories publish no Ubuntu
26.04 build — with DPDK taken from the VPP-bundled
`vpp-plugin-dpdk`. zebra-rs `26.12.4` and cradle-rs `1.1.10`
from the zebra-rs apt repository. FRR comes from the Ubuntu
26.04 archive (10.5.x).

#### 2.1.1 The hybrid plane: `vpp-dpdk-afpacket-wan` (ED-18a)

> **Status:** implemented (patches 101-105: plane identity and
> Ansible, name resolution and pre-flight, QoS HTB rendering,
> retraction and watchdog, and this documentation), **not yet
> live-verified**. No run under traffic has happened; live
> shaping, retraction/persistence and performance are Phase 6
> runbook entry P6-22 (register ED-18a.3-a.5). Treat a first
> deployment as a validation exercise, as with baremetal
> (section 2.3). The design record is
> `docs/edge/phase5/ed18-wan-af-packet-tc-design.md`.

Upstream VPP has no egress scheduler, so on `vpp-dpdk` and
`vpp-af-xdp` a QoS policy's outbound scheduling rows are counted
and disclosed, not applied (classification, DSCP marking and
inbound policing are applied; section 4.2). The hybrid plane
restores scheduling on exactly the interfaces that need it —
the WAN ports — by moving those ports' transmit path back
through the kernel, where tc HTB lives, while everything else
stays in VPP:

- LAN ports stay DPDK-bound (`vpp_pci_devices` lists LAN devices
  only). Tunnels, NAT44, the ACL firewall, LAN-NAT and multilink
  steering stay in VPP exactly as on `vpp-dpdk`.
- Each listed WAN netdev stays kernel-owned (never vfio-bound).
  Ansible creates a VPP af-packet host interface on it with
  `qdisc-bypass-disable` and the physical MAC, so transmit from
  VPP enters the kernel through a packet socket and leaves via
  `dev_queue_xmit` — through the root qdisc on the physical
  netdev. (AF-XDP cannot do this: its transmit path bypasses the
  kernel qdisc, which is why `vpp-af-xdp` shares the scheduling
  degradation.)
- A QoS policy bound to an af-packet WAN interface renders its
  HTB tree on the physical netdev — the same tree the kernel
  plane renders (root class at the TX rate, realtime capped at
  its limit percent, data queues sharing by weight and borrowing
  idle capacity, best-effort default class), keyed on the DSCP
  marks VPP writes. Those scheduling rows are applied, not
  counted as dropped; rows bound to a non-af-packet interface
  keep the counted disclosure. Ingress policing stays in VPP;
  no tc ingress qdisc is rendered.
- Addressing is unchanged: the physical WAN netdev carries no IP
  address, addresses live on the VPP interface and its linux-cp
  tap (`vpp<N>`), and FRR/zebra-rs see the tap as on `vpp-dpdk`.
  Do not configure the listed WAN netdevs in netplan or
  NetworkManager.

**When to choose it** (design section 1):

- Choose `vpp-dpdk-afpacket-wan` when egress scheduling on the
  WAN is a hard requirement *and* the WAN circuit rate is
  comfortably below what the kernel transmit path sustains on
  the target hardware. af-packet is a copy-based kernel socket
  path: the WAN port's packets-per-second ceiling drops to
  kernel-stack rates (small-packet workloads hit it first) and
  the kernel transmit path plus HTB consume host CPU per packet
  on top of VPP's polling cores. The variant is sound when the
  carrier circuit — typically well below NIC rate — is the
  binding ceiling. No performance numbers are claimed yet; the
  P6-22e measurement on target-class hardware is the evidence
  this judgement will rest on, and a VM number does not settle
  it.
- Stay on `vpp-dpdk` or `vpp-af-xdp` when WAN throughput or CPU
  headroom matters more than scheduling; the policing caps still
  bound the realtime class from above.
- Stay on `kernel` when the VPP features (multilink plugin,
  LAN-NAT, VPP tunnel forms) are not needed at all; it already
  has faithful HTB with no hybrid topology. `cradle` likewise
  renders the tc HTB tree, with its own limits (section 4.1).

**Operator configuration.** In
`ansible/edge/group_vars/all.yml` (or `-e` overrides):

```yaml
edge_dataplane: vpp-dpdk-afpacket-wan
dpdk_mode: vm-nic                     # required; no-pci is refused
vpp_pci_devices: ["0000:03:00.0"]     # LAN devices only
edge_mgmt_interface: eno1             # never a WAN candidate
edge_af_packet_wan_interfaces: [eno2] # every WAN netdev, kernel names
edge_af_packet_wan_mtu: 1500          # one MTU for both sides of the hop
edge_af_packet_wan_offloads: "on"     # see the D4 note below
```

`edge_af_packet_wan_mtu` sizes both the host netdev and the VPP
host interface from one variable so the two cannot drift into a
jumbo-frame black hole; raise it (for example to 9000) only when
the whole WAN path carries that MTU. The interface list is also
passed to the agent unit (`REFLEXION_AF_PACKET_WAN_INTERFACES`),
which cross-checks it against the applied configuration on every
apply. Kernel-owned LTE/WiFi interfaces keep their existing
treatment and are not af-packet candidates. Leave at least one
core outside the VPP worker set (`vpp_main_core`, `vpp_workers`)
for kernel WAN processing and pin the WAN netdev's IRQs there;
record the choice in the deployment.

**Offloads: the D4 consequence, stated plainly.** The default
`edge_af_packet_wan_offloads: "on"` keeps tso/gso/gro enabled on
the WAN netdevs. This is a deliberate maintainer decision
(2026-12-13, performance priority, design decision D4), not a
driver default — Ansible sets it explicitly by ethtool on every
listed netdev. The cost is accounting accuracy: a GSO
superpacket entering HTB is accounted as one large packet, so
class rates and burst behaviour are distorted relative to
wire-sized packets, and the realtime limit percent and the data
queues' shares are approximate under GSO load rather than exact.
Setting `"off"` disables the offloads explicitly instead, for
honest HTB accounting at higher CPU cost. Either way the choice
is recorded in the deployment; the P6-22e measurement may
revisit the default.

**Refusal rules.** The playbook (before installing anything) and
the agent (at apply time, before partial application) refuse,
naming the offender:

- the management interface in `edge_af_packet_wan_interfaces`;
- the same device in `vpp_pci_devices` and its netdev in the WAN
  list (a device cannot be both vfio-bound and kernel-owned);
- the hybrid plane with an empty WAN list (that is `vpp-dpdk`
  with extra steps), or with `dpdk_mode: no-pci`;
- a type-WAN interface in the applied configuration that is not
  listed — mixed scheduled/unscheduled WANs are refused, every
  WAN interface must be af-packet;
- a listed netdev that is absent, admin-down, or carrying a
  global IP address (carrier absence alone does not refuse: an
  unplugged circuit surfaces as link-down, it does not brick
  unrelated configuration changes);
- an af-packet interface missing in VPP, or qdisc bypass enabled
  or unproven on it (bypass on would silently skip the qdisc —
  the one failure this plane must never hide).

**Failure behaviour.** The plane's purpose is scheduling, so
silently not scheduling is the one unacceptable outcome, and
there is no note-counted "QoS applied except scheduling" result
on this plane — that honest outcome is what `vpp-dpdk` already
provides. If `tc` is unavailable or the HTB tree fails to render
or apply, the apply fails hard before partial application and
the previous plan is restored; a rebuild that fails part-way
restores the previous tree first, so the WAN is never left with
a half-built tree. If VPP comes back without the af-packet
interfaces (or with bypass enabled/unproven), the watchdog
enters the named `af-packet-unverified` error state — logged
with the missing interfaces and the remedy, no partial restore
attempted — and restores when they return, re-verifying
bypass-off before programming anything. Removing the QoS policy
removes the tree; switching dataplane away removes the trees and
the af-packet interfaces (keep `edge_af_packet_wan_interfaces`
populated for the switch run so the netdevs are known; returning
a WAN device to DPDK is then an explicit re-run with it in
`vpp_pci_devices`). The management interface is never a qdisc
target, in any of these paths.

### 2.2 Run the playbook

```sh
cargo build --release            # in edge/agent/, produces the agent binary
cd ansible/edge
ansible-playbook -i inventory setup.yml
ansible-playbook -i inventory setup.yml -e dpdk_mode=vm-nic \
    -e '{"vpp_pci_devices": ["0000:00:05.0"]}'
ansible-playbook -i inventory teardown.yml
```

The playbook installs the agent binary (variable
`reflexion_agent_src`, defaulting to the `edge/agent/` release build;
set it to `""` if the binary is already on the target) and
enables the `reflexion-agent` unit. The unit only guarantees
boot order (VPP → routing daemon → agent); before the agent can
do anything, the device must be registered (next section) —
registration is an operator step, not part of the playbook.

Switching the control plane on a live host is a playbook re-run
plus a re-sync: the agent notices the plane change in its
applied state and converges with a full apply.

### 2.3 Baremetal

> **Status:** baremetal is supported by design, not yet by
> validation. No baremetal run has happened; the first one is
> part of Phase 6 and shares most of ED-02's validation (DPDK
> poll-mode drivers on real NICs, IOMMU grouping, hugepage
> allocation, link negotiation, real-traffic forwarding). Treat
> the first host as a validation exercise with console access,
> not as a production install.

Set `edge_target: baremetal` (the default `vm` changes
nothing). Before installing anything, the playbook then runs
the checks in `ansible/edge/tasks/target-checks.yml`, above
all management-access protection: the designated management
interface must exist, carry a global IPv4 address, and appear
in no WAN/LAN list, no AF_XDP list, and no DPDK PCI list
(resolved through `/sys` to the kernel interface it currently
is) — the playbook refuses a configuration in which VPP/DPDK
would seize the interface you manage the host through. It
also refuses vfio noiommu mode on baremetal unless
`edge_baremetal_allow_unsafe_noiommu: true` accepts
unrestricted device DMA on IOMMU-less hardware, and warns
about CPU/memory sizing, a missing LAN designation, hugepage
allocation state, and invisible IOMMU groups.

**Hardware.** Two requirement sets apply, and they are not the
same document. The original flexiWAN system requirements —
the thresholds the agent's System Checker enforces — are at
least 2 CPU cores (3 when QoS is used), 4 GiB RAM minimum
(8 GiB recommended), 16 GiB disk, and at least two NICs.
reflexion's pins add their own expectations on top: the VPP
planes reserve `vpp_nr_hugepages` × 2 MiB (1024 × 2 MiB =
2 GiB by default) before VPP starts, VPP's poll-mode workers
spin on their cores (plan main core + workers plus headroom
for the management plane; the 2-vCPU VM starved until it was
raised to 4), and DPDK binding needs NICs with a poll-mode
driver in the bundled DPDK plus an IOMMU (VT-d / AMD-Vi)
enabled in firmware. USB NICs have no DPDK path; use PCIe
NICs for the data plane. Under Secure Boot, the opt-in
`edge_ntop` PF_RING DKMS module additionally needs MOK
signing, and a kernel update can leave it unbuilt.

**NIC planning.** Three physical ports is the comfortable
shape: management (kernel-owned forever, static address,
SSH), WAN, and LAN. Two ports (management + WAN, LAN served
elsewhere or single-arm) also works; the playbook warns when
no LAN is designated so the choice is conscious. Decide the
role of every port before installing, and record the PCI
address of each data-plane port (`lspci -D`, `ethtool -i`):
`vpp_pci_devices` is written in PCI addresses, the interface
designation in kernel names, and the checks cross-verify the
two.

**Installer flow.** Install Ubuntu Server 26.04 from the
official image. In the installer, configure only the
management interface (static address recommended) and enable
the OpenSSH server; leave WAN/LAN unconfigured in netplan —
the agent owns their addressing, and a netplan address on a
port DPDK later binds is a confusion source. For headless
hosts, set up the serial console before first boot if the
hardware offers one (IPMI SOL or a physical UART): add
`console=tty0 console=ttyS0,115200n8` to
`GRUB_CMDLINE_LINUX` in `/etc/default/grub`, run
`update-grub`, and enable `serial-getty@ttyS0`. Confirm SSH
reachability on the management address, then run the
playbook from your workstation:

```sh
ansible-playbook -i inventory setup.yml \
    -e edge_target=baremetal \
    -e edge_mgmt_interface=eno1 \
    -e '{"edge_wan_interfaces": ["eno2"],
         "edge_lan_interfaces": ["eno3"],
         "vpp_pci_devices": ["0000:03:00.0", "0000:04:00.0"]}' \
    -e dpdk_mode=vm-nic -e vpp_vfio_noiommu=false
```

(`dpdk_mode=vm-nic` is the historical name for "bind the
listed PCI NICs to vfio-pci"; it is the same mechanism on
baremetal. With `edge_dataplane: vpp-af-xdp` or the kernel
planes, no PCI binding happens and `vpp_pci_devices` stays
empty; the AF_XDP interface list is checked the same way.)

**First-boot verification.** After the run — and again after
a reboot, which is when hugepages, vfio binding, and unit
ordering prove themselves — check: management SSH still
answers; `systemctl status vpp frr reflexion-agent` (or
`zebra-rs`); `grep HugePages /proc/meminfo` shows the
reservation; `lspci -k` shows the data-plane NICs on
`vfio-pci` and the management NIC on its kernel driver; the
agent's local UI System Checker is green; and only then
register the device (section 3).

**Recovery.** If management access is lost anyway, use the
serial console or a local keyboard: `systemctl stop vpp
reflexion-agent` stops the data plane, `fwkill` returns the
host to plain netplan, and `teardown.yml` with the same
`vpp_pci_devices` list unbinds the NICs from vfio-pci back
to their kernel drivers (clearing `driver_override` and
re-probing). A NIC whose management role was taken by
mistake can be reclaimed the same way by hand:
`echo "" > /sys/bus/pci/devices/<pci>/driver_override`,
unbind, then `echo <pci> > /sys/bus/pci/drivers_probe`.

## 3. Running the agent

```
reflexion-agent register --server https://manage:3443 --token <org registration token>
reflexion-agent run        # reconnects with backoff (alias: daemon)
reflexion-agent status     # registration state + applied config version
reflexion-agent rollback   # restore the previous configuration
reflexion-agent plan FILE  # offline: print the edge plan a request set implies
reflexion-agent ui         # local web UI (see 3.1)
reflexion-agent version    # component versions (agent, protocol, VPP/FRR)
```

The operator commands mirror the original `fwagent` set
(the semantic mapping, including where this agent differs,
is in the internal design document, "fwagent CLI parity"):

```
reflexion-agent stop           # disconnect from the backend (router stops too;
                               # -r keeps the router, -a is accepted for compatibility)
reflexion-agent start          # reconnect (-r also starts the router services)
reflexion-agent reset -s       # clear the applied configuration, stay registered
reflexion-agent reset          # full reset: registration + configuration
                               # (-p also clears PPPoE entries, -q skips the prompt)
reflexion-agent show --status daemon        # is the daemon running?
reflexion-agent show --configuration all    # applied configuration
reflexion-agent show --networks all         # interfaces and their roles
reflexion-agent dump           # support archive (fwdump-<host>-<time>.tar.gz;
                               # --full adds the applied configuration and the
                               # full probe set; the last 3 dumps of each kind are kept)
reflexion-agent cli -f requests.json   # inject a request set into the running
                               # daemon (applied like a backend push; -I reports
                               # per-request results, -t takes a JSON or YAML template)
reflexion-agent simulate -c 10 --token <token>   # load-test: hold 10 fake devices
```

`stop`/`start` do not kill the daemon: they record the
connection state in the state directory, and the running
daemon follows it within about a second (systemd still owns
the process: `systemctl stop reflexion-agent` stops the
daemon itself). `reset` asks for confirmation — delete the
device in the management frontend first — unless `-q` is
given; afterwards, re-register and restart the agent
service. Long option names also accept the original's
underscore spellings (`--dont_stop_vpp` works like
`--dont-stop-vpp`), and short options mirror the original's
letters.

`run`/`daemon` also read the original's two configuration
files, `-c fwagent_conf.yaml` and `-d debug_conf.yaml`.
Settings that have an equivalent here are applied (the
management server, a machine-id override, the chunk delay,
the debug file's standalone mode and ignored-requests list);
a setting that asks for something this agent does not have
stops the daemon from starting and names the setting and
the reason — nothing is silently ignored. `cli` injection
is queued through the state directory: if no daemon is
running, the request set is not refused but processed when
the daemon next starts, and the command reports it as
queued.

Options that apply to all subcommands: `--state-dir DIR`
(default: the `REFLEXION_AGENT_STATE` environment variable
when set, else `/var/lib/reflexion-agent`) and
`--machine-name NAME` (default: the hostname). `register` takes `--server` (default
`https://localhost:3443`) and requires `--token`. `run` and
`plan` take:

- `--plane frr|zebrars` (default `frr`) — must match the
  control plane installed on the host.
- `--dataplane kernel|cradle|vpp-af-xdp|vpp-dpdk|vpp-dpdk-afpacket-wan`
  (default `vpp-dpdk`). `cradle` requires `--plane zebrars`;
  the hybrid value is section 2.1.1.
- `run` also accepts `--broker HOST:PORT` to override the
  channel endpoint returned at registration.

`plan` additionally accepts repeatable `--ifname DEV=VPPNAME`
pairs supplying the dev_id → VPP interface name resolutions
the translation needs; it reads a `sync-device` request set
from FILE (a `{"requests": [...]}` object or a bare array) and
prints the resulting edge plan without touching the system —
the way to inspect what a configuration would do.

Registration flow:

1. `register` posts the machine's identity and its interface
   list to the backend with the organization token. The
   interface list is the host's kernel-visible inventory
   (from `/sys/class/net` and `ip addr`), each entry carrying
   the `devId` derived from its sysfs path. Interfaces
   whose `devId` the backend does not accept (PCI / USB / VLAN
   forms are valid) are filtered out server-side; registration
   fails if none survive.
2. The issued device identity is persisted in the state
   directory (`identity.json`, mode 0600, plus the `machine-id`
   file).
3. In the frontend, **approve the device**. The backend only
   accepts registered *and approved* devices on the channel.
4. `run` holds the WebSocket channel open, reconnecting with
   exponential backoff (1 s doubling to 60 s), applies the
   configurations the backend pushes, and answers its
   statistics polls.

### 3.1 The local web UI

`reflexion-agent ui` serves the local setup UI — the counterpart
of the original flexiEdge's :8080 web UI — as its own mode of the
agent binary, so it works before the device is registered (the
edge playbook installs it as the `reflexion-agent-ui` unit,
enabled by default; `edge_agent_ui: false` turns it off). Its
presentation follows the original: a dark sidebar, a white
topbar, white cards on a pale background, and pill-shaped
status badges. It has six pages:

- **Home** (`/`) — device information in the original's
  label/value style: hostname, OS and kernel, agent and
  protocol versions, the device ID, the registration state and
  broker, the applied configuration version, and the device
  management / data plane (VPP) / routing (FRR) service states
  as running/stopped pills.
- **System Checker** (`/checker`) — the host checked against
  the flexiWAN system requirements (OS, CPU cores, memory,
  disk, hugepages, the state of the vpp / routing-daemon /
  agent services, NIC count, backend reachability), each line
  shown as a Passed, Warning or Failed pill, with a warning
  banner when anything failed. Lines with a safe fix offer a
  **Fix** button — raising `vm.nr_hugepages` to 1024 at
  runtime (not offered while the VPP service is running), or
  starting a stopped vpp / routing / agent service — behind
  a confirmation page; after the fix the line is re-checked
  and its new result reported. All other lines say what to
  change and cannot be fixed from here: the checker never
  installs packages, changes network configuration or binds
  interfaces. Fixes need the UI to run as root.
- **Interfaces** (`/interfaces`) — the host's real interface
  inventory (MAC, MTU, link/carrier, driver, addresses). When
  the UI runs as root, an admin can also set a static IPv4
  address, gateway and DNS servers per interface; saving writes
  the UI-managed netplan file
  (`/etc/netplan/60-reflexion-ui.yaml`, previous version kept as
  a timestamped backup), validates it with `netplan generate`
  and applies it. Interfaces the data plane owns (VPP/DPDK) are
  not kernel interfaces and do not appear.
- **Settings** (`/settings`) — the registration state (backend
  URL, broker, applied configuration version, agent service
  state) and the registration form: entering the organization
  token performs exactly the CLI `register` request. Approve
  the device in the frontend afterwards, as in step 3 above.
- **Troubleshoot** (`/troubleshoot`) — the journals of the
  `reflexion-agent` and `reflexion-agent-ui` units (line count
  and a substring filter), plus **Download all logs**: a
  `.tar.gz` with the journal exports, the system-checker
  results, the interface inventory and version facts — the
  counterpart of the original's fwdump. The archive is built
  only from those texts; the device identity, the UI password
  and registration tokens are never included.
- **Advanced** (`/advanced`) — a System Services table
  (device management, the UI itself, VPP, FRR) with a status
  pill and a restart button per service, and the danger zone:
  **Clear Device Configuration** deletes the applied
  configuration (the device stays registered), and **Reset
  Device** deletes the identity and the applied configuration,
  back to unregistered — delete the device in the management
  frontend first, as the original requires. Both actions ask
  for confirmation on a separate page before they run.

![Agent local UI home page](images/agent-home.png)

*Home: device information, registration state and service
pills (demo capture; on this host the systemd units are not
installed, which the pills report as such).*

![Agent local UI system checker](images/agent-system-checker.png)

*System Checker: Passed / Warning / Failed lines, with a Fix
button on the lines that offer a safe fix.*

![Agent local UI troubleshoot page](images/agent-troubleshoot.png)

*Troubleshoot: unit journals with a line count and filter,
plus the all-logs download.*

![Agent local UI advanced page](images/agent-advanced.png)

*Advanced: the System Services table and the danger zone
(clear configuration / reset device).*

Access control: set an admin password with the
`REFLEXION_UI_PASSWORD` environment variable or a `ui-password`
file in the state directory. The UI then serves a login form
at `/login` (user `admin`); a successful login issues a
session cookie (HttpOnly, 12-hour sessions, Logout in the
topbar), and unauthenticated requests redirect to the login
page. **With no password set, the UI binds the loopback
interface only and skips the login** — it is never served
unauthenticated on a LAN address.

![Agent local UI login page](images/agent-login.png)

*The local UI login (user `admin`, the configured admin
password).*

`--bind` / `--port` (default
8080) override the listen address; a non-loopback `--bind`
without a password is refused back to loopback. The UI speaks
plain HTTP by default: on a LAN, treat it as a setup tool on a
trusted segment (the original's management network), not as
an internet-facing service.

HTTPS (optional): configure a certificate pair — the
`--https-cert CERT --https-cert-key KEY` options of the `ui`
command, or the `REFLEXION_UI_HTTPS_CERT` /
`REFLEXION_UI_HTTPS_CERT_KEY` environment variables (the edge
playbook's `edge_agent_ui_https_cert` /
`edge_agent_ui_https_cert_key` variables feed the latter) —
and the same port serves HTTPS instead, with the session
cookie gaining the `Secure` attribute. The behaviour mirrors
the backend's TLS scheme: both files set and loadable →
HTTPS only (point the browser at `https://…`); only one of
the pair set, or a file that cannot be read or paired with
the other → the UI refuses to start and names the file;
neither set → plain HTTP, with the startup log saying HTTPS
is not configured. There is no HTTP→HTTPS redirect — the UI
has a single port, unlike the backend's two listeners — so
an `http://` bookmark stops working once a pair is
configured.

## 4. The management workflow

The frontend's sidebar follows the original flexiWAN UI
(Home, Dashboards, Account, Users, Inventory, Traffic
Optimization, Security, High-Availability, App Store,
Troubleshoot). The screens the code implements:

- **Dashboards** — network connectivity (each device's
  approval/connection state, its link-monitor internet
  access when reported, and the tunnels between devices);
  the world map (devices plotted by their stored coordinates
  on a coordinate plot with a graticule — no map tiles are
  loaded, and devices without coordinates are listed below
  the plot); and traffic PPS/BPS (aggregate receive/transmit
  rates across all devices, from the stored per-device
  statistics; byte rates are labelled B/s).

- **Accounts and organizations** — account selection;
  organization list, creation, default-organization selection,
  deletion; members (list, invite, remove); per-organization
  notification settings and the notifications list.
- **Registration tokens** — list (masked), create, delete.
- **Devices** — list and detail: approval, configuration
  apply, device-token rotation (section 5.6), deletion,
  static routes (list / add / delete), and JSON views of
  configuration, status, health, statistics, tunnels and
  logs.
- **Tunnels** — the active tunnels of the default organization,
  with a minimal creation form (device to peer, or two devices
  site-to-site; encryption and routing selectable). Creation
  uses the fork's `POST /api/devices/apply` `tunnels` method;
  path-label selection and hub-and-spoke are API-only.
- **Path labels** — list, create, delete. Labels are the
  building block of path selection: a tunnel or a DIA (direct
  internet access) interface carries labels, and policies route
  by label.
- **Path selection (multilink) policies, QoS policies,
  firewall policies, IPsec peers, application identifications,
  VRRP groups, device jobs, the app store and invoices** are
  presented as named collections with a per-field editor
  (create / edit / delete where the API supports it; read-only
  detail for jobs, the app store catalog — which also offers
  purchase — and invoices). The modelled fields come from the
  golden master, which remains the authoritative shape; fields
  the editor does not model are preserved verbatim when you
  save, free-form subtrees (for example a QoS policy's
  outbound/inbound objects) are edited as JSON inside the form,
  and the raw-JSON document view remains available.

The screens below are demo-data captures (see the note in
1.2): a fictional organization with seven branch edges.

![Organization summary](images/frontend-summary.png)

*Summary: device and tunnel counters for the organization.*

![Device list](images/frontend-devices.png)

*Devices: approval and connection state per device.*

![Network connectivity dashboard](images/frontend-connectivity.png)

*Network connectivity: devices with their link-monitor
internet access, and the tunnels between them.*

![World map dashboard](images/frontend-world-map.png)

*World map: devices plotted by stored coordinates on the
equirectangular coordinate plot; devices without coordinates
are listed below it.*

![Traffic PPS/BPS dashboard](images/frontend-traffic.png)

*Traffic PPS/BPS: aggregate receive/transmit rates across
all devices, from the stored statistics.*

![Path selection policy editor](images/frontend-policy-editor.png)

*The per-field editor for a path selection policy, with its
rules; the raw-JSON view remains one click away.*

### 4.1 Path selection and quality-based routing

A path selection policy is a list of rules. Each rule
classifies traffic (by application, application category /
service class / importance, or IP/port) and assigns path
labels, grouped, with a per-group selection order:

- **priority** — failover: labels are tried in order;
- **load-balancing** — traffic is spread across the group's
  labels;
- **link-quality** — labels are chosen by measured link
  quality (loss, delay, jitter of the tunnels).

A rule also carries a fallback (route by destination, or
drop) and, by default, overrides the default route.

For link-quality there is **nothing to tune in the UI** — this
matches flexiWAN's documented QBR behaviour. What the edge
actually does with a quality group is specified, though: each
rule resolves to a *service-class profile* (from the traffic's
application identification), and a link is eligible while its
measured loss / RTT / jitter stay under the profile's ceilings.
The shipped defaults are derived from ITU-T G.1010; for the
operator the table below is what "good enough for this kind of
traffic" means out of the box:

| Service class | RTT ceiling | Loss ceiling | Jitter ceiling |
|---|---|---|---|
| telephony | 300 ms | 3 % | 10 ms |
| multimedia-conferencing | 300 ms | 1 % | 10 ms |
| real-time | 400 ms | 1 % | 20 ms |
| signaling / network-control / oam | 500 ms | 1 % | — |
| low-latency | 400 ms | 1 % | — |
| multimedia-streaming / broadcast-video | — | 1 % | — |
| high-throughput / default | — | 1 % | — |

When no link is eligible, the best link by the profile's
criterion (loss, or delay for low-latency) is used anyway —
quality selection never blackholes a group by itself. A link
must cross a ceiling in 3 consecutive evaluations before its
eligibility flips, so brief spikes do not reroute traffic.
The full derivation (and how to replace the table on a device,
via the plugin's `fwabf quality-requirements` CLI) is in
`docs/edge/phase5/phase5-multilink-node-design.md`
section 9.

On the kernel data plane, multilink takes a route-level
form: for each policy rule the agent owns an `ip rule` and a
routing table (rule priorities 20000 and up, tables 200 and
up — a band the routing daemons do not allocate) and steers
the rule's prefix to the selected link, re-evaluating with
the same quality eligibility as the VPP form. Two
differences are inherent to the form and are stated rather
than hidden: load-balancing renders as ECMP multipath (the
kernel distributes flows by hash, not packets, unlike the
VPP form's per-packet selection), and a rule asking for
wan-rx attach cannot be expressed at route level — it is
counted in the plan's notes. On the cradle plane the same
route-level form steers through zebra-rs static routes
merged into the configuration document the sync engine
applies (cradle's forwarding consults the RIB zebra-rs
tees into it, not kernel policy routes), with the same
ECMP and wan-rx disclosures; a link without a known
gateway cannot steer there, which the plan notes.

### 4.1.1 WAN default routes and metrics

Plain DIA traffic (anything no path-selection policy
steers) leaves by the WAN default-route candidate set.
Each WAN gateway (`gateway` / `gateway6`), each
DHCP/RA/NetworkManager-learned gateway, and each
operator default route (`0.0.0.0/0` / `::/0`, tunnel
defaults included) is a candidate; all compete by
metric, lowest wins, equal metrics share traffic
(ECMP). The interface `metric` is the shared IPv4/IPv6
priority (lower is preferred; the backend auto-assigns
100 steps, and the frontend WAN row edits it); an
operator route without a metric counts as 0 and so
normally wins. Metrics must be below 2,000,000,000.
Carrier-down candidates are excluded; a monitored WAN
(`monitorInternet`) whose probes fail is demoted by
2,000,000,000, as on the original, so a healthy WAN
takes over and an all-down set still forwards. Only
the forwarding FIB follows this selection -- the host
management default route is never taken or changed.
Existing gateway+metric configurations gain this
forwarding default at the next apply. Candidate
defaults are not redistributed into OSPF/BGP, and
DHCP/RA address acquisition stays with the host stack
(the agent learns the gateway and re-renders it).

### 4.2 QoS

QoS policies classify by the same application identifications
and map service class + importance to the edge's queues. On
the VPP planes this is programmed into VPP. On the kernel
and cradle planes the agent renders the policy as host `tc`
commands: an HTB tree per WAN interface (a port class at the
interface's TX rate, the five queues as leaf classes — the
realtime queue capped at its limit percent, the data queues
sharing the rate by their weights), classification filters
that select a queue by the packet's DSCP and mark that DSCP
on egress, and an ingress policer capping the interface at
its RX rate. When the configuration also carries application
identifications, the agent classifies traffic by their rules
and marks each application's DSCP — derived from its service
class and importance through the traffic map and the queues'
DSCP rewrites — so the trees above consume the marks; the
per-importance inbound thresholds then apply to the
classified traffic (an nftables ladder on the kernel planes,
per-importance policers on the VPP planes). On the hybrid
`vpp-dpdk-afpacket-wan` plane the classification and DSCP
marking stay in VPP and the HTB tree is rendered on the physical
WAN netdev, so outbound scheduling is applied there rather than
counted as dropped (section 2.1.1); on `vpp-dpdk`/`vpp-af-xdp`
it remains counted and disclosed. The quality monitor's probes
mark CS6 at origin so they are not queued behind bulk data in
the HTB tree. Without
application identifications, the traffic map and the
thresholds have nothing to act on and are counted in the
plan's notes instead of applied. The full mapping is designs
12.3 and 12.6 in `docs/edge/phase5/phase5-design.md`.

On the cradle plane, QoS is only partly effective: tranche 35 (A5, F79)
measured the HTB caps working while DSCP marking did not reach the wire
and the reverse (inbound) policer did not distinguish classes; this is
a disclosed limitation, not kernel parity. The same tranche measured
cradle firewall deny, LAN-NAT and masquerade rendering into host
nftables that cradle eBPF forwarding bypasses (F76), tunnel traffic
egressing in plaintext (F77) and IKEv2 never egressing the WAN (F78).
Maintainer decision 2026-12-27 (recommended form, no exceptions): the F76-F78 fail-open shapes get named fail-closed refusal -- firewall deny, LAN-NAT (1:1 and port-forward), tunnel and IKEv2 (PSK and certificate) immediate; masquerade alone is disclosed and watched until the bridge-punt probe; the bridge punt is the mainline fix and a failed probe formalises the restriction; cradle stays a required variant; the upstream report is draft-only (separate owner); F79 stays in the disclosed-acceptance frame. Live re-verification is tranche 36 after push. The refusal is implemented in the agent: the apply error names every guarded shape in the desired set.

Tranche 36 (2026-12-27) probed the bridge-punt fix by hand: the guard and disclosure notes work as designed (firewall deny / LAN-NAT / tunnel / IKEv2 on cradle are refused by name, masquerade alone applies with its disclosure), and punting routed-port IPv4 to the kernel made masquerade and LAN-NAT work, but firewall deny still needs an nftables iifname rendering correction under the fwd VRF, load-balancing did not distribute, tunnel decapsulation never reaches the punt (F77), and IKEv2 established its SA in the fwd VRF without inner traffic (F78). This was a probe, not a product pass: the cradle guard stays in place until the F76 punt implementation lands and a re-verification passes, and the tunnel/IKEv2 guards stay pending a next-stage decision. No closure is claimed; 21 parents unchanged.

Tranche 37 (2026-12-27) re-verified the implemented punt with the guard temporarily lifted only in a verification build: masquerade, punt, QoS, steering, bridge, transition/restart, deny, LAN-NAT 1:1, inbound deny-all and deny+LAN-NAT passed as judged, while port-forward failed on the new F82 shape defect (fixed in patch 225, live re-verification pending), load-balancing stayed single-egress, and a transition leak window (1,044 untranslated packets across 10 apply clusters) remains a disclosed remainder with its mechanism undetermined. The product guard is not lifted; deny/LAN-NAT/tunnel/IKEv2 stay refused on cradle until the next-stage decision. No closure is claimed; 21 parents unchanged.
Tranche 38 (2026-12-28, F82 live re-verification, transition leak-window mechanism, F83) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); cradle (verification build, deny/LAN-NAT guard only lifted) port-forward PASS and nat1to1 PASS with no untranslated LAN source on the wire, edgeAccess PARTIAL; kernel port-forward PASS, nat1to1 PASS, edgeAccess PARTIAL; AF-XDP traffic established on all three shapes but PARTIAL. F82 is resolved live on all three planes. edgeAccess on the non-designated WAN passes through on every plane (the ACL binds only the designated interface; the other WAN carries no inbound policy) — recorded as a semantics observation with no finding number; whether inbound deny-all extends to every WAN is a maintainer decision, not decided here. Leg 2 transition leak window: mechanism proven on the nft side, no pass claimed (1,276 packets, 12 clusters, about 0.185-0.242 s each, all untranslated; the punt run count stayed at full rate through the clusters while the nft sampler caught the table absent or incomplete — the rebuild_nft flush, delete, then line-by-line re-add sequence; steady-state deny effective). Fixed in patch 227 (single atomic nft -f - transaction), live re-quantification pending. New F83: AF-XDP inbound ACL withdrawal answered 502 acl_del retval -142 ACL_IN_USE_INBOUND on every withdrawal (plan-order retraction deleted each ACL while still applied; the object stayed behind unapplied); fixed in patch 228 (detach before delete), live re-verification pending. VM cleanup done, configVersion 1613, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged; the guard is not lifted (deny/LAN-NAT/tunnel/IKEv2 stay). Guard lifting and the edgeAccess other-WAN semantics are the next decisions, after the tranche 39 re-verification.
Tranche 39 (2026-12-28, leak-window re-quantification, AF-XDP ACL withdrawal, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT policy / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA kept; refusal re-confirmed after the product build was restored); leg 1 leak-window re-quantification PASS (deny-target UDP 500 pps plus masquerade 500 pps across 12 rebuild applies: 0 untranslated leak packets, 39,924 masquerade captures all translated, no LAN source, nft sampler 4,512 samples with the table never absent -- patch 227 closed the window live); leg 2 AF-XDP ACL withdrawal: withdrawal PASS (port-forward / nat1to1 / edgeAccess withdrawal applies all 200, no ACL residue, traffic refused after withdrawal -- F83 resolved live; edgeAccess other-WAN reachability 607 Mbit/s recorded as the same semantics observation, not mixed into the judgement), outbound policy withdrawal 200 with no residue but deny enforcement itself failed, so the leg is PARTIAL (new F85); leg 3 regression PARTIAL (cradle verification-build deny / LAN-NAT / port-forward / nat1to1 and kernel port-forward / nat1to1 PASS with no untranslated egress; bridge member L2 v4 and transit v4 blackholed on the unassigned-to-bridge transition, new F84; multilink steering with wanNatEnabled egressed untranslated with the LAN source and replies undelivered, new F86, while wanNat off passed); leg 4 multilink rules-to-empty probe clean (apply 200, no ml ACL residue, ping recovered). F84: entering a cradle bridge from the WAN-B unassigned (link DOWN) state left cradle_tc/cradle_egress/XDP attached to the bridge member and blackholed member L2 v4 and transit v4 (ARP resolved, v6/SVI fine, apply 200); entering from an assigned state worked, and a zebra-rs restart plus apply recovered -- convergence depended on transition history; fixed in patch 231 (bridge members render ebpf disabled), live re-verification pending. F85: the VPP outbound deny ACL was created but not applied to the LAN (deny-target iperf passed at 489 Mbit/s): applying fw-default-allow after the rule ACL replaced the interface input ACL list; fixed in patch 230 (one chain ACL per interface, inbound likewise), live re-verification pending. F86: AF-XDP multilink steering combined with wanNatEnabled egressed steered packets untranslated (LAN source on the wire, replies undelivered, apply 200, no disclosure note) because the steered packet leaves the feature arc by DPO imposition ahead of NAT44 in2out; fixed in patch 232 (NAT44 output-feature translation plus fwabf arc-order pin), live re-verification pending. Guard-lifting material is in place (leak window zero, F83 resolved, cradle steady-state deny/LAN-NAT/port-forward/nat1to1 enforced and withdrawn cleanly in the verification build), but the guard is not lifted: guard lifting and the edgeAccess other-WAN semantics remain maintainer decisions, undecided here, and whether F84 joins that bundle is part of the same decision; the tunnel/IKEv2 guards stay. VM cleanup done, configVersion 1775, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.
Tranche 40 (2026-12-28, F84 transition, F85 deny enforcement, F86 multilink + wanNat, regression) ran all legs: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged, DIA v4/v6 kept; refusal re-confirmed after the product build was restored); leg 1 F84 transition PASS (unassigned-to-bridge and assigned-to-bridge both apply 200, bpftool shows bridge members carrying reflexion_punt only with no cradle_tc/cradle_egress/XDP, member L2 and SVI and transit v4/v6 all 5/5 both directions, withdrawal clean -- with the reservation that the unassigned WAN-B was link UP, so tranche 39's link DOWN condition itself was not reproduced; attach state and traffic are directly proven both ways); leg 2 F85 deny enforcement PARTIAL (outbound PASS: one chain ACL with deny 5201 refused by timeout, permit 5202 at 348 Mbit/s, default 5203 at 344 Mbit/s, withdrawal clean and 5201 recovered at 520 Mbit/s; inbound single-chain PASS: edgeAccess allow 5201 at 633 Mbit/s, 5202 refused by the deny-all tail; inbound multiple -- edgeAccess allow plus portForward -- unproven, its apply failed with F87; no upgrade of the partial result); leg 3 F86 multilink + wanNat FAIL, unproven (apply 502 with F87 under both priority and swap, ping 0/5; steering itself and carrier failover established in the wanNat-off shape, and the fwabf arc order directly proven behind the ACL, QoS, LAN-NAT, local-control and nat-pre-out2in features; egress source translation and reply delivery unproven, F86 not closed); leg 4 regression PARTIAL (AF-XDP port-forward/nat1to1 apply 502 with F87, traffic unproven, withdrawal 200; kernel port-forward/nat1to1 traffic unproven through lab plane-switch residue, not counted as a pass here; DIA alone 5/5, QoS DSCP EF on the wire, LAN-NAT alone inbound 578 Mbit/s, LAN-NAT with steering 0/5 mechanism undetermined, tunnel VXLAN traffic unproven with no plaintext egress observed, multilink rules-to-empty unproven, cradle verification-build deny/port-forward/nat1to1/LAN-NAT established with no untranslated egress, plane switching partial through F87). F87 (product defect, mechanism proven, caused by patch 232): on VPP planes every WAN NAT shape (wanNatEnabled DIA, multilink + wanNat, portForward/nat1to1) failed apply with 502 `nat44_ed_add_del_output_interface` retval -81 `VALUE_EXIST`, leaving the feature-out registration behind as partial-apply residue. The pinned-VPP probe (27.02-rc0~975-g84d995637) established: feature-out alone does not enable postrouting (in2out untranslated, port-forward out2in works); the output registration alone enables both arcs (in2out translated, session replies, port-forward out2in and unsolicited-drop all established, including under ABF-steering simulation; fwabf itself unprobed); the two registrations are mutually exclusive, whichever is added second answers -81, so -81 must never be blindly classified as idempotent success -- it means either the safe output registration or the dangerous feature-only state; recovery from the feature-only state is feature delete then output add, in that order only; cross deletes do not clear the other registration. Fixed in code in patch 234 (output registration only rendered; -81 decided by the `nat44_ed_output_interface_get` readback, feature-only residue recovered once with a named error on failure; the port-forward path still renders the output registration on a wanNatEnabled=false WAN, which needs the out2in arc regardless of the general WAN NAT toggle -- a recorded reservation -- while kernel-owned WANs render no VPP NAT line, aligning with the general-NAT rendering), live re-verification pending in tranche 41, no pass claimed. F88 candidate (mechanism probe-proven, separate from F87, no speculative fix): with two WAN pools the translated source is not bound to the egress interface -- the first registered pool is chosen -- refuting patch 232's egress-pool-selection claim; tranche 41 checks the source per egress, failover included, and F86 stays open until then. The guard is not lifted and the edgeAccess other-WAN semantics remain a maintainer decision, undecided here. VM cleanup done, configVersion 1905, all interfaces unassigned, AF-XDP product build, no residue. No closure is claimed; 21 parents unchanged.
Tranche 41 (2026-12-29, F87 re-verification, F88 observation, regression) ran all legs, with a VM outage and restart mid-tranche and the remaining legs completed after recovery: leg 0 product guard PASS (port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with HTTP 502, configVersion unchanged; cradle DIA v4/v6 recovered 5/5 after a manual XDP detach, recorded as a lab plane-transition artifact with the apply-200 observation kept unnumbered); leg 1 F87 re-verification FAIL through new F89 (wanNat DIA first apply 200 with translation, reply delivery, iperf 392 Mbit/s and unsolicited inbound dropped, but the identical second apply 502; multilink + wanNat priority egress wan-a with translated source 10.10.2.1, the wan-b pool, iperf 482 Mbit/s, swap apply 502 and steering unmoved; port-forward traffic established under the 502 partial apply while withdrawal did not take, nat1to1 inbound unproven in the wanNat shape; partial-apply recovery and plane-switch return PARTIAL; port-forward/nat1to1 with wanNatEnabled=false PASS, inbound multiple edgeAccess allow 5201 not established with port-forward 15201 established and 5202 refused, the edgeAccess allow failure kept unnumbered as an F85 inbound remainder, mechanism undetermined); leg 2 F88 observation complete (priority egress wan-a source 10.10.2.1, swap egress wan-b source 10.10.2.1, carrier failover egress wan-b source 10.10.2.1, LAN source never on the wire, ping 5/5, iperf 412-473 Mbit/s; observation only, fix direction undecided); leg 3 regression: DIA PASS, outbound deny PARTIAL (enforcement established, apply 502 partial), QoS FAIL (F89 partial apply, no DSCP marking, policing distinction unstable, and new F90 below), LAN-NAT alone and with steering FAIL and multilink rules-to-empty FAIL (F89 partial apply), tunnel VXLAN PARTIAL (encapsulation egress proven, no plaintext LAN source, end-to-end unproven with no peer termination in the lab), kernel port-forward/nat1to1 PARTIAL (XDP dispatcher residue after plane switch, lab artifact or product residue undetermined, unnumbered); leg 4 cleanup PASS (configVersion 2092, all interfaces unassigned, AF-XDP, management path intact, no residue; evidence secret scan clean). F89 (product defect, mechanism proven, caused by patch 234): the nat44_ed_output_interface_get readback sent an empty body missing the defined u32 cursor, the pinned VPP logged a truncated message and answered nothing, so a registered output interface was never proven and every convergent re-apply of a WAN NAT shape wedged at 502 with partial apply; fixed in code in patch 236 (cursor sent and followed, same-shape dump/get audit clean elsewhere), live re-verification pending tranche 42, no pass claimed. F90 (product defect, reproduced twice): QoS withdrawal followed by ping crashed VPP with SIGSEGV in policer_plugin.so, and watchdog recovery dropped the name-book pci: records against the restarted VPP's empty dump (F29 residue drop misfiring), wedging every recovery apply; the crash mechanism is unproven (qos-on was an F89 502 partial apply, half-programmed policer state suspected), the code-provable record/order/name-book parts are fixed in patch 237, live re-verification pending tranche 42, no pass claimed. F87/F86 are not closed; F88 stays an observation with its fix direction undecided; guard lifting, the edgeAccess other-WAN semantics and the edgeAccess allow / XDP-residue remainders stay maintainer decisions, undecided here. No closure is claimed; 21 parents unchanged.
Tranche 42 (2026-12-29, F89 convergent re-apply, F90 QoS withdrawal and plane switch, F87/F86 re-verification, regression) ran all legs: leg 0 product guard PASS (seven cradle shapes refused by name with 502, configVersion unchanged) but cradle DIA FAIL (VPP XDP driver program residual after AF-XDP -> cradle switch blackholed traffic; manual detach plus zebra-rs restart recovered, recovery factor not separated); leg 1 core PASS with F89 resolution confirmed (after lab name-book surgery, wanNat DIA first plus identical second/third applies all 200, translated source, iperf, unsolicited inbound dropped; multilink + wanNat priority/swap established with F88 observation continuing, priority egress wan-a with translated source 10.10.2.1; port-forward with wanNat PASS; nat1to1 with wanNat FAIL, inbound connection refused while outbound established and wanNat=false inbound established; inbound multiple port-forward 15201 established and 5202 refused but edgeAccess allow 5201 timed out; plane-switch return FAIL, AF-XDP -> kernel applies 200 with ping 0/5 from XDP residue and kernel -> AF-XDP every apply 502 from name-book drop, reproduced three times without manual recovery); leg 2 FAIL, F90 reproduced three times (QoS apply/re-apply 200 and DSCP EF marking captured, withdrawal crashed VPP with SIGSEGV in policer_plugin.so with and without wanNat; VPP-restart name-book records retained and watchdog/agent-restart applies 200, but traffic recovery PARTIAL through stale ARP after the VPP MAC change); leg 3 F87/F86 re-verification PASS with no closure claimed (multilink + wanNat priority/swap/carrier, port-forward/nat1to1 with wanNat=false); leg 4 regression PASS/PARTIAL (DIA, outbound deny single chain, LAN-NAT alone/combined, multilink rules-to-empty PASS; tunnel VXLAN PARTIAL with encapsulation egress and no plaintext, end-to-end unproven; kernel port-forward/nat1to1 affected by XDP residue); leg 5 cleanup PASS (configVersion 2299, all interfaces unassigned, AF-XDP, management enp0s17 + tailscale0 intact, no residue, secret scan clean). Patches 239-241 fix the probe-proven parts (duplicate policer-input attach crashing on withdrawal after re-apply, name-book plane-switch conversion, residual XDP detach with readback, nat1to1 identity suppression, edgeAccess identity rendering as original parity); live re-verification pending tranche 43, no pass claimed. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.
Tranche 43 (2026-12-29/30, F90 re-verification at patch 244, product guard, QoS withdrawal, plane switches, nat1to1/edgeAccess inbound, regression) ran all legs: leg 0 PARTIAL (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK refused by name with 502, configVersion unchanged, guard PASS; withdrawal and DIA re-applies that had wedged ten times in the first attempt now all 200, assigned-interface residual XDP detached by the agent through its bpf_link, DIA ping v4/v6 5/5 and iperf established; but the unassigned interface's residual XDP was not detached and stayed through every plane switch until lab teardown, so the leg is PARTIAL and that scope remains unresolved); leg 1 FAIL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 502 with `policer_input` retval -2, configVersion unchanged, no crash and VPP pid unchanged, ping/iperf established, policer left behind unattached, DSCP tos 0 with no EF marking -- the F90 QoS face unresolved, mechanism since probe-proven as detach answering -2 on an interface with no policer-input feature config at all, which patch 239's detach-before-attach meets on every first apply); leg 2 PARTIAL (AF-XDP -> kernel: assigned XDP detached and name-book converted without manual surgery, applies 200, but DIA ping v4/v6 0/5 and iperf unreachable, mechanism undetermined in this tranche's evidence and unresolved; kernel -> AF-XDP and AF-XDP -> cradle -> AF-XDP both converged without manual surgery with ping 5/5 and iperf, management path intact throughout); leg 3 PARTIAL (nat1to1 with wanNat resolved: apply/re-apply/withdrawal/re-apply 200, inbound and outbound established, identity mapping beside the static mapping suppressed; inbound multiple: port-forward established and the deny side unreachable as expected, but edgeAccess allow unreachable and outbound ping 0/5 while combined, recovering after withdrawal, identity mapping and ACL permit rendered -- edgeAccess allow unresolved, other-WAN semantics not mixed into the judgement; wanNat=false port-forward/nat1to1 no regression); leg 4 PASS (DIA alone, multilink rules-to-empty, outbound deny single chain, LAN-NAT alone and with multilink steering all apply/re-apply 200 with traffic established and no LAN-source leak; multilink + wanNat priority egress wan-a carried translated source 10.10.2.1, the F88 pool-not-bound-to-egress observation continuing, not mixed into the judgement); leg 5 PASS (cleanup: all interfaces unassigned, lab removed, no NAT44/ACL/policer/classify/BPF/VRF residue, plane.conf removed, management path intact, AF-XDP, final configVersion 2404; evidence secret scan clean, no rotation needed). Patch 245 fixes the probe-proven QoS mechanism (delete-intent `policer_input` -2 and same-shape `qos_mark` disable -54 classified success); live re-verification pending tranche 44, no pass claimed. Kernel DIA unreachability, edgeAccess allow and the unassigned-interface residual XDP scope stay unresolved; guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here. No closure claimed; 21 parents unchanged.
Tranche 44 (2026-12-30, F90 QoS policer_input re-verification at patch 246, product guard, regression) ran legs 0-3: leg 0 PASS (cradle port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT / tunnel VXLAN / IKEv2 PSK all refused by name with 502, configVersion unchanged per refusal, withdrawal and DIA re-applies all 200, DIA ping v4/v6 5/5 each and iperf 489 Mbit/s; the unassigned p6-wan-b residual XDP remains a continuing observation outside the pass bar, unresolved); leg 1 PARTIAL (QoS with and without wanNat: enable, identical re-apply, withdrawal and post-withdrawal applies all 200 with configVersion advancing, 23 applies 200 and no 502 in the leg -- the tranche 43 policer_input -2 is resolved live; policer present while enabled, DSCP EF marking reached the wire at tos 0xb8 (323 packets with wanNat, 274 without), no LAN-source leak with wanNat, ping/iperf established, policer conform counter increasing; after withdrawal no policer/classify residue, marking gone (tos 0x0 only, 400 packets) and traffic restored; withdrawal from a partial state after manual policer deletion also 200 without wedging, VPP active with no restart, MainPID unchanged; PARTIAL because policing rate distinction stayed unproven in this shape -- ports 5201/5202 both about 500 Mbit/s with exceed 0, the egress side being a transmit-all marking policer, not a shape that produces rate distinction); leg 2 PARTIAL (DIA alone PASS, outbound deny single chain PASS with 5201 unreachable, 5202 and ping established and recovery after withdrawal, nat1to1 with wanNat PASS with inbound established, unreachable after withdrawal and outbound established, no regression; LAN-NAT alone and with multilink both applied 200 but traffic unreachable, ping 0/5 and inbound iperf unreachable, reproduced on re-check, yet translated egress was proven -- echo requests with source 10.10.1.10 captured at peer wan-a, reflexion-lannat translated counter increasing, identity mapping 10.10.1.10 present -- and no reply packet left the peer, which had no route to 10.10.1.10/32 (connected 10.10.1.0/30 only), so a missing peer return route is the likely cause; LAN-NAT had established in tranche 43 leg 4 and this driver derives from a tranche 41 copy, so this is not determined to be a product defect and no new defect number is assigned -- re-verification with the peer return route in place is required next tranche; multilink + wanNat F88 observation continuing, priority egress wan-a carried translated source 10.10.2.1 from the wan-b pool and swap egress wan-b carried 10.10.2.1, no LAN-source leak, traffic established, fix direction undecided; plane-switch round trip AF-XDP -> cradle -> AF-XDP established traffic, but the first DIA apply right after switching to cradle answered 502 on the residual XDP (p6-wan-b, xdpgeneric) and converged at 200 on the next apply, the F90 residual-XDP observation continuing, with no manual detach or surgery; one driver HTTP timeout during leg 2d withdrawal while SSH was also unreachable under high VM load, converging on the next apply in 8.2 s with state recovered, mechanism undetermined and not material for a speculative fix; kernel DIA and edgeAccess allow were not legs in this tranche and stay unresolved remainders); leg 3 PASS (cleanup and secret scan: all interfaces unassigned, lab removed with no namespaces, no policer/classify/NAT44/ACL/VRF/BPF residue, plane.conf removed, AF-XDP restored, management path enp0s17 + tailscale0 intact, final configVersion 2492; secret scan found no private keys, Authorization, Bearer or api key material, password/secret strings only in bindgen-generated code in build.log and PSK only in guard-refusal message text, no secret values, no redaction or rotation needed). No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
Tranche 45 equivalent on the new KVM lab (2027-01-01, patch 247 arrival and blob match confirmed, Ansible build complete; a new lab, not a resume of tranche 45 on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM, and this result does not substitute for it) ran legs 0-4: leg 0 LAN-NAT alone with the peer return route asserted (10.10.1.10/32 via 10.10.1.1, route table and route get checked) FAIL -- applies all 200, identity mapping present, translated egress and the reply both captured at the peer, no LAN-source leak, ping 0/5 and iperf unreachable both ways; wanNat=false passed both ways, wanNat=true made the identity mapping install a FIB `10.10.1.10/32 local receive on p6-wan-a/1` (nat-low) ahead of the LAN-NAT loopback receive route, so the reply never returned to the LAN, and a non-overlapping mapped prefix reproduced it -- tranche 44's missing-return-route explanation is refuted for this shape; leg 1 LAN-NAT with multilink FAIL by the same identity local FIB mechanism (priority/swap applies 200, no LAN-source leak, ping 0/5; multilink + wanNat alone also ping 0/5 with the F88 observation continuing, not mixed into the judgement, and driver-reconstruction shape differences reserved); leg 2 QoS policing rate distinction PASS (inbound policer shape: reverse iperf 9.85 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward 1.85 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer/classify residue, VPP MainPID unchanged, no policer_input -2 recurrence; EF marking unobserved in this shape, tos 0x0 only, which does not refute tranche 44's EF wire arrival); leg 3 regression and guard PASS with part not run (DIA ping v4/v6 5/5 and iperf 1.90 Gbit/s, outbound deny single chain, nat1to1 with wanNat inbound/outbound; cradle guard five shapes -- port-forward / nat1to1 / edgeAccess / outbound deny / LAN-NAT -- refused by name with 502 and configVersion unchanged, tunnel VXLAN/IKEv2 guard shapes not run for want of a driver, cradle DIA established, unassigned p6-wan-b residual XDP observed outside the pass bar, first cleanup apply after AF-XDP return answered the F23 named 502 and cleared on VPP restart); leg 4 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL residue, AF-XDP restored, management enp1s0 + tailscale0 intact, final configVersion 36; no secret material, no redaction or rotation needed). The leg 0/1 mechanism is numbered F91 (product defect, mechanism proven live and re-probed on the extracted pinned VPP with pg injection: identity only local-delivers, a per-address /32 rx-ip4 route only drops `no translation` in out2in, both together translate back and egress the LAN); patch 248 pairs every LAN-NAT identity mapping with that /32 rx-ip4 route, live re-verification on the KVM lab pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.
Tranche 46 on the KVM lab (2027-01-01, patches 248-249 arrival and touched-file blob match confirmed at origin/main afa84f4; a KVM lab, not a substitute for tranche 45 proper on the original VM -- prestate configVersion 2492 and residual-XDP state-dependent observations stay with the original VM) ran legs 0-5 exactly as judged, no upgrades: leg 0 LAN-NAT alone with the peer return route asserted PASS, F91 resolved live (apply/re-apply/withdrawal/re-apply all 200, identity mapping with the loopback-rx FIB forwarding, ping 5/5 both ways including inbound to the mapped address, iperf about 1.67 Gbit/s outbound and 2.22 Gbit/s inbound, translated egress captured, no LAN-source leak; wanNat=false and a non-overlapping mapped prefix also passed, no residue after withdrawal); leg 1 LAN-NAT with multilink FAIL (priority and swap applies 200, translated egress and the reply captured at the peer, but ping 0/5 and iperf unreachable both ways, the reply re-egressing the WAN with the LAN destination unchanged; the isolation probe reproduced it with the multilink policy alone, wanNat=false and no LAN-NAT, so it is neither F91 nor F88, the latter remaining a separate observation in the multilink + wanNat shape); leg 2 nat1to1 regression and overlap shape PARTIAL (nat1to1 with wanNat inbound/outbound ping 5/5 and iperf established, withdrawal behaviour correct, so the F90 identity suppression is unbroken; the overlapping LAN-NAT + nat1to1 shape keeps nat1 inbound working but the nat1 inbound ACL deny-all tail drops the LAN-NAT reply, a combined-semantics remainder for the maintainer, not numbered); leg 3 QoS policing distinction and EF PASS (EF marking tos 0xb8 observed on the wire, reverse iperf 9.78 Mbit/s against the 10 Mbit/s setting with violate counters increasing, forward about 1.60 Gbit/s unlimited, enable/re-apply/withdrawal/re-apply all 200, no policer_input -2 recurrence, no residue after withdrawal); leg 4 cradle guard PASS (tunnel VXLAN and IKEv2 shapes refused by name with the F77/F78 fail-closed messages, configVersion unchanged, no plaintext or LAN-source egress; the other five guard shapes likewise named 502; separately observed, not numbered: cradle DIA apply answers 502 on the IPv6 static route whose destination renders empty, and unassigned-interface residual XDP continues outside the pass bar); leg 5 cleanup and secret scan PASS (all interfaces unassigned, lab removed, no policer/NAT44/ACL or mapped-FIB residue, AF-XDP restored, management intact, final configVersion 72, no secret material). The leg 1 mechanism is numbered F92 (product defect, proven from the code and a failing probe: nothing recorded the WAN category in the multilink interface inventory -- classify_interface had no caller and lcp-create/link-line defaults classified every WAN as LAN -- so a lan-rx policy attached on WAN ingress and re-steered replies matching the classification prefix back out the WAN; the kernel form's unrestricted to-prefix ip rule shared the mechanism, the cradle static-route form does not); patch 250 classifies physical interfaces from the plan's typed records and restricts kernel steering rules per ingress interface, live re-verification pending, no pass claimed. No closure claimed; 21 parents unchanged. Guard lifting, edgeAccess other-WAN semantics and the F88 fix direction stay maintainer decisions, undecided here.

## 5. Operational notes

### 5.1 How configuration sync behaves

The backend pushes configuration as `sync-device` jobs; the
agent's sync engine keeps the dataplane converged:

- **Smart sync (the norm).** The desired request set is diffed
  against the last applied one, entity by entity. Unchanged
  entities are left alone — the dataplane keeps running —
  changed ones are re-applied, missing ones retracted.
- **Full sync** applies the whole plan. It happens when the
  backend sends a `full-sync` job, on the first sync, when the
  applied state is marked failed, when the control plane or
  data plane selection changed, and as the escalation when a
  smart sync fails: a failed delta is first rolled back by
  re-applying the previous plan in full, and only if that also
  fails does the engine escalate to a full sync of the desired
  set.
- **Interface names are resolved against the dataplane** (its
  interface dump and the agent's records), never guessed from
  host naming conventions; translation happens after
  resolution.

### 5.2 State and logs on an edge

Everything the agent persists lives in the state directory
(default `/var/lib/reflexion-agent`; the edge units export
`REFLEXION_AGENT_STATE` pointing at their systemd
`StateDirectory`, and the agent honours it, so the two stay
in step even if the directory is renamed):

| File | Contents |
|---|---|
| `machine-id` | The machine identity used at registration |
| `identity.json` | The issued device identity/token (mode 0600) |
| `applied.json` (+ `applied-staging.json`) | The sync engine's applied state: the last applied request set, the plan it produced, a failed flag, and the multilink label registry |
| `current.json` / `previous.json` / `staging.json` | The transactional configuration snapshots behind `status` / `rollback` |
| `plan-current.txt` | With the file target: the currently applied plan text |
| `ui-interfaces.json` | The local web UI's interface edit set (what `/etc/netplan/60-reflexion-ui.yaml` is rendered from) |
| `ui-password` | Optional: the local web UI's admin password (alternative to `REFLEXION_UI_PASSWORD`) |
| `name-book.json` | The agent's interface records: registered `dev_id` to interface name (and VPP name to `sw_if_index`). Kernel-family planes seed absent records from the live inventory and never overwrite an existing record; `REFLEXION_INTERFACE_MAP=dev_id=name,…` seeds explicit mappings at startup (the way to bind lab veth pairs, whose dev_id cannot be derived; a mapping naming the management interface is refused) |
| `upgrade.json` | The self-upgrade audit record (section 5.4): phase, target version, and the history of attempts, refusals and rollbacks |
| `default-route-runtime.json` | The default-route runtime overlay: link-monitor verdicts, carrier state and learned DHCP/RA gateways the observers recorded; the sync engine folds it into candidate selection (section 4.1.1) |

The agent logs to stderr; under the edge unit that is the
systemd journal (`journalctl -u reflexion-agent`). The
`reflexion-agent status` command prints the registration state
and the applied configuration version; `reflexion-agent
rollback` restores the previous configuration snapshot.

### 5.3 Known limits today

- Real-traffic verification of the edge data plane (multilink
  forwarding under traffic, DPDK on physical NICs, carrier-down
  failover) is Phase 6, single-VM netns scope so far -- see
  the project status in `README.md` and the compatibility
  matrix for the exact tranche boundary.
- WAN default-route candidates (section 4.1.1): the
  AF-XDP static-candidate core is live-verified
  (Phase 6 tranche 25: metric order/swap, ECMP,
  link-local gateway6, host main default unchanged);
  carrier/monitor actuation, kernel absent-table
  first apply, learned-gateway uptake, tunnel
  non-recursion and plane-switch residue PASSed in
  tranches 26-27; cradle IPv4 PASSed in the `fwd` VRF
  but cold-state IPv6 FAILed as F68 in tranche 27
  and again in tranche 28: the patch-199 tc flower
  punt filters are rendered but sit behind cradle's
  tcx ingress attach, so they never see the neighbor
  solicitation (ordering, not match condition;
  bpftool confirmation pending). Tranche 28 also
  exposed F69 (every apply after the first 502,
  retract included; fixed in code patch 201, live
  re-validation pending); legs 3-4 and the
  direct-.deb fallback were not run. Live
  re-validation ran in tranche 33; the remainder was proved by the tranche-34 member-to-member L2 leg (leg 1 member-to-member L2 PASS and leg 2 direct mechanism proof PASS, leg 3 MLD/RA PARTIAL/unproven, leg 4 direct-.deb fallback not run, leg 5 F75 recorded limitation only, no new finding, VM cleanup done configVersion 1171; F74 closed on the tranche-32 SVI half, tranche-33 transit core and tranche-34 member L2/mechanism proof under accepted switch semantics, MLD/RA and F75 separated as remainders, no parent closes, 21 parents unchanged) (maintainer decision 2026-12-26: switch semantics accepted, member isolation not implemented) (tranche 33: leg 1 F74 PARTIAL, transit core established live -- SVI echo and client1/client2 transit IPv4/IPv6 both directions all 5/5, also after retract/re-apply, iperf about 338 Mbit/s IPv4 / 296 Mbit/s IPv6 sender SUM, TTL/hop-limit decrement across the WAN-A L3 hop, patch 214 datapath effect proven for the transit core -- but one LAN ARP request and one NS flooded to the other bridge member (wan-b), so the 'no LAN ARP/NS leak' criterion is unmet; leg 2 MLD PARTIAL/unproven, no kernel-generated report captured in the widened join/query/delayed window, crafted report LAN-only as supplement only; leg 3 RA PARTIAL/unproven, no RA daemon present in the shape, RS captured on the LAN with no RA response and no WAN escape; leg 4 direct-.deb fallback not run, apt candidate matched the pin so the fallback path was not exercised; leg 5 F75 VLAN recorded limitation only, no re-validation leg; VM cleanup done, configVersion 1129; the flood copy is assessed, near-conclusively, as post-punt kernel-bridge flooding -- cradle XDP does not flood plain-bridge BUM (pinned disassembly) and TC l2_switch is not reached because the punt TCX_PASS ends the tcx chain -- and BUM flooding to all members is the switch semantics shared by the VPP bridge domain, cradle L2_MEMBERS and the kernel bridge, so the no-leak criterion cannot be met under switch semantics and member isolation would be a semantics change from the original/VPP form; by maintainer decision (2026-12-26) switch semantics are accepted and member isolation is not implemented, so the F74 remainder was proved by the tranche-34 member-to-member L2 leg (leg 1 member-to-member L2 PASS and leg 2 direct mechanism proof PASS, leg 3 MLD/RA PARTIAL/unproven, leg 4 direct-.deb fallback not run, leg 5 F75 recorded limitation only, no new finding, VM cleanup done configVersion 1171; F74 closed on the tranche-32 SVI half, tranche-33 transit core and tranche-34 member L2/mechanism proof under accepted switch semantics, MLD/RA and F75 separated as remainders, no parent closes, 21 parents unchanged), with no datapath change made and the tranche-33 host-originated non-leak not reproduced (host-originated BUM reached both members in tranche 34); F75 remains a recorded limitation only, fix not started, decision at VLAN implementation time). In plain terms, on cradle a bridge SVI address answers neighbor discovery, SVI-destination traffic passes and bridge-crossing transit traffic is now established live (patch 214 proven for the transit core, tranche 33), but LAN ARP/NS still flood to other bridge members as switch semantics dictate; by maintainer decision (2026-12-26) this switch-semantics flooding is accepted and member isolation is not implemented, so the F74 remainder was proved by the tranche-34 member-to-member L2 leg (leg 1 member-to-member L2 PASS and leg 2 direct mechanism proof PASS, leg 3 MLD/RA PARTIAL/unproven, leg 4 direct-.deb fallback not run, leg 5 F75 recorded limitation only, no new finding, VM cleanup done configVersion 1171; F74 closed on the tranche-32 SVI half, tranche-33 transit core and tranche-34 member L2/mechanism proof under accepted switch semantics, MLD/RA and F75 separated as remainders, no parent closes, 21 parents unchanged), with no datapath change made, F74 is closed, and VLAN-tagged local-destination unicast is a recorded limitation (F75). On cradle, identical link-local
  nexthops collapse to one; candidate defaults are
  not redistributed into OSPF/BGP; a link-monitor
  verdict actuates only where the probe can bind to
  the WAN host netdev; PPPoE derives no candidate.
  On zebra-rs, BGP redistribution renders
  `connected`, so kernel routes are not
  redistributed as in the FRR form.
- The hybrid `vpp-dpdk-afpacket-wan` plane (section 2.1.1) is
  implemented but not live-verified: whether its HTB tree
  actually schedules under traffic (including tunnel
  outer-header DSCP marking per tunnel form), retraction and
  reboot persistence, and its performance ceiling are Phase 6
  runbook P6-22 / register ED-18a.3-a.5. No performance numbers
  are claimed for it.
- Cradle multilink steering is implemented (section 4.1)
  but its live forwarding behaviour — including tunnel
  links, whose egress device is not an eBPF port — is
  Phase 6 verification, not yet observed.
- The frontend's per-field editors model the golden master's
  declared fields; subtrees the spec itself leaves free-form
  (QoS outbound/inbound, policy classification, a purchased
  application's configuration) are edited as JSON inside the
  form rather than as individual controls.

### 5.4 Upgrading the agent software

The agent upgrades itself on the backend's instruction; the host
OS is not upgraded by this mechanism. The Edge Ansible installs
the layout it needs: versioned binaries under
`/usr/local/lib/reflexion-agent/versions/<version>/`, `current`
and `previous` symlinks beside them, and systemd starting the
agent through a launcher copy (`reflexion-agent-launcher`) that
upgrades never replace.

To upgrade devices, post an upgrade schedule carrying the target
version and the edge tarball's SHA-256 (from the release's
`SHA256SUMS`):

```sh
curl -X POST "$BACKEND/api/devices/$DEVICE_ID/upgdSched" \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"version": "0.2.0", "sha256": "<hex from SHA256SUMS>"}'
```

Add `"date": "2026-12-20T03:00:00Z"` to schedule it (each device
adds up to five minutes of jitter so a fleet does not stampede
the release host; a device offline at the appointed time upgrades
when it reconnects). The bulk route
(`POST /api/devices/upgdSched` with `devices: [...]`) takes the
same fields. A schedule with only a date keeps the historical
behaviour: stored, nothing queued.

What happens on the device:

1. The backend queues the original's `upgrade-device-sw` job,
   extended with the checksum. **The checksum arriving over the
   authenticated device channel is the trust anchor**: the agent
   downloads `reflexion-edge-<version>-x86_64-unknown-linux-gnu.tar.gz`
   from the release base (the project's GitHub Releases by
   default; `releaseBase` in the instruction or
   `REFLEXION_RELEASE_BASE` on the device overrides it) and
   refuses the tarball unless it matches the backend-pinned hash.
   Whoever controls the download source cannot substitute a
   binary without also controlling the backend.
2. A target that is not newer than the running version is
   refused (add `"force": true` for a deliberate downgrade). The
   staged binary must run and report the target version before
   it can become `current`; the swap itself is a symlink rename.
3. The launcher starts the new agent and health-gates it: it
   must reconnect and answer the backend's poll within the
   health window (`edge_upgrade_health_secs`, default 300s). A
   crash on startup or a reconnect timeout restores `previous`
   and restarts it — no operator action, no stranded device.
4. Every attempt and outcome — accepted, refused (checksum,
   downgrade), failed, rolled back, committed — is recorded in
   `upgrade.json`, shown on the local UI's Home page, and
   reported to the backend in the statistics reply (visible as
   the device document's `upgrade` field).

Upgrade order across a fleet follows the compatibility window in
[compatibility.md](compatibility.md): same minor line freely, one
minor apart during a migration (backend first, then agents),
never more. No live device upgrade has run yet; the first one,
and a forced-rollback drill, belong to Phase 6 validation.

### 5.5 Backing up and restoring the SQLite store

This section is for the embedded SQLite form. (The PostgreSQL
form uses PostgreSQL's own backup tooling; the secrets scope
below applies to both.)

**Scope.** A backup is the database **plus the token
secrets**. On the generated-secrets route that is
`reflexion-secrets.json` next to the database file (mode
0600 — see section 1.1): restore the database without it and
the backend generates fresh secrets, so every outstanding
user session and unused device registration token stops
verifying. On the Ansible/environment route the secrets live
in the mode-0600 EnvironmentFile (or your vault) instead —
back that up with the same care. The database itself holds
device tokens and password hashes, so treat the whole backup
set as secret material: a mode-0700 directory, checksums, and
the same handling as the secrets file.

**Online backup.** The database runs in WAL mode, so recent
commits may live in `reflexion.db-wal` beside the main file.
Never copy a live database with plain `cp`: the copy can miss
the WAL or catch a half-written page. Take a consistent copy
through SQLite itself while the backend keeps running:

```sh
DB=/var/lib/reflexion/reflexion.db
BACKUP=/var/backups/reflexion/reflexion-$(date +%Y%m%d%H%M%S).db
install -d -m 0700 "$(dirname "$BACKUP")"
sqlite3 "$DB" ".timeout 30000" "VACUUM INTO '$BACKUP';"
chmod 600 "$BACKUP"
sqlite3 "$BACKUP" "PRAGMA integrity_check;"   # must print: ok
cp -p /var/lib/reflexion/reflexion-secrets.json "$(dirname "$BACKUP")/"
sha256sum "$BACKUP" > "$BACKUP.sha256"
```

`VACUUM INTO` writes a transactionally consistent snapshot
(WAL contents included) without stopping the backend; the
destination must not already exist. The `sqlite3` CLI is
installed by the management Ansible on the SQLite branch;
on a manual install, install your distribution's `sqlite3`
package. Run the backup as the service user (or root) so the
owner-only database and secrets files are readable, and keep
the backup directory's permissions at 0700.

**Integrity check.** `PRAGMA integrity_check;` on the backup
(as above) and periodically on the live database:

```sh
sqlite3 "$DB" ".timeout 30000" "PRAGMA integrity_check;"
sqlite3 "$DB" ".timeout 30000" "PRAGMA foreign_key_check;"
```

The first must print exactly `ok`; the second must print
nothing. Anything else means the file is damaged — restore
from the newest backup that passes, and keep the damaged
file for diagnosis instead of overwriting it.

**Restore drill.** Practise this before you need it; the
steps are the same for a real restore:

1. Verify the backup first: `sha256sum -c`, then
   `PRAGMA integrity_check;` on the backup file.
2. Stop the backend (`systemctl stop reflexion-backend`).
   Nothing may hold the database open during the swap.
3. Move the current database **and its side files** aside,
   do not delete them yet:
   `mv reflexion.db reflexion.db.pre-restore` and likewise
   for `reflexion.db-wal` / `reflexion.db-shm` when present.
   A leftover `-wal` from the old database must never be
   paired with the restored file — and after a crash, never
   delete a `-wal` before opening the database, or committed
   transactions in it are lost.
4. Install the backup as the database with the service
   user's ownership and mode 0600, and restore
   `reflexion-secrets.json` beside it at mode 0600 (a wider
   mode refuses startup by design). On the
   Ansible/environment route, confirm the EnvironmentFile
   still carries the secrets that match the backup's era.
5. Start the backend and verify: it binds, an operator login
   succeeds, the device list loads, and a connected device
   reports statistics again. Only then delete the
   `.pre-restore` files.

Restoring an older backup also restores older device tokens
and configuration versions: devices registered after the
backup must register again, and configuration applied after
it will be re-pushed from the restored state on the next
apply. That is the expected semantics of a point-in-time
restore, not corruption.

### 5.6 Rotating a device token

Each registered device holds a per-device token
(`identity.json` on the edge, mode 0600) that authenticates
its management channel. If that token may have been exposed
— pasted into a log, a screenshot, a support bundle — rotate
it from the device detail screen (**Rotate device token**,
then confirm) or through the API:

```sh
curl -X POST "$BACKEND/api/devices/$DEVICE_ID/rotate-token" \
  -H "Authorization: Bearer $TOKEN"
```

The answer (HTTP 202) carries rotation metadata only —
`status`, `rotationId`, `connected` — never a token value.
The new token is generated by the backend and delivered
only over the device's authenticated channel; device
documents no longer carry the token at all, and the generic
device update cannot set it.

Semantics, chosen so rotation never strands a device:

- **Connected device:** the agent receives the new token,
  persists it atomically, acknowledges, and reconnects with
  it. That reconnect completes the rotation; from then on
  the old token is refused. Once delivery is acknowledged,
  new connections presenting the old token are already
  refused.
- **Offline device:** the rotation stays `pending` and the
  old token keeps working until the device next connects,
  receives the rotation over that channel, and reconnects
  with the new token. Repeating the request while pending
  reuses the same rotation; it does not mint another token.
- **Delivery failure** (for example an agent too old to know
  the rotation verb) leaves the rotation pending and the
  old token working; delivery retries on the next
  connection. The device document's `tokenRotation` field
  shows the state and the last delivery error.

The overlap is the explicit price: **until the rotation
completes, a leaked old token remains usable.** For a
connected device that window is seconds. For an offline
device it lasts until it reconnects — if that is not
acceptable, unapprove or delete the device to cut the old
token off immediately, accepting that the device must then
be re-approved (and, after deletion, re-registered) before
it can return. If a device acknowledged a rotation but
never reconnected (its identity was lost in between), post
the rotation again while it is offline: the same pending
token is re-armed for delivery on its next connection.

### 5.7 LTE and WiFi interfaces (NetworkManager)

LTE and WiFi devices are kernel-owned: the agent grows no
modem tooling of its own. What happens depends on whether
the interface's management model carries a
`configuration`:

- **No configuration:** the interface is configured as a
  plain host interface (static addresses and link-up as
  host `ip` commands, DHCP acquired on the device
  itself). NetworkManager is not involved and need not be
  installed.
- **With a configuration** (WiFi band settings, or LTE
  APN/credentials): the interface is brought up through
  NetworkManager. WiFi becomes an access-point connection
  (band, channel, SSID, WPA/WPA2-PSK, hidden SSID); LTE
  becomes a GSM bearer connection (APN, user/password,
  SIM PIN, PPP authentication choice, route metric).
  Addressing rides the same connection (DHCP, static, or
  disabled per family) — the agent does not also program
  the device with `ip` commands.

Provision NetworkManager with the Edge Ansible opt-in
`edge_networkmanager=true`. The playbook installs it,
renders a drop-in so it does not invent connections for
the host's other interfaces (and leaves the designated
management interface unmanaged), and starts the unit. An
LTE/WiFi configuration applied to an edge without
NetworkManager fails naming the absence and that
variable; other configurations are unaffected.

Ownership rules: the agent only ever creates, recreates
or deletes its own connections, named
`reflexion-<dev_id>-wifi` / `reflexion-<dev_id>-gsm` and
recorded in the agent state directory
(`nm-connections.json`, mode 0600). A pre-existing
connection with one of those names that the agent did
not create refuses the apply instead of being adopted,
and a designated connection bound to the management
interface is refused outright. Disabling the
configuration in the model (both WiFi bands off, LTE
`enable: false`) or removing the interface retracts the
connection. The WiFi PSK, APN password and SIM PIN never
appear in plan text, notes or logs.

Two model fields are noted, not applied: the WiFi
`region` (the kernel regulatory domain is host-global,
not per-connection — set it on the host) and
`operationMode` (expressed as the band only; the PHY
generation within the band is the driver's choice).
