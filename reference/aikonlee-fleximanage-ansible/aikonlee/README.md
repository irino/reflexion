# flexiManage (aikonlee fork) backend — Ansible setup

Sets up the backend of [aikonlee/fleximanage](https://github.com/aikonlee/fleximanage)
(the self-hosted fork of flexiWAN's flexiManage, version 6.5.1) directly
on the host — no Docker. The fork is pinned to commit
`0fc7616b8a2ffdb1044efb2184d85429dd794e4e`, the exact tree that was
diffed against the official v6.3.37 in `../../aikonlee-vs-upstream-diff.md`.

This directory sits next to the playbooks for the official backend
(`../setup.yml`). The two environments are independent and can run on
the same host at the same time: this one lives under
`~/flexiwan-aikonlee` and uses offset ports.

## Playbooks

| Playbook | Target | Node.js | MongoDB | Redis |
|---|---|---|---|---|
| `setup-24.04.yml` | Ubuntu 24.04 (noble) | NodeSource apt repo, Node 22 | MongoDB apt repo (noble), 8.0 | Ubuntu archive |
| `setup-26.04.yml` | Ubuntu 26.04 (resolute) | **Ubuntu archive**, Node 22.22.1 | MongoDB apt repo (noble suite), 8.0 | Ubuntu archive, 8.0 |

```sh
ansible-playbook setup-24.04.yml   # on Ubuntu 24.04
ansible-playbook setup-26.04.yml   # on Ubuntu 26.04
~/flexiwan-aikonlee/start.sh       # start (idempotent)
~/flexiwan-aikonlee/stop.sh        # stop, data is kept
ansible-playbook teardown.yml -e confirm_teardown=yes
```

## How dependencies are installed

Everything is an apt-managed `.deb`; nothing is unpacked into system
directories from tarballs.

- **Ubuntu 26.04** deliberately prefers the distribution's own archive
  so the system stays clean: `nodejs` (22.22.1) and `npm` come from
  Ubuntu, as does `redis-server` (8.0). Two honest caveats:
  - The backend's `package.json` engines asks for Node `>=22.22.2 <23`.
    Ubuntu ships 22.22.1 — one patch release below. npm treats engines
    as advisory (a warning, not a failure), and `.nvmrc` asks only for
    "22". If strict compliance is ever needed, set `node_from:
    "nodesource"` in `vars/26.04.yml`.
  - MongoDB is not in the Ubuntu archive (SSPL), and MongoDB does not
    publish a `resolute` suite yet, so the `noble` suite of MongoDB 8.0's
    own apt repository is used. Its packages install cleanly on 26.04
    (verified). Switch `mongo_suite` in `vars/26.04.yml` once a
    resolute suite exists.
- **Ubuntu 24.04** cannot use the distro Node (18.x), so Node 22 comes
  from the NodeSource apt repository; MongoDB uses its native noble
  suite.
- **mailpit** is the single exception: no distribution package exists.
  It is one static binary kept inside the prefix, used only as the SMTP
  catcher for account-verification mail.

The packaged `mongod` and `redis-server` systemd units are stopped and
disabled: the stack runs its own instances from the prefix (three
`mongod` processes forming replica set `rs`, one Redis), so teardown is
just deleting the prefix.

## Layout and ports

| Component | Port |
|---|---|
| Backend HTTP / HTTPS | 4000 / **4443** |
| MongoDB replica set | 37017, 37018, 37019 |
| Redis | 7379 |
| mailpit SMTP / UI | 1125 / 8125 |

The backend is configured purely through environment variables in
`start.sh` (`MONGO_URL`, `REDIS_URL`, `HTTPS_PORT`, `HTTPS_CERT`,
`HTTPS_CERT_KEY`, `MAILER_HOST`, `MAILER_PORT`) — the fork's
`configs.js` defaults point at its operator's own hostnames and cert
paths, so no source files are patched. A self-signed certificate for
`localhost` is generated into `certs/` inside the prefix.

On first start, `start.sh` also seeds the "Default notifications
settings" document; without it the backend cannot create organizations
(the same behaviour as the official backend).

Two fork behaviours are neutralised in `start.sh` for local
development:

- The fork enforces a Cloudflare Turnstile captcha on login and
  registration and fails closed when no secret key is configured, so
  no client could ever sign in. `start.sh` sets
  `CAPTCHA_ENFORCED=false`; a real deployment should instead set
  `CAPTCHA_KEY` to a Turnstile secret and drop that line.
- The fork's CORS whitelist does not cover the ports a locally served
  frontend uses, so `start.sh` extends it with
  `http://localhost:8080` and `http://127.0.0.1:8080`.

## Verification status

- `setup-24.04.yml`: run end-to-end in one uninterrupted pass on an
  Ubuntu 24.04 host (26 tasks, no failures); the backend answered on
  https://localhost:4443 and reported version 6.5.1, running on the
  Node 22.23.5 and MongoDB 8.0.38 the playbook installed.
- `setup-26.04.yml`: the package layer (distro Node/npm/Redis, MongoDB
  8.0 noble suite on resolute, mongod 8.0.38 confirmed running) was
  verified in an Ubuntu 26.04 container; a full host run is still
  outstanding.
- `teardown.yml`: syntax-checked only.

Findings baked into these playbooks:

- MongoDB 7.0 has no noble suite; 8.0 is the first line with one, and
  the fork's operator runs 8.0 in production.
- NodeSource no longer publishes per-codename suites; use `nodistro`.
- The Node package is installed by exact 22.x version (resolved from
  the apt cache at run time): with a plain "present" install, a
  machine already carrying a newer Node would silently keep it and
  violate the backend's engines range.
- The fork's git submodules point at private repositories and are not
  needed by the backend, so the checkout is non-recursive.
- Replica-set initiation must connect with `directConnection: true`:
  before initiation a mongod reports itself as an RSGhost, which
  normal server selection refuses.
- The fork reads its HTTPS certificate with
  `path.join(__dirname, 'bin', <value>)`, so `HTTPS_CERT` /
  `HTTPS_CERT_KEY` are passed relative to `app/backend/bin`.
