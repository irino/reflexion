# reflexion frontend

A [Dioxus](https://dioxuslabs.com) client for the flexiWAN-compatible
Northbound REST API. It is the reference client of the reflexion project:
its first job is to pin down the real behaviour of the existing backend
before the Rust backend replaces it.

## Current scope

The screens cover the management surface of the official backend's
OpenAPI (91 paths):

- Login with a configurable backend base URL (default
  `https://localhost:3443`); the session persists in browser local
  storage (web build) and adopts the JWT whenever the backend rotates
  it (`Refresh-JWT` response header). When a request fails with
  HTTP 401 (expired token), the session is dropped and the UI returns
  to the login form
- Registration and e-mail verification (`/api/users/register`,
  `/api/users/verify-account`)
- Summary dashboard (device / tunnel counters of the default
  organization) and the three management dashboards: network
  connectivity (device connection state, link-monitor internet
  access, tunnels), world map (devices plotted by their stored
  coordinates on a self-contained equirectangular coordinate
  plot — no tile service, no bundled coastline; devices without
  coordinates are listed) and traffic PPS/BPS (aggregate
  receive/transmit rate charts as inline SVG)
- Device list and detail view: approval, configuration apply,
  deletion, static routes (list / add / delete) and JSON views of
  configuration, status, health, statistics, tunnels and logs
- Organization list, creation, default-organization selection and
  deletion
- Registration token list (values masked), creation and deletion; a
  freshly created token is shown in full once
- Member list, member invitation and member removal
- Tunnel list (active tunnels of the default organization)
- Accounts and account selection; API access tokens (list, create,
  delete)
- Notifications (list and resolve) and per-organization notification
  settings
- Path labels (list, create, delete)
- Loosely-typed collections shown by name with a per-field editor
  (fields from the golden master; unmodelled fields are preserved
  verbatim on save, free-form subtrees are JSON inside the form,
  and the raw-JSON view remains as a fallback): IPsec peers,
  device jobs, path selection (multi-link) policies, firewall
  policies, QoS policies, application identifications, VRRP
  groups, the app store catalog, installed applications and
  invoices

Navigation is in-memory state, not a router.

The presentation follows the official flexiWAN management UI: a dark
sidebar groups the screens (Home, Dashboards, Account, Users, Inventory, Traffic
Optimization, Security, High-Availability, App Store, Troubleshoot)
next to the content area, and the login screen is a centered card.
Styling lives in the single dependency-free stylesheet
`assets/main.css`, which is compiled into the binary, so the web and
desktop builds render identically without any external requests.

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
- The auth middleware sets `Refresh-JWT` to an **empty string** on
  responses that do not rotate the token. The client ignores empty
  values; adopting one literally would erase the session token and
  fail every following request with 401.
- Several DELETE endpoints answer with an empty body on success; the
  client treats an empty 2xx body as JSON `null`.
- Creating an organization on a self-hosted database requires the
  system-wide `Default notifications settings` document (see the
  Ansible seed script under `reference/fleximanage-ansible`); without
  it, organization creation fails with `reading 'rules'`.
- `GET /api/notificationsConf` requires exactly one of `org`,
  `account` or `group` as a query parameter; the UI passes the
  selected organization.
- Known backend quirks in this build (surfaced as errors by the UI):
  `GET /api/jobs` fails its own response validation
  (`response should NOT have a body`), `GET /api/qosPolicies` fails
  response schema validation, `GET /api/appidentifications` expects
  provisioned data, and `GET /api/invoices` requires a billing-system
  link that self-hosted accounts do not have.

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
