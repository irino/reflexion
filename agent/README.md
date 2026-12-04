# reflexion-agent

The Rust flexiEdge-side agent (Phase 4 of the reflexion
project): a single binary that registers with a
flexiManage-compatible backend, holds the device channel open,
applies the configurations the backend pushes, and reports
device statistics.

## Usage

```
reflexion-agent register --server https://manage:3443 --token <org registration token>
reflexion-agent run        # reconnects with backoff
reflexion-agent status     # registration state + applied config version
reflexion-agent rollback   # restore the previous configuration
```

State lives in `--state-dir` (default `/var/lib/reflexion-agent`):
the machine id, the persisted device identity (`identity.json`,
mode 0600) and the applied configuration.

## Protocol (verified against the Node backend's source)

- Registration: `POST /api/connect/register` with `{token, machine_id,
  machine_name, agent_version, interfaces}` where `interfaces`
  is a JSON string holding a non-empty array. Interface
  `devId`s are validated server-side (`pci:XXXX:XX:XX.XX`,
  USB or VLAN forms); unsupported ones are filtered out, and
  registration fails if none survive. The answer is
  `{deviceToken, server}`.
- Channel: plain WebSocket (no socket.io) at
  `wss://<server>/<machineId>?token=<deviceToken>` with a
  `User-Agent: reflexion-agent/<protocol version>` header. The
  backend only accepts registered devices that have been
  approved, and keeps the connection alive with WebSocket
  ping/pong.
- Frames are JSON envelopes `{"seq": ..., "hostId": ...,
  "msg": ..., "jobid": ...}`. `seq` is an opaque string
  (`"<counter>:<random>"` in the Node backend) echoed verbatim.
  Request payloads are `{entity, message, params}` — e.g.
  `{entity: "agent", message: "sync-device", params: {...}}`.
  Responses use `msg = {"ok": 1, "message": ...}` on success
  and `ok: 0` on failure (integers; the job broker compares
  `ok === 1` strictly).
- Statistics are *polled*, never pushed: the backend sends
  `get-device-stats` and the agent answers with an array of
  entries carrying `ok`, `period` and `utc`. This agent
  answers with a single current entry.

## Phase 4 first slice — what is real, what is not

Real: registration, identity persistence, the channel loop with
reconnect backoff, and transactional configuration application
(stage → validate → atomic swap, previous version retained,
`rollback` restores it). Configurations are applied to a dummy
target (a JSON document in the state directory); the
transaction discipline is the part the OS-level appliers will
reuse.

Version presentation: the version the agent presents — in the
`User-Agent` and as `agent_version` at registration — is the
device-protocol version it implements (`PROTOCOL_VERSION`,
6.5.1), not the crate version. Backends gate both registration
and the channel handshake on that version's major being the
management `agentApiVersion` major or the one before it, so
presenting the implemented protocol version is what makes a
0.1.0 crate able to talk to a 6.x backend.

Verified against the fork's source (2026-11-30): the job
payload shapes, the statistics poll model and entry schema,
and the devId validation rules all match this implementation
now. The per-resource incremental verbs (`modify-interface`
and friends) are answered `ok: 0` — a dummy target cannot
apply them, and the job layer treats that as the failure it
is. Still unverified: a live run against the Node backend
itself (needs the Ansible environment). The zlib+base64
compressed response form is implemented (Phase 5; see
`src/protocol.rs` and `docs/architecture.md` section 3).

Phase 5 added the edge translator, the sync engine and the
multilink target on top of this slice; the current design is
documented in `docs/architecture.md` and
`docs/internal-design.md`.
