# Licensing

reflexion is a Rust reimplementation of flexiWAN-compatible
components. The project is **not** under a single license: each
component is licensed according to its provenance, following the
project policy of preferring permissive licensing (Apache-2.0)
wherever defensible, and copyleft only where derivation from
flexiWAN's code requires it.

Every first-party Rust source file carries a one-line SPDX
header (`SPDX-License-Identifier: ...`) matching its component's
license. Full license texts live in a `LICENSE` file in each
component directory. The root `LICENSE` file contains the
Apache License 2.0 text and covers the repository's top-level
files (including this document) and the Apache-2.0 components;
the AGPL-3.0-or-later components carry the AGPL text in their
own `LICENSE` files.

## Upstream license correction

flexiWAN upstream is **AGPL-3.0**, not GPL. This was verified
against the `LICENSE` files shipped with the aikonlee
fleximanage fork and with the flexiagent sources, both of which
contain the GNU Affero General Public License v3 text. Earlier
project notes that said "GPL" were wrong; the derivation
analysis below uses AGPL-3.0 throughout.

## Component table

| Component | Path | License | Basis |
|---|---|---|---|
| backend | `backend/` | Apache-2.0 | Independent implementation written against the Northbound API contract (the golden master in `reference/`); no flexiWAN code was copied or ported. |
| frontend | `frontend/` | Apache-2.0 | Original Dioxus UI written against the same API contract. |
| api-client | `api-client/` | Apache-2.0 | Client library whose models and endpoints are generated from the API contract; contains no ported flexiWAN code. Changed from AGPL-3.0-or-later on 2026-12-04 (see below). |
| agent | `edge/agent/` | AGPL-3.0-or-later | Contains direct Rust ports of flexiagent (AGPL) Python code: the FwMultilink label registry (`src/multilink.rs`), the multilink translator semantics (`src/edge.rs`), and the protocol / zlib+base64 compression interop ported from `fwagent.py` / `fwutils.py` (`src/protocol.rs`, `src/client.rs`). A derivative work of AGPL code, so AGPL applies. |
| cradle punt eBPF program | `edge/agent/ebpf/` | MIT OR GPL-2.0-or-later | Original eBPF program (findings F68/F74) punting multicast/ND/ARP/local traffic to the kernel stack ahead of cradle. The kernel license string is the GPL-compatible `Dual MIT/GPL`, which the eBPF helpers it uses require; the SPDX form is MIT OR GPL-2.0-or-later. It is a separate program loaded into the kernel, not linked into the agent; the agent code around it (`src/cradlepunt.rs`) stays AGPL-3.0-or-later with the rest of the agent. The committed object (`reflexion_punt.bpf.o`) is generated from the C source by `scripts/build-cradle-punt.sh` and carries the same license. |
| ml-core | `edge/ml-core/` | AGPL-3.0-or-later | The multilink selection semantics are derived from the flexiagent code. (The default quality-requirement values are engineering data taken from ITU-T G.1010, not from flexiWAN.) |
| vpp-plugin-multilink | `edge/vpp-plugin-multilink/` | AGPL-3.0-or-later | Links ml-core, so the combined work is AGPL. It also builds against VPP (Apache-2.0) via the vendored vpp-plugin crate; Apache-2.0 is compatible with this use and imposes no copyleft of its own. |
| vpp-plugin-lannat | `edge/vpp-plugin-lannat/` | AGPL-3.0-or-later | Original C plugin implementing the LAN NAT 1:1 semantics of the flexiagent (AGPL) translator, so AGPL applies, on the same terms as the other edge components. It builds against VPP (Apache-2.0) headers and links no flexiWAN code (the fork's VPP-side implementation is not public; only its agent-side call patterns were read). |
| Ansible playbooks | `ansible/` | Apache-2.0 | Original playbooks written for reflexion. |
| Documentation | `docs/`, `README.md` | Apache-2.0 | Original project documentation. |
| Vendored vpp-plugin | `vendor/vpp-plugin-0.3.0/` | Apache-2.0 (upstream) | Third-party crate (vpp-plugin-rs), vendored for the VPP 27.02 adaptation with one small local patch, documented in its `REFLEXION-PATCH.md`. Keeps its upstream license. |
| Vendored vpp-plugin-api-gen | `vendor/vpp-plugin-api-gen-0.2.1/` | Apache-2.0 (upstream) | Third-party crate, vendored with one small local patch, documented in its `REFLEXION-PATCH.md`. Keeps its upstream license. |
| Reference material | `reference/` | Original licenses retained (AGPL-3.0 for flexiWAN-derived material) | **Not relicensed and not part of the reflexion work.** Upstream flexiWAN OpenAPI specifications, the golden-master artifacts generated from them, fork-derived Ansible trees kept for comparison, and spike outputs. Retained for development reference only; per-item provenance and licenses are listed in `reference/README.md`. |

## The api-client license change

`api-client` was initially marked AGPL-3.0-or-later out of
caution. On review (2026-12-04) it contains no ported flexiWAN
code: it is a client library generated from the API contract
(the same contract the Apache-2.0 backend implements). It was
therefore moved to Apache-2.0, matching the project policy of
permissive licensing wherever defensible and keeping the
client library maximally reusable.

## Configured, not derived: zebra-rs and FRR

zebra-rs is AGPL and FRR is GPL, but reflexion contains none of
their code: the agent only *generates configuration* that those
daemons consume (zebra-rs YAML via `vtyctl apply`, FRR config
via vtysh). Generating configuration for a program is not
derivation from it and creates no linking or copying, so their
licenses impose nothing on reflexion. The same applies to the
VPP configuration the agent generates; VPP itself is
Apache-2.0 in any case.

## Flag: `reference/` is tracked in git

(Update 2026-12-04: `reference/README.md` now records the
provenance and license of each item in this tree, including
which items are unmodified upstream documents, which are
mechanically derived from them, and which are this project's
own Apache-2.0 material.)

The `reference/` tree (51 files) is committed to this
repository. It is third-party material — flexiWAN's OpenAPI
specifications and artifacts generated from them, plus
fork-derived Ansible kept for behavioural comparison — and
remains under its original license (AGPL-3.0). It is kept
because the golden master and the behavioural diffs recorded
against it are the specification basis for the Apache-2.0
backend and frontend. It must not be copied into first-party
components; if it is ever removed from the repository, the
backend/frontend derivation basis recorded above is unaffected
(the contract is also pinned in the project records).

## The golden-master question (decided 2026-12-06)

The golden master (`reference/golden-master.yaml`) was
mechanically generated from the aikonlee fork's OpenAPI
document, which is AGPL-3.0 material. This raised the question
of whether the backend and frontend would have to follow it
into AGPL. The maintainer's decision (2026-12-06) is that they
do not: the Rust code was re-created against the API contract
without referencing or copying the original source, and an API
contract and the factual interface data it carries are
specification, not copied expression. backend, frontend and
api-client therefore remain **Apache-2.0**, as recorded in the
component table above. This stance is final for the project
unless the maintainer revisits it explicitly.
