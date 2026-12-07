# reflexion management -- Ansible

Sets up a reflexion **management host** on **Ubuntu 26.04
(resolute)** running in a **VM**: the Rust backend
(`reflexion-backend`, Northbound REST API + the device channel
the edges connect to) as a systemd service under a dedicated
`reflexion` user. This is the management-side counterpart of
`ansible/edge/`; until now the backend was stood up by hand.

The backend is a single binary configured purely by environment
variables. The playbook renders them into an EnvironmentFile at
`/etc/reflexion/backend.env` and installs a unit that only
references it:

- **Secrets never enter the unit.** The systemd unit is mode
  0644 (world-readable, like every unit), so it carries no
  values at all. `USER_SECRET_KEY`, `DEVICE_SECRET_KEY`, the
  database URL and the mailer password live only in the
  EnvironmentFile, mode **0600**. (The edge tree's agent-UI
  password, rendered into its unit, is the anti-pattern this
  split avoids.)
- **Placeholder secrets fail the play.** Setup asserts that
  both token secrets are set and are not the backend's built-in
  default `CHANGE_ME_IN_PRODUCTION`, and that
  `reflexion_agent_broker_url` is set — a management host that
  signed tokens with the public default key, or told every edge
  to connect to `localhost`, would be broken in ways that only
  surface later.

## Database

`reflexion_database` selects the store form the backend reads
via `DATABASE_URL`:

- `sqlite` (default) — the embedded SQLite form. The URL is
  built from `reflexion_sqlite_path` as an **absolute** path
  (`sqlite:///var/lib/reflexion/reflexion.db`): the backend's
  own default is relative to the process working directory,
  which under systemd is a trap this playbook does not repeat.
- `postgres` — PostgreSQL + JSONB. Set `reflexion_database_url`
  to the full `postgres://…` URL. With
  `reflexion_postgres_install: true` the playbook also installs
  a local PostgreSQL server from the Ubuntu archive and enables
  it; creating the role and database inside it stays the
  operator's job.

## TLS

Set both `reflexion_tls_cert_src` and `reflexion_tls_key_src`
(controller-side PEM paths) to have the pair copied to
`/etc/reflexion/tls/` (certificate 0644, key 0600 owned by the
service user) and `HTTPS_CERT` / `HTTPS_CERT_KEY` rendered into
the EnvironmentFile. This mirrors the backend's own contract
exactly: both set enables the HTTPS listener on `httpsPort`
(3443) with the device channel as WSS; a set-but-broken pair
fails the backend's startup; neither set serves plain HTTP
only. A one-sided playbook setting fails the play, for the
same reason.

## Frontend

The backend **does not serve the frontend**: there is no
static-file serving in the backend at all. If
`reflexion_frontend_dist_src` points at a built web dist, the
playbook copies it to `reflexion_frontend_dist_dir` as a
convenience — serving it is the operator's own static server's
job (any static file server or reverse proxy), and that
server's origin must be added to the backend's CORS whitelist
via `reflexion_cors_whitelist`, or the frontend's API calls
will be rejected by the browser.

## Usage

```sh
cargo build --release            # in backend/, produces the backend binary
ansible-playbook -i inventory setup.yml \
    -e reflexion_agent_broker_url=manage.example.com:3443 \
    -e reflexion_user_secret_key=<random> \
    -e reflexion_device_secret_key=<random>
ansible-playbook -i inventory teardown.yml
ansible-playbook -i inventory teardown.yml -e reflexion_purge_data=true
```

Real secret values belong in a vault-encrypted vars file, not
on a command line; the `-e` form above is shown only to name
the three variables every run must supply. For a private
install, also set `reflexion_captcha_enforced=false` (or
configure a Turnstile key pair): captcha is enforced by
default and fails login closed while no key is configured.

Teardown removes the service, unit, binary and the whole
configuration directory (EnvironmentFile and TLS pair). The
state directory — the database — and the `reflexion` user are
kept unless `reflexion_purge_data=true`; a locally installed
PostgreSQL is removed only with
`reflexion_purge_postgres=true`, and its data is never touched.

## Verification status

Not yet run live. This tree was verified by
`ansible-playbook --syntax-check` on both playbooks, by
rendering every Jinja template (unit and EnvironmentFile, in
the sqlite / postgres × TLS / no-TLS combinations) and checking
the rendered output line by line, and by localhost runs with
the distribution facts spoofed to 26.04 confirming each assert
stops the play as designed (missing secrets, the placeholder
secret value, missing broker URL, one-sided TLS), on
2026-12-06. The first live
run — on the maintainer's VM, where the management side
currently runs hand-installed — is still pending; until then
this playbook is unverified against a real host, and OP-02's
resolution in `docs/open-items.md` says exactly that.
