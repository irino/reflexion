# Phase 1b spike: API client generation approaches

Date: 2026-11-29. Input: the golden master
(`../reference/golden-master.yaml`, OpenAPI 3.0.1, 100 paths /
155 operations / 171 schemas), converted to JSON for the generators.
Toolchain: cargo 1.99.1, progenitor 0.17.0, typify 0.6.2, on the Muse
VM (~1.5 cores, ~6 GB RAM). Spike crates: `spike-progenitor/`,
`spike-typify/` in this directory.

## Recommendation

**Adopt (c), fully hand-written types + hand-written transport** —
the approach the Dioxus frontend already uses. Both generators fail
on the golden master as published; making either work requires
maintaining a sanitized fork of the spec, which defeats the purpose
of a contract of record. Details and evidence below.

## (a) progenitor 0.17.0 — full generated client

**Full golden master: generation fails.** Blockers, in the order
encountered (each fix applied only to the spike copy of the spec):

1. `generation error: path /version is missing operation ID` —
   `GET /version`, inherited from upstream, has no `operationId`.
   Progenitor refuses the whole document over one missing ID.
2. After adding it: `type error in AppIdentification, the Rust name
   'id' is used by more than one property` — the schema carries both
   `_id` and `id`, which sanitize to the same Rust field name.
3. After deleting the duplicate property: `type error: unexpected
   value type` — YAML-contaminated enums whose values do not match
   the declared `type: string`:
   - `DeviceResponseStatus`: enum `["timeout", null]`
   - `PeerCryptoAlg`: enum containing `null`
   - `Interface.dhcp`, `Interface.internetAccess`,
     `DeviceSyncStatus.autoSync`: string enums containing the
     booleans `true`/`false`
   - an inline parameter schema on
     `DELETE /devices/{id}/dhcp/{dhcpId}/delete` with
     `type: string, enum: [true, false]`
   (9 repairs in total.)
4. After all enum repairs: **proc-macro panic**,
   `assertion failed: response_types.len() <= 1` in progenitor-impl.
   The panic persists after deleting all 149 `default` responses, and
   no operation has two distinct 2xx body types. Path bisection to
   isolate the trigger exceeded 20 minutes (successful subsets take
   minutes to compile), so the exact trigger operation is unisolated;
   generation from the full document was never achieved.

**Reduced excerpt** (5 paths — `/users/login`, `/users/register`,
`/users/verify-account`, `/public/config`, `GET /devices` — and 32
schemas, after surgeries 1–3 above): generates and compiles.

- Size: **29,615 lines** of expanded code for 5 operations.
- Dependency weight: **258 locked packages**, 2.5 GB `target/` during
  the spike, ~9 minutes for the first full `cargo check` on this VM.
  Progenitor 0.17 generates against **reqwest 0.13**, so a consumer
  is pinned to progenitor's reqwest line (the frontend uses 0.12;
  both ended up in the same tree).
- Header JWT: **OK.** `progenitor_client::ResponseValue::headers()`
  exposes the response `HeaderMap`, so `Refresh-JWT` is reachable.
- Empty bodies: **not OK.** `ResponseValue::from_response`
  unconditionally runs `serde_json::from_slice` on the body. The
  golden master's measured behaviour — "successful DELETE responses
  may have an empty body even where a schema is declared" — would
  surface as `Error::InvalidResponsePayload`.
- Free-form objects (`type: object`, no properties) become
  `serde_json::Map<String, Value>`; workable, no advantage over
  hand-written code.

## (b) typify 0.6.2 — generated types + hand-written transport

- **Typify does not read OpenAPI.** Feeding it the golden master
  directly makes `import_types!` treat the document as a JSON Schema
  and **silently generate zero types** (the crate compiles; the
  module is empty). The realistic workflow is a pre-processing step:
  extract `components/schemas` into a JSON Schema document and
  rewrite every `#/components/schemas/X` ref to `#/$defs/X`.
- **Full 171 schemas: fails.** First `error: unexpected value type`
  (the same contaminated enums as (a)); after repairing them,
  typify-impl **panics** (`assertion failed: matches!(ref_schema,
  Schema::Object …)` while resolving a `$ref`; the composition-heavy
  schemas — `WifiConfiguration`'s `oneOf`, `MLClassification`'s
  `anyOf`, the `allOf` Wi-Fi bands — are the suspects). Bisection
  also showed `AppIdentification` generating a duplicate `id` field
  (E0124): the same `_id`/`id` collision as (a).
- **Needed subset: compiles, but the output is a poor fit.** The
  transitive closure of the six types this crate needs is already
  34 schemas (Device alone drags in 28), expanding to **32,045
  lines**. Semantic mismatches against measured backend behaviour:
  - Pattern-constrained strings become validated newtypes
    (`RegisterRequestCountry`, `RegisterRequestCompanySize`,
    `RegisterRequestNumSites`, `RegisterRequestServiceType`) that
    must be built through fallible, `regress`-backed validation —
    an extra runtime dependency, and the client starts rejecting
    values the backend is the authority on (the spec's own
    constraints are mutually inconsistent: `companySize`'s pattern
    allows at most 10 chars while its `maxLength` says 15).
  - `Device.id` becomes `Option<DeviceId>`, a newtype with
    24-char length validation; a payload violating it fails to
    parse at all. The frontend's measured model uses a plain
    `String` renamed from `_id`.
  - `Device`'s arrays (`interfaces`, `dhcp`, `staticroutes`,
    `coords`, …) become required `Vec` fields although the schema
    declares no `required` list and real list responses are sparse.
  - No transport is generated: Refresh-JWT capture, the
    empty-Refresh-JWT rule, empty-body tolerance and error decoding
    are all still hand-written, so (b) saves only the type
      definitions — the part that already works.
- Dependency weight: 32 locked packages for the types-only spike
  crate (typify is proc-macro only; generated code needs `serde`,
  `serde_json` and `regress` at runtime).

## (c) Fully hand-written types (the frontend's current approach)

- The frontend's `models.rs`/`api.rs` were verified against the real
  official v6.3.37 and aikonlee v6.5.1 backends on 2026-11-28/29:
  tolerant `Option` fields with `#[serde(default)]`, `_id` renamed to
  `id`, `captcha` omitted when unset, member keys flattened with
  double underscores, and so on. Those field decisions are reused
  verbatim in the new crate.
- Size for this crate's scope: ~110 lines of type definitions,
  ~35 lines of error type, ~150 lines of transport — versus ~30k
  generated lines for the same surface from either generator.
- Every golden-master quirk is handled explicitly and testably:
  JWT in the `Refresh-JWT` header (including "ignore empty values"
  and adopting rotated tokens on later responses), empty 2xx bodies
  treated as `null`, `{"error": …}` bodies decoded into the error
  type, `APIKEY` header support.
- Dependency weight: `serde`, `serde_json`, `reqwest` 0.12 (the line
  the frontend already builds); dev-dependencies add only `tokio`
  for the mock-server tests.
- Cost: types are maintained by hand as the golden master evolves.
  Mitigations: each type's doc comment names its golden-master
  schema, and unit tests pin the exact wire shapes (field names,
  optional-field omission) so spec drift shows up as test failures.

## Side-by-side

| | (a) progenitor | (b) typify + hand transport | (c) hand-written |
|---|---|---|---|
| Full golden master | **fails** (3 errors + macro panic) | **fails** (error + macro panic) | n/a (no generation) |
| Needs spec pre-processing | yes: operationId, property deletion, 9 enum repairs — and still panics | yes: extraction, `$ref` rewriting, 8 enum repairs | no |
| Code size for this crate's scope | 29,615 lines (5 ops, excerpt only) | 32,045 lines (34 schemas) | ~300 lines |
| Locked packages | 258 | 32 (+ hand transport deps) | 132 (incl. tokio dev-deps; runtime tree is the reqwest 0.12 line the frontend already builds) |
| Refresh-JWT header | reachable via `ResponseValue::headers()` | hand-written | hand-written |
| Empty 2xx body with declared schema | **breaks** (`InvalidResponsePayload`) | hand-written (tolerated) | tolerated |
| Free-form objects | `serde_json::Map` | `serde_json::Map` | `serde_json::Value` where modelled |
| Pattern/length constraints | validated newtypes (regress) | validated newtypes (regress) | plain `String` (backend is the authority) |
| Build time on this VM | ~9 min first check (full tree) | ~2 min | seconds |

## When to revisit generation

If the golden master itself is cleaned up, generation becomes
viable again. The three highest-value cleanups, in order:

1. Remove the duplicate `id` property from `AppIdentification`
   (keep `_id`), which breaks both generators.
2. Fix the YAML-contaminated enums (`DeviceResponseStatus`,
   `PeerCryptoAlg`, `Interface.dhcp`, `Interface.internetAccess`,
   `DeviceSyncStatus.autoSync`, and the inline `dhcpId/delete`
   parameter) so every enum value matches its declared type.
3. Add the missing `operationId` to `GET /version`.

The progenitor `response_types.len() <= 1` panic would still need
isolating afterwards; it was not reproduced on the 5-path excerpt.
