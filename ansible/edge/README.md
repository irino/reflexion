# reflexion edge -- Ansible

Sets up a reflexion edge host on **Ubuntu 26.04 (resolute)**,
by default in a **VM**; baremetal is an explicit opt-in
(`edge_target: baremetal`, see "Baremetal" below). Three
pieces, in boot order:

1. **VPP** from the FD.io packagecloud repository, with linux-cp for
   the FRR -> kernel FIB -> VPP FIB route sync. The rendered
   `startup.conf` enables linux-cp address sync
   (`linux-cp { lcp-sync }`, finding F21) on every VPP plane, so the
   `vpp<N>` taps carry the VPP interfaces' addresses and routing
   nexthops resolve; the agent also re-asserts `lcp lcp-sync on` at
   the head of every apply/full sync, healing a VPP started without
   that configuration.
2. **The routing control plane**, selectable with
   `edge_control_plane` (see below): FRR by default, or zebra-rs.
   The dataplane (VPP + linux-cp) is identical either way.
3. **reflexion-agent** as a systemd unit ordered after VPP and the
   control plane's daemon. The binary is installed into the
   self-upgrade layout (`/usr/local/lib/reflexion-agent/versions/
   <version>/` with `current`/`previous` symlinks;
   `reflexion_agent_version` must match the binary and is
   verified) and systemd starts it through the upgrade launcher
   (`/usr/local/bin/reflexion-agent-launcher`, a copy upgrades
   never replace) which health-gates a swapped-in version on its
   backend reconnect and rolls back on crash or timeout (OP-09;
   user guide section 5.4). Re-running the playbook re-pins
   `current`/`previous` to `reflexion_agent_version`.
4. **reflexion-agent-ui**, the agent's local web UI (home,
   system checker, interfaces, registration, log viewing and
   download, service restarts and clear/reset — the counterpart
   of the original flexiEdge's :8080 setup UI), as its own unit
   so it also runs before registration. Controlled by
   `edge_agent_ui` (default true), `edge_agent_ui_port` and
   `edge_agent_ui_password`; with no password set the UI binds
   the loopback interface only and needs no login, with one it
   serves a form login (user `admin`, session cookie). With
   `edge_agent_ui_https_cert` and `edge_agent_ui_https_cert_key`
   both set to a PEM pair the UI serves HTTPS on the same port
   instead of plain HTTP (AG-04; a one-sided pair fails
   startup).
5. **Application runtimes** (AG-06), both opt-in and off by
   default: `edge_docker` installs docker.io, the runtime the
   agent drives (through the `docker` CLI) for the remotevpn
   application and general container add-ons;
   `edge_ntop` installs the ntop package set (`pfring-dkms`,
   `nprobe`, `ntopng`, `n2disk`, `cento`) from ntop's own apt
   repository — keyring file plus deb822 sources, not the
   original's apt-key flow — for the host-resident
   monitorntop application, and leaves the ntopng service
   stopped and disabled because the agent owns its
   lifecycle. The agent never installs packages at runtime:
   a backend application job for an absent runtime fails
   with an explicit error. `edge_remotevpn_image` overrides
   the container image the remotevpn application runs.
6. **strongSwan** (ED-10), opt-in via `edge_strongswan`:
   the IKE daemon for IKEv2 tunnels on the kernel and
   cradle data planes. The playbook installs the Ubuntu
   packages (`strongswan-swanctl`, `charon-systemd` —
   `strongswan-charon` Conflicts with `charon-systemd`
   on Ubuntu 26.04 and must not be added, finding F38),
   prepares `/etc/swanctl/conf.d` and
   `/etc/swanctl/x509`, and starts the `strongswan` unit;
   the agent renders the connections and certificates
   there as plan host files and loads them with
   `swanctl --load-all`. Without it, a kernel-family
   IKEv2 tunnel fails at apply time naming swanctl.
7. **NetworkManager** (AG-11), opt-in via
   `edge_networkmanager`: the bring-up channel for
   kernel-owned LTE/WiFi interfaces whose management
   model carries a configuration (AP-mode WiFi, GSM
   bearer). The playbook installs `network-manager`,
   renders `/etc/NetworkManager/conf.d/reflexion.conf`
   (`no-auto-default=*`, and the designated management
   interface unmanaged), and starts the `NetworkManager`
   unit; the agent converges only its own
   `reflexion-…` connections through `nmcli` and refuses
   one bound to the management interface. Interfaces
   without a configuration never invoke `nmcli`, so an
   edge with no LTE/WiFi needs nothing here; an LTE/WiFi
   configuration applied without it fails naming the
   absence and this variable.

## VPP version: pinned daily

The FD.io stable repositories (release / 2610 / 2606) publish no
resolute build; only the `master` repository does. The playbook
therefore installs from `fdio/master` and **pins the exact daily
snapshot** in `group_vars/all.yml` (`vpp_version`, currently the
2026-12-02 daily, `27.02-rc0~975-g84d995637`) via an apt preferences
pin and a dpkg hold. Apt will not drift it. To move, edit
`vpp_version` and re-run. When VPP 27.02 ships, switch `fdio_repo`
to `2702` and drop the pin.

DPDK is the copy bundled with VPP (`vpp-plugin-dpdk`), not the
Ubuntu archive's DPDK, to avoid version-combination surprises.

The synchronous crypto engines ESP needs
(openssl/native/ipsecmb) ship in their own package,
`vpp-crypto-engines`, part of the pinned set
(`vpp_packages`). Without it only the async
`sw_scheduler` engine registers and every ESP packet
drops with "crypto engine error" while IKEv2
negotiation succeeds (F42, Phase 6 tranche 12). The
engines register by default at VPP start — no
startup.conf stanza, and no worker threads are
required for ESP correctness (`vpp_workers` is a
performance sizing choice). The playbook verifies a
synchronous engine registered after VPP starts, and
the agent refuses an ESP-carrying configuration by
name when none is.

## The reflexion VPP plugins

LAN NAT 1:1 and multilink are reflexion's own VPP plugins
(`reflexion_lannat_plugin.so`, `reflexion_fwabf_plugin.so`),
not distribution packages, and a plugin only loads into the
exact VPP build it was compiled against. They ship in the
edge tarball's `vpp-plugins/` directory with a
`manifest.json` recording that build and each plugin's
sha256 (built by `scripts/build-vpp-plugins.sh` against the
pinned VPP tree). On the VPP data planes the playbook
validates the manifest against `vpp_version` before
installing or restarting anything — a missing manifest, one
declaring the plugins skipped (a tarball packaged without a
pinned VPP tree), or a version mismatch fails the run with
the remedy named — then installs the plugins into
`/usr/lib/x86_64-linux-gnu/vpp_plugins/` (checksum-verified),
enables them in `startup.conf`, and verifies `show plugins`
lists them after the restart. Point
`reflexion_vpp_plugins_src` at the extracted tarball's
`vpp-plugins/` (the default derives it from
`reflexion_agent_src`'s location). Setting
`reflexion_vpp_plugins_required=false` deploys a VPP plane
knowingly without them: the agent then applies
configurations that do not use LAN NAT / multilink and
refuses ones that do, naming the missing plugin, before
programming anything. Teardown removes the plugin files.

## Control plane: FRR or zebra-rs

`edge_control_plane` in `group_vars/all.yml` (or `-e
edge_control_plane=zebrars`) selects the routing daemon:

- `frr` (default) -- **FRR** from the Ubuntu 26.04 archive
  (10.5.x), with the daemons the original flexiEdge runs:
  `zebra`, `bgpd`, `ospfd`, `staticd`, and one integrated
  `/etc/frr/frr.conf`. The agent configures it with vtysh text.
- `zebrars` -- **zebra-rs**, a single daemon installed pinned
  (`zebrars_version`, currently 26.12.4) from the project's own
  apt repository -- the flat, per-codename repository its
  install.sh sets up; there are no release `.deb` assets.
  When the pin has left the apt index the playbook falls back
  to the direct `.deb` under the same URI with SHA256
  verification, and holds the installed package (F63). The
  cradle eBPF engine (`cradle` data plane) comes from the same
  repository. The agent is started with `--plane zebrars` and
  configures it with zebra-rs's YAML (`vtyctl apply` form);
  routes still reach VPP through the kernel FIB and linux-cp,
  since zebra-rs installs routes with ordinary netlink.

Switching the plane on a live host is a re-run of the playbook
plus a re-sync: the agent detects the plane change in its
applied state and converges with a full apply.

## Data plane

`edge_dataplane` selects how packets are forwarded (the agent
is told via `--dataplane` in its unit):

- `vpp-dpdk` (default) — VPP with DPDK poll-mode drivers; the
  fastest on physical NICs, and the original-compatible base.
- `vpp-af-xdp` — VPP attached via AF_XDP; the kernel keeps
  owning the NICs. List the host interfaces in
  `edge_af_xdp_interfaces` (required non-empty, never the
  management interface, `lo` or `tailscale0`); they are
  created from a VPP startup exec file. The playbook
  refuses an empty/management-naming list, prepares each
  listed netdev (link up, no IP configuration) through
  the `reflexion-af-xdp` oneshot before VPP starts —
  boot included — and passes the list to the agent unit
  (`REFLEXION_AF_XDP_INTERFACES`) so the agent re-asserts
  link-up on every apply: Phase 6 tranche 3 (finding
  F18) left the host netdevs link-DOWN across a plane
  switch while every sync reported success. Switching
  plane away stops/disables the oneshot and removes the
  creation exec. Performance depends heavily on the
  driver's zero-copy support.
- `vpp-dpdk-afpacket-wan` — the ED-18a hybrid: LAN ports
  stay on DPDK (`vpp_pci_devices` lists LAN devices only,
  `dpdk_mode: vm-nic` required) and the WAN netdevs in
  `edge_af_packet_wan_interfaces` stay kernel-owned, with
  VPP attached through af-packet host interfaces created
  from a startup exec file (`qdisc-bypass-disable`,
  physical MAC, single queue), so WAN egress crosses the
  kernel transmit path where tc HTB can schedule it. The
  playbook refuses the management interface in the list, a
  device listed both as DPDK and af-packet WAN, an empty
  list, and `dpdk_mode: no-pci`; prepares each WAN netdev
  (MTU from `edge_af_packet_wan_mtu`, the same variable
  that sizes the VPP side; tso/gso/gro explicitly from
  `edge_af_packet_wan_offloads` — decision D4 keeps them
  enabled for performance, accepting GSO accounting
  distortion; link up; no IP configuration); and verifies
  after VPP starts that every af-packet interface exists
  with qdisc bypass disabled, failing loudly otherwise.
  The list is passed to the agent unit
  (`REFLEXION_AF_PACKET_WAN_INTERFACES`): the agent
  resolves WAN names through `af_packet_dump` (never by
  assumed spelling), re-asserts link-up on every listed
  netdev on every apply (F18), and pre-flights every
  apply against the list — unlisted type-WAN interfaces,
  listed netdevs absent/still admin-down/globally
  addressed, a missing
  af-packet interface, unproven qdisc-bypass-off, or `tc`
  not answering all refuse the apply by name before
  anything is programmed. A QoS policy bound to an
  af-packet WAN interface renders its HTB tree on the
  physical netdev and its scheduling rows are applied, not
  counted as dropped; removing the policy or switching
  plane away removes the tree, and VPP returning without
  the af-packet interfaces is the watchdog's named
  `af-packet-unverified` error state. Implemented
  (patches 101-105), not yet live-verified: live shaping,
  retraction/persistence and performance are Phase 6
  runbook P6-22 (ED-18a.3-a.5). Operator guide:
  `docs/user-guide.md` section 2.1.1. Design:
  `docs/edge/phase5/ed18-wan-af-packet-tc-design.md`.
- `kernel` — no VPP at all; the routing daemon's kernel FIB
  forwards. The agent renders the data plane as host commands:
  `ip` addressing, native VXLAN / GRE + xfrm tunnels, and
  nftables NAT and firewall rules. QoS and multilink have no
  kernel equivalent in the plan yet.
- `cradle` — cradle-rs, the eBPF (XDP + TC) engine zebra-rs
  spawns and supervises; requires `edge_control_plane:
  zebrars`. The playbook installs cradle-rs pinned from the zebra-rs apt repository;
  zebra-rs finds it at /usr/bin/cradle, and the agent enables
  it in the zebra-rs system config it applies.

Measured numbers and sources: `phase5-dataplane-performance.md`
in the design documents (docs/edge/phase5/).

## DPDK variants

`dpdk_mode` selects how the rendered `/etc/vpp/startup.conf` treats
PCI devices (the file is modelled on the original flexiEdge, whose
agent generated the dpdk section at router start):

- `no-pci` (default) -- `dpdk { no-pci }`. VPP grabs nothing;
  interfaces are tap / af_packet / virtio-user. This is the variant
  that also works in restricted VMs and containers.
- `vm-nic` -- the PCI addresses in `vpp_pci_devices` are bound to
  `vfio-pci` (driver_override) and whitelisted as `dev` entries
  (the name is historical; the same mechanism binds real NICs
  on baremetal). With `vpp_vfio_noiommu: true` (default) vfio
  runs in noiommu mode, for VMs without a vIOMMU; baremetal
  mode refuses that default (see below).

Binding is persistent across reboot: `/etc/modules-load.d/`
loads `vfio-pci` at boot, the `reflexion-vfio-bind` oneshot
(`/usr/local/sbin/reflexion-vfio-bind`, rendered with the device
list) binds the configured devices convergently -- devices an
earlier run bound but the configuration no longer lists return
to their kernel driver -- and a `vpp.service` drop-in makes VPP
`Require` that unit, so VPP starts only after binding and a
missing or refused device fails VPP with the device named in
the bind unit's journal instead of VPP coming up
interface-less. The bind script never binds the management
interface: a configured device that is `edge_mgmt_interface`
(required on baremetal, recommended on a VM) or that carries a
default route is refused by name. Changing `vpp_pci_devices`
and re-running re-binds and restarts VPP onto the new binding.
`teardown.yml` removes the unit, drop-in, module load and
script, then unbinds the NICs back to their kernel drivers.

Hugepages default to the original flexiEdge's 1024 x 2MB
(`vpp_nr_hugepages`), persisted via `/etc/sysctl.d/`.

## Usage

```sh
cargo build --release            # in edge/agent/, produces the agent binary
ansible-playbook -i inventory setup.yml
ansible-playbook -i inventory setup.yml -e dpdk_mode=vm-nic \
    -e '{"vpp_pci_devices": ["0000:00:05.0"]}'
ansible-playbook -i inventory teardown.yml
```

## Baremetal

`edge_target: baremetal` accepts a physical Ubuntu 26.04 host.
It requires `edge_mgmt_interface`, `edge_wan_interfaces` and
`edge_lan_interfaces` (kernel interface names), and runs
`tasks/target-checks.yml` before installing anything: the
management interface must exist, carry a global IPv4 address,
and appear in no WAN/LAN list, no `edge_af_xdp_interfaces`
or `edge_af_packet_wan_interfaces` (which on baremetal
must additionally be a subset of the designated WANs),
and no `vpp_pci_devices` entry (PCI addresses are resolved
through `/sys` to the kernel interface they currently are) —
the playbook refuses a configuration where VPP/DPDK would
seize the management interface. vfio noiommu mode is refused
unless `edge_baremetal_allow_unsafe_noiommu: true` accepts
unrestricted device DMA; the original's CPU/memory floor
(2 cores, 4 GiB) is asserted, and sizing, hugepage and IOMMU
expectations are warnings. `teardown.yml` with the same
`vpp_pci_devices` list unbinds the NICs back to their kernel
drivers. Hardware, NIC planning, installer flow, serial
console, first-boot verification and recovery are in the user
guide, section 2.3. No baremetal run has happened yet
(OP-08): the mode is supported by design, validation pending
the first real host.

The agent service is enabled but expects a prior
`reflexion-agent register` (its state lives in
`/var/lib/reflexion-agent`). Re-applying the saved plan after a VPP
restart is the agent's own job (VPP API socket watchdog, part of the
applier work); systemd only guarantees the boot order
vpp -> routing daemon -> agent.

## Verification status

First live run completed 2026-12-05 on the maintainer's
VirtualBox VM (Ubuntu 26.04): all tasks converged, with the
pinned VPP 27.02 daily and FRR 10.5 installed and running.
Two playbook bugs found by that run (the fdio signing key and
the agent unit template) were fixed as patches 15 and 16. The
VM was later moved to 4 vCPUs and is stable with VPP resident;
the backend and agent were also stood up on the same VM, and
device registration plus the apply smoke test ran there. Still
unverified: a live teardown run, any baremetal run (OP-08),
and the real-traffic checks (the rest of Phase 6). The application runtime sections
(edge_docker / edge_ntop, patch 56) have not had a live run
either; the ntop repository's 26.04 tree and signing key were
confirmed reachable, nothing more. The strongSwan section
(edge_strongswan, patch 63) had its first live run in
Phase 6 tranche 11 (2026-12-19): the original
three-package default was unresolvable on 26.04
(F38, fixed in patch 137); with the corrected
two-package set the playbook converged and charon
ran, but the IKEv2 negotiation leg itself failed on
F40 (also patch 137), so no live negotiation is
claimed yet.
