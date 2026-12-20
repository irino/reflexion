<!-- SPDX-License-Identifier: Apache-2.0 -->

# Multilink dump-reconcile re-inject (design)

Status: implemented in patch 159 (maintainer decision
2026-12-21, option (i) dump-reconcile, from the F19 audit
item (a), high severity). Live re-validation is pending:
the multilink traffic legs (runbook P6-08b/c, P6-09b/c)
plus a VPP-restart-under-running-agent leg are the
tranche-19 candidate. No pass is claimed here; ML-01 /
ED-02b stay open on their traffic legs.

## Problem

Multilink convergence diffed the desired plan against
persisted recorded state (links, policies, attachments,
label registry, policy IDs, ACL indexes). After a VPP
restart under a running agent the fwabf plugin is empty,
but the record still claims every link and policy, so
convergence issued no transport calls and reported
success with nothing programmed — steering silently
absent until the configuration happened to move.

## Decision

Option (i) dump-reconcile, the shape LAN-NAT (converged
from the plugin's own dumps) and application
identification (recorded classify tables verified
against `classify_table_ids`, wholesale rebuild on
absence) already use. Options (ii) connection-generation
invalidation across transports and (iii) documented
limitation were not taken.

## What the dumps prove

- The policy dump (both families) enumerates exactly
  the plugin's programmed policy ID set.
- The label dump (both families) enumerates every label
  with counters or links in that family, with the
  interface indexes its links sit on. A label referenced
  only by policy groups may be absent until it has
  counters, and a counters-only row (empty interface
  list) survives its last link's deletion, so only
  recorded links create label expectations and
  interface-less rows prove nothing.
- Attachments, ACL indexes, group contents and quality
  overrides are not in either dump; policy presence is
  their proxy. A VPP restart drops all of them together
  with the policy itself, which the dump does show. A
  hypothetical partial loss that kept the policy but
  dropped only its attachments is not detectable from
  the dumps and remains a stated limitation.
- The binary-API label dump caps each label's interface
  list at 16 entries (the plugin's fixed array). At the
  cap the check degrades to label presence rather than
  false-positive a full re-inject on every apply.

## Mechanism

Before diffing, when recorded links or policies exist,
convergence dumps policies and labels in both families
and compares:

- recorded policy IDs must equal the dumped set
  (missing and unrecorded policies are both mismatch);
- every recorded link's labels must appear in the
  matching family's label dump on the recorded
  interface (resolved through the interface dump; a
  recorded interface absent from the dataplane is a
  mismatch), with no unknown label/interface pairs and
  no extra interfaces for a recorded label.

On mismatch, with a named log line
(`reflexion-agent: multilink recorded state does not
match the fwabf plugin dump (<reasons>); invalidating
the recorded state and re-injecting in full (VPP restart
under a running agent?)`):

1. Policies the dump shows present are deleted
   (deleting a policy drops its attachments in the
   plugin, so no detach pass runs against a possibly
   wrong recorded attach set).
2. Recorded links the dump still shows are deleted
   explicitly, so a link the desired state dropped does
   not survive and keep steering. Links the dump does
   not show are already gone and are not deleted
   (deleting one errors); an unlabelled recorded link
   cannot be shown either way, so its delete is
   attempted and a failure is logged by name without
   failing the recovery.
3. The recorded links, policies, attachments and
   ACL/policy index maps are invalidated. Kept:
   - label allocations — IDs stay stable across the
     re-inject, so a surviving plugin object's label
     references still name the same labels; reference
     counts are zeroed and rebuilt by the re-inject,
     and labels it does not re-acquire are pruned on
     success (a failed converge rolls the whole record
     back to the pre-apply snapshot, allocations
     included);
   - `next_policy_id` — the monotonic counter is never
     rewound, so a re-injected policy can never collide
     with a survivor;
   - the interface inventory and registered names
     (agent records, not plugin state).
4. Recorded ACLs are deliberately not deleted: after a
   VPP restart a recorded ACL index may have been
   reallocated to an unrelated ACL earlier in the same
   apply, and deleting it would break that feature. A
   surviving multilink ACL is orphaned (memory only,
   unattached once its policy is deleted); the
   re-inject creates fresh ACLs and records their
   indexes.

The ordinary convergence steps then re-inject the
desired state in full (links, ACLs, policies under fresh
policy IDs, attachments, quality overrides). When the
dump matches the record, the pre-check issues no
mutating call and convergence is the previous diff —
idempotent applies stay no-ops. Nothing recorded means
no pre-check dumps at all, preserving the F6 rule that a
device without multilink never touches the plugin.

## Same-shape audit (patch 159)

Recorded-state convergence elsewhere, re-audited for
"record says applied, daemon forgot, apply reports
success":

- Already safe: LAN-NAT (dump-converged), application
  identification (table/binding/mark readback), QoS
  (re-asserted every apply), ACL tag→index record
  (stale-index `-6` recreates), kernel multilink
  steering (reconciles against live `ip rule` state
  every cycle), zebra-rs document (re-applied with
  readback on every full apply), FRR/host files/
  `vpp_cli`/IKEv2/VRRP plan lines (re-asserted on full
  sync, per the F19 audit).
- Fixed here: the multilink quality monitor fed values
  only on hysteresis crossing, so a VPP restart reset
  the plugin's quality to perfect while the tracker
  believed its feed stood. Values are now re-fed
  unconditionally every 60 probe ticks
  (`REFEED_TICKS`), bounding the stale window to a
  minute.
- Recorded, not fixed (severity and healing path):
  - cradle steering loop (medium-low): the loop
    re-applies the merged zebra-rs document only when
    selections move, so a zebra-rs restart loses the
    steering routes until the next selection change or
    full sync (a full sync re-applies the merged
    document with readback and heals it). A periodic
    readback/re-apply in the loop is the candidate fix;
    it needs its own cadence decision because a
    document apply is heavier than a quality feed.
  - delta-apply host lines, NetworkManager recorded
    connections, swanctl load-on-content-change: the
    F19 audit items (b) medium-low and (c) low,
    unchanged; each heals on the next full sync /
    configuration change.
  - application install-skip (low): a recorded
    installed application whose container was deleted
    externally is skipped on re-install; the start path
    inspects the container and surfaces the failure by
    name. This is a job verb, not convergence.

## Verification

Fake-transport tests with plugin dump semantics
(policy/link add/delete maintain the dump rows;
`simulate_vpp_restart` empties them): empty plugin after
restart re-injects in full with stable label IDs, fresh
policy ID, rebuilt reference counts, and a no-op apply
after; matching dump is idempotent (dumps only, no
mutating calls); partial loss both ways (policy without
link, link without policy) tears down the survivor and
re-injects; unrecorded plugin policies are removed;
retraction after restart succeeds with no deletes of
absent objects and all label allocations pruned;
labels the re-injected state drops are pruned and their
IDs reused first. Monitor test: steady values re-feed
after `REFEED_TICKS`. Live proof (VPP restart under a
running agent, apply without agent restart, traffic and
counters, re-apply idempotent) is tranche-19 work with
the P6-08b/c multilink legs; not claimed here.
