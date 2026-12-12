<!-- SPDX-License-Identifier: Apache-2.0 -->

# SQLite standalone form: measured ceiling

The embedded SQLite store is the single-binary deployment
form. This page records what it was measured to carry, under
stated conditions, and where to migrate to PostgreSQL
instead. The numbers are from the rerunnable harness in
`backend/examples/load_harness.rs` (BE-05, patch 80); they
are not extrapolated beyond the measured fleet sizes.

## Answer first

- **Up to 250 devices** the SQLite form is comfortable on
  the measured host: a synchronized statistics round for the
  whole fleet took a median 9.7 s of the 30 s poll period,
  and 15.8 s with four aggressive operator readers running
  against it. No ingest errors, timeouts or lost entries.
- **500 devices** still fit the poll period for ingest
  alone (median round 16.0 s, no lost entries), but the
  same round under the operator-reader load took 31.1 s —
  past the 30 s period. That is the measured saturation
  onset: not the writer failing, but ingest plus reads no
  longer draining inside one period.
- **Beyond 500 devices is unmeasured.** Do not extrapolate
  this page. Either migrate to PostgreSQL or rerun the
  harness on the target hardware first (below).

Plan the PostgreSQL migration when the fleet approaches
500, or earlier when devices carry more interfaces/tunnels
than the measured shape, the statistics period is shortened
below 30 s, or several operators keep dashboards open
against the backend. Interpolation between the 250 and 500
points is interpolation, not measurement: the mixed-load
round crosses the 30 s period somewhere in that interval on
this host.

## Conditions

Measured 2026-12-12 on the development VM: 4 vCPU
(AMD EPYC 9D25, KVM), 7.8 GiB RAM (5.3 GiB available at
sweep start), Ubuntu 24.04.5, release build
(rustc 1.99.1), bundled SQLite 3.46.0 in WAL mode with
`synchronous=FULL`, a 30 s busy timeout, a 10-connection
pool, and statistics-document rewrites bounded to four
concurrent (see "Where the constraint bites").

The load generator ran **in the same process and host** as
the backend, so it competed for the same CPU; a backend
alone on the same host would do somewhat better, by an
unmeasured amount. Each fleet size ran in a fresh process
against a fresh store.

Payload shape, per device: 4 interfaces, 2 tunnels, and a
stored statistics document already at the backend's
1000-entry retention cap — 768,756 bytes of JSON. That
steady state matters: a statistics poll reads the whole
document, appends one entry, truncates to the cap and
rewrites it, so the per-poll cost is set by the history
size, not by the new entry.

## Method

Fake devices held real WebSocket channels and answered the
backend's jobs. The periodic poll was parked through
`statsPollPeriod` and rounds were triggered through
`GET /api/devices/{id}/status`, which takes the same
`get-device-stats` poll and store path plus the HTTP/auth
reads the periodic task does not pay — the ingest numbers
are therefore conservative. A round is one **synchronized**
poll of the whole fleet (the fleet-wide-reconnect worst
case; a naturally staggered fleet spreads the same work
over the period), repeated three times, with idle time
compressed out. Stored success was verified in the
database per round, because the statistics store is
best-effort and an HTTP 200 alone does not prove the entry
landed. Separate phases measured a synchronized
`get-device-info` health round, a synchronized
configuration read round, and a mixed phase: another ingest
round while four readers cycled the aggregate statistics,
the device list and one device configuration as fast as
they could.

Saturation means any of: a round exceeding the 30 s poll
period, ingest HTTP errors/timeouts, or polled entries not
stored.

## Results

| Fleet | Ingest round median/max (s) | Stored entries/s | Status p50/p95/p99 (s) | Errors / lost | Health p95 (ms) | Config p95 (ms) |
|---:|---:|---:|---:|---:|---:|---:|
| 10 | 0.54 / 0.75 | 18.7 | 0.33 / 0.63 / 0.75 | 0 / 0 | 3.0 | 0.8 |
| 50 | 3.06 / 3.53 | 16.3 | 1.70 / 3.13 / 3.48 | 0 / 0 | 7.8 | 3.5 |
| 100 | 5.10 / 5.14 | 19.6 | 2.38 / 4.80 / 5.02 | 0 / 0 | 11.4 | 7.6 |
| 250 | 9.69 / 12.15 | 25.8 | 5.27 / 10.23 / 11.61 | 0 / 0 | 35.2 | 27.1 |
| 500 | 16.03 / 16.50 | 31.2 | 8.09 / 15.26 / 16.05 | 0 / 0 | 61.1 | 85.8 |

Offered load at the 30 s cadence is fleet/30 entries per
second (16.7/s at 500 devices), against 31.2 stored/s
measured — ingest alone has roughly 1.9x headroom at 500
on this host, before operator reads.

Mixed phase (ingest round plus four operator readers):

| Fleet | Mixed ingest round (s) | Reader p95/p99 (ms) | Reader errors |
|---:|---:|---:|---:|
| 10 | 0.80 | 3.3 / 53.5 | 0 |
| 50 | 4.42 | 56.0 / 65.2 | 0 |
| 100 | 8.38 | 65.5 / 73.3 | 0 |
| 250 | 15.82 | 99.0 / 164.1 | 0 |
| 500 | 31.12 | 197.2 / 273.7 | 0 |

Health and configuration reads stay in the tens of
milliseconds even at 500 devices; they are not the
constraint. The status latency percentiles are queueing
latency inside the synchronized round, not per-request
service time.

## Where the single-writer constraint bites

Each poll rewrites a ~0.77 MB document through SQLite's
single writer, with a full fsync (`synchronous=FULL`).
That rewrite — JSON parse, append, serialize, WAL write —
is the ingest cost; everything else is noise beside it.

The validation found the unbounded form of this to be a
real defect, and patch 80 bounds it: with no concurrency
limit, a synchronized round held one parsed history
document per device in memory and queued unbounded writers
until the 5 s busy timeout dropped entries (measured
before the fix: 1 lost entry at 100 and 250 devices, 7 at
500, and memory exhaustion at 500 in the co-located
harness). Statistics rewrites are now bounded to four
concurrent, the busy timeout is 30 s, and a poll that
overruns its period skips catch-up ticks instead of
bursting. The table above is the bounded form.

What remains is arithmetic, not failure: at 500 devices
the fleet rewrites ~384 MB of statistics documents per
round. Operator reads share the same CPU and page cache,
which is why the mixed round, not ingest alone, crosses
the period first.

## Retention and file growth

Retention is capped at 1000 entries per device, which at
the 30 s cadence is about 8.3 hours of history. (The
original's analytics TTL was 2 hours; reflexion keeps
more, and pays for it in the rewrite cost above.)
Checkpointed database size at steady state measured
7.5 MiB at 10 devices and 368.9 MiB at 500 — about
0.74 MiB per device for the measured shape, dominated by
the statistics document. Growth across the measured rounds
was under 1 MiB at every fleet size because the cap holds
the document size constant; the file does not grow with
uptime once history is full. Before a checkpoint, the WAL
adds materially: 465.7 MiB total observed at 500 devices.
Provision for database + WAL + one backup copy — roughly
1.2 GiB at 500 devices for this shape — and see the user
guide section 5.5 for the online-backup procedure.

Devices with more interfaces or tunnels carry a larger
document and cost proportionally more per poll; that
scaling is arithmetic from the document shape, not a
measurement. Rerun the harness with `--interfaces` /
`--tunnels` for a different shape.

## When to migrate to PostgreSQL

Migrate — or measure first — when any of these holds:

- The fleet is approaching 500 devices, or beyond it
  (unmeasured here).
- Operator/dashboard read load is continuous rather than
  occasional; that is what pushed the 500-device round
  past the period.
- Devices carry materially more interfaces/tunnels than
  4/2, or `statsPollPeriod` is shortened.
- The backend must run on more than one host, or the
  store needs PostgreSQL's own backup/replication tooling.
  SQLite here is one file on one host by design.

PostgreSQL removes the single-writer queue but not the
whole-document rewrite, which is a property of the
statistics document shape in both store forms. No
PostgreSQL numbers are claimed on this page: no PostgreSQL
server or container runtime was available in the measuring
VM. The harness measures it the same way when one is:

```sh
cd backend
cargo run --release --example load_harness -- \
  --fleets 10,50,100,250,500 --rounds 3 --json
# PostgreSQL comparison (creates and drops one throwaway
# database per fleet size on the maintenance connection):
cargo run --release --example load_harness -- \
  --database-url postgres://postgres@127.0.0.1:5432/postgres --json
```

For a clean sweep, run one fleet size per process, as the
table above was measured.

## Limitations

- Co-located load generator (above); fake devices answer
  instantly and hold no dataplane state.
- One organization, one operator account, no TLS, no
  frontend traffic beyond the reader cycle described.
- Synchronized rounds are the worst case for queueing;
  staggered polls smooth the same work but do not reduce
  the per-round rewrite volume.
- The management Ansible's first live run is a separate
  open item (OP-03); this page validates the store form,
  not that playbook run.
