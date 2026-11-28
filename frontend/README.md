# reflexion frontend

A [Dioxus](https://dioxuslabs.com) client for the flexiWAN-compatible
Northbound REST API. It is the reference client of the reflexion project:
its first job is to pin down the real behaviour of the existing backend
before the Rust backend replaces it.

## Current scope

- Login with a configurable backend base URL (default
  `https://localhost:3443`); the session persists in browser local
  storage (web build) and adopts the JWT whenever the backend rotates
  it (`Refresh-JWT` response header). When a request fails with
  HTTP 401 (expired token), the session is dropped and the UI returns
  to the login form
- Device list and detail view, including device approval
- Organization list, creation, and default-organization selection
- Registration token list (values masked) and token creation; a
  freshly created token is shown in full once
- Member list and member invitation
- Tunnel list (active tunnels of the default organization)

Navigation is in-memory state, not a router.

## Backend behaviour this client relies on

Verified against the official backend (v6.3.37) on 2026-11-28:

- Login is `POST /api/users/login`. The JWT is returned in the
  **`Refresh-JWT` response header**, not in the body; the body is only
  `{"name": ..., "status": "logged in"}`. The OpenAPI document does not
  describe this operation, so the golden master needs it added.
- Authenticated requests use `Authorization: Bearer <jwt>`. An `APIKEY`
  header alone does not authenticate user requests.
- `GET /api/devices` and `GET /api/tokens` dereference the user's
  `defaultOrg` on the server side and return HTTP 500 while the account
  has no default organization. `POST /api/organizations` requires a
  `group` field, which is a plain name string in the organization model.
  Creating or selecting an organization returns the organization and a
  rotated JWT in the `Refresh-JWT` header.
- `GET /api/members` flattens related documents: fields selected with
  dotted paths (`user.name`, `organization._id`) arrive as flat keys
  with a double underscore (`user_name`, `organization__id`).

## Development

Prerequisites: a stable Rust toolchain, the `wasm32-unknown-unknown`
target, and the Dioxus CLI 0.7.

```sh
rustup target add wasm32-unknown-unknown
cargo install dioxus-cli --version 0.7.11
```

Run the web build against a local backend:

```sh
dx serve --platform web
```

The official backend serves HTTPS with a self-signed certificate on
`https://localhost:3443`. A browser will refuse the API calls until the
certificate is trusted for that origin (for development, open the
backend URL once and accept it). The desktop build
(`--features desktop`) instead accepts invalid certificates for
development; note it additionally needs the usual WebKit/GTK system
libraries of the Dioxus desktop stack.

## Quality gates

All of these must pass cleanly:

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
cargo doc --no-deps   # must build without warnings
```

Comments and documentation are written in English.
