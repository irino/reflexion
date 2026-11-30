# reflexion-api-client

A Rust client for the flexiWAN-compatible Northbound API, following
the reflexion **golden master** (`reference/golden-master.yaml` in
the reflexion repository: OpenAPI 3.0, 100 paths / 155 operations /
171 schemas, derived from aikonlee/fleximanage v6.5.1 and corrected
against the measured behaviour of the official v6.3.37 and aikonlee
v6.5.1 backends).

## Scope

Phase 1b covers the authentication surface and one authenticated
read:

| Method | Endpoint | Notes |
|---|---|---|
| `Client::login` | `POST /api/users/login` | Stores the JWT from the `Refresh-JWT` response header; the body is `{name, status}` |
| `Client::register` | `POST /api/users/register` | Answers 200 with an empty body |
| `Client::verify_account` | `POST /api/users/verify-account` | Posts the `{id, token}` pair from the verification e-mail |
| `Client::public_config` | `GET /api/public/config` | Captcha policy (`captchaSiteKey` / `captchaEnforced`); the official backend has no such endpoint |
| `Client::list_devices` | `GET /api/devices` | Authenticated read; sends `Authorization: Bearer <jwt>` |

The client also supports an optional API key, sent as the `APIKEY`
header (`Client::set_api_key`). Note the golden master's measured
behaviour: an API key alone does not authenticate user endpoints
(401, same as unauthenticated); the JWT is the user credential.

Errors surface as `ApiError::Http { status, message }`, where
`message` is the backend's own error text (the `error` field of the
JSON error body), plus `Transport`, `Decode`, and `MissingToken`
(login answered 200 but sent no `Refresh-JWT` header) variants.

## Hand-written vs generated: the boundary

**Everything in this crate is hand-written. There is no generated
code and no regeneration step.**

This is a deliberate, evidence-based decision. The Phase 1b spike
(see `../reference/api-client-spike/FINDINGS.md`) evaluated the two standard
generation approaches against the golden master:

- **progenitor** (full client) fails to generate from the spec as
  published: a missing `operationId` on `GET /version`, a `_id`/`id`
  property collision in `AppIdentification`, nine YAML-contaminated
  enums whose values do not match their declared type, and finally
  a proc-macro panic (`response_types.len() <= 1`). On a sanitized
  5-path excerpt it generates ~29,600 lines and pins the consumer
  to reqwest 0.13; its `ResponseValue::from_response` also rejects
  the empty 2xx bodies this API returns where a schema is declared.
- **typify** (types only) does not read OpenAPI at all (it silently
  generates zero types from the document); after extraction and
  `$ref` rewriting it panics on the full schema set, and for the
  34-schema subset that compiles it produces ~32,000 lines whose
  shapes mismatch measured backend behaviour (length-validated
  `DeviceId` newtypes, pattern-validated `RegisterRequest` string
  wrappers backed by `regress`, required `Vec` fields for arrays
  that real responses omit).

The hand-written models in `src/models.rs` instead reuse the field
decisions of the Dioxus reference frontend
(`../frontend/src/models.rs`), which was verified against both real
backends: tolerant `Option` fields, `_id` renamed to `id`, `captcha`
omitted when unset, plain `String`s where the backend is the
validation authority. Each type's doc comment names the golden
master schema it mirrors, and unit tests pin the exact wire shapes
so spec drift surfaces as test failures.

If the golden master is cleaned up later (the spike findings list
the three highest-value fixes), generation can be revisited. In
that case the generated output should live in a dedicated module
(e.g. `src/generated.rs`) produced by a documented command, with
the hand-written transport in `src/client.rs` kept separate —
the split this crate already maintains between `models.rs`
(contract types) and `client.rs`/`error.rs` (transport).

## Measured behaviour baked into the transport

- A rotated JWT may arrive in the `Refresh-JWT` header of *any*
  response and is adopted for subsequent requests; an **empty**
  header value means "no rotation" and is ignored (adopting it
  would erase the session and fail every later request with 401).
- An empty 2xx body is decoded as JSON `null`, because successful
  responses may have no body even where a schema is declared
  (notably DELETEs).
- Non-success JSON bodies of the form `{"error": "..."}` are
  decoded into `ApiError::Http`'s `message`.

## Tests

```sh
cargo test
```

Unit tests pin the models' wire shapes and the error decoding.
Integration tests (`tests/mock_server.rs`) run the client against a
tiny hand-rolled tokio HTTP server — no extra test dependencies —
and verify that login stores the header token, that an
authenticated read sends the `Bearer` header, that the `APIKEY`
header is sent when configured, and that a 401 surfaces as
`ApiError::Http` with the backend's message.
