# reflexion edge -- Ansible

Sets up a reflexion edge host on **Ubuntu 26.04 (resolute)** running
in a **VM**. Three pieces, in boot order:

1. **VPP** from the FD.io packagecloud repository, with linux-cp for
   the FRR -> kernel FIB -> VPP FIB route sync.
2. **FRR** from the Ubuntu 26.04 archive (10.5.x), with the daemons
   the original flexiEdge runs: `zebra`, `bgpd`, `ospfd`, `staticd`,
   and one integrated `/etc/frr/frr.conf`.
3. **reflexion-agent** as a systemd unit ordered after VPP and FRR.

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

## DPDK variants

`dpdk_mode` selects how the rendered `/etc/vpp/startup.conf` treats
PCI devices (the file is modelled on the original flexiEdge, whose
agent generated the dpdk section at router start):

- `no-pci` (default) -- `dpdk { no-pci }`. VPP grabs nothing;
  interfaces are tap / af_packet / virtio-user. This is the variant
  that also works in restricted VMs and containers.
- `vm-nic` -- the PCI addresses in `vpp_pci_devices` are bound to
  `vfio-pci` (driver_override) and whitelisted as `dev` entries.
  With `vpp_vfio_noiommu: true` (default) vfio runs in noiommu
  mode, for VMs without a vIOMMU.

Hugepages default to the original flexiEdge's 1024 x 2MB
(`vpp_nr_hugepages`).

## Usage

```sh
cargo build --release            # in agent/, produces the agent binary
ansible-playbook -i inventory setup.yml
ansible-playbook -i inventory setup.yml -e dpdk_mode=vm-nic \
    -e '{"vpp_pci_devices": ["0000:00:05.0"]}'
ansible-playbook -i inventory teardown.yml
```

The agent service is enabled but expects a prior
`reflexion-agent register` (its state lives in
`/var/lib/reflexion-agent`). Re-applying the saved plan after a VPP
restart is the agent's own job (VPP API socket watchdog, part of the
applier work); systemd only guarantees the boot order
vpp -> frr -> agent.

## Not yet verified

Written against the packaged file layouts of VPP 27.02 (master) and
FRR 10.5; a full run on a real Ubuntu 26.04 VM is Phase 6 work, as
is the VPP CLI syntax check of the agent's generated plans.
