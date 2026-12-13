# Backend route audit (BE-07)

Mechanical, operation-by-operation proof that the Rust backend's
route set equals the golden master's operation set — the audit
BE-07 asked for, run on 2026-12-06 against the patch-29 tree.

## Method

The audit is a checked-in test, `backend/tests/route_audit.rs`,
not a one-off console exercise. It derives both sets mechanically
from the artifacts themselves:

- **Golden-master set** — every `(method, path)` pair under the
  `paths:` section of `reference/golden-master.yaml`, with the
  document's server prefix applied (its `servers` URL ends in
  `/api`, so spec path `/devices/{id}` is compared as
  `/api/devices/{id}`).
- **Backend set** — every `(method, path)` pair in the
  `.route(...)` chain of `backend/src/app.rs`. axum exposes no
  route-introspection API for a built `Router`, so the literal
  route table — the single place routes are declared — is parsed
  instead. The parser understands this file's idioms: bare
  `get(handler)` / `post(handler)` method routers, chained
  `.get(..).put(..).delete(..)` forms, and
  `axum::routing::{put,delete}(..)` forms; a route call that
  declares no method the parser understands fails the audit
  loudly rather than passing silently.

Path parameters are normalized (`{id}`, `{tunnelId}`,
`{machine_id}`, … all become `{}`) because the two artifacts
name them independently; positions must match. The comparison is
per `(method, path)`, so a path served with different method
coverage than the spec counts as a delta.

Re-run it at any time with:

```sh
cd backend && cargo test --test route_audit
```

The test also pins the golden master's totals, so editing the
spec without revisiting this document fails the suite.

## Result (2026-12-06)

| Set | Operations | Paths |
|---|---|---|
| Golden master | 155 | 100 |
| Rust backend | 158 | 103 (103 `.route()` calls) |

**Golden-master operations with no backend route: none.** All
155 spec operations are served, with matching method coverage.

**Backend operations outside the golden master: three**, all
deliberate (see below). The BE-07 entry's earlier estimate of
"four non-golden routes" resolves, under mechanical counting, to
the two agent-facing operations; the third is the
reflexion-native device-token rotation added by patch 94
(Phase 6 finding F10), which has no fork equivalent.

## Delta table

| Operation | Direction | Disposition |
|---|---|---|
| *(none)* | in the golden master, not served | — |
| `POST /api/connect/register` | served, not in the golden master | **Deliberate extra — kept.** Device registration (Phase 4): the agent presents its organization token here and receives its device identity. The golden master derives from the fork's user-facing fleximanage OpenAPI; the connect surface is agent-facing and was never part of it. The endpoint's behaviour was source- and live-verified in Phase 4 (see the resolved appendix of `docs/open-items.md`). |
| `GET /{machine_id}` | served, not in the golden master | **Deliberate extra — kept.** The device WebSocket channel the agent connects to after registration. Agent-facing for the same reason as above; declared outside `/api` because the channel URL is issued per device at registration time. |
| `POST /api/devices/{id}/rotate-token` | served, not in the golden master | **Deliberate extra — kept.** Device-token rotation (patch 94, Phase 6 finding F10): the fork has no rotation path at all, so a leaked device token stayed valid until the device was deleted. The response carries rotation metadata only; the new token travels over the device channel. |

All three extras are allowlisted in the audit test
(`DELIBERATE_EXTRAS`). Serving any further operation outside
the golden master fails the test until the extra is documented
here and added to that list; losing any golden-master operation
fails it immediately.

## What this does not prove

Set equality is about the route table: that every specified
operation exists, under the specified method, and nothing
unspecified is served beyond the three extras above. Response
shapes and per-operation behaviour are covered separately — by
the contract tests (`backend/tests/contract.rs`), the agent
end-to-end test (`backend/tests/agent_e2e.rs`), and the
client-visible comparison in `docs/api-client-coverage.md`
(whose recorded golden-master vs backend divergences were
backend behaviour items, closed under BE-04 or recorded there —
none of them was a missing route).
