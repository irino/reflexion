# Phase 1c — Database Spikes: Findings

Date: 2026-11-29. Environment: Muse VM, Ubuntu 24.04, ~6 GB RAM /
1.5 cores, rustc/cargo 1.99.1. All spike code lives under
`reference/db-spike/query/` and `reference/db-spike/sqlite-embedding/` and is left in place.

**Environment caveat (applies to both spikes):** no PostgreSQL server
exists in this VM (`which psql postgres` → nothing, no postgresql
packages installed), and installing one was out of scope. Everything
below therefore *runs* against SQLite, and the PostgreSQL side is
verified at **compile level only** (the sqlx spike contains a
`PgPool`-typed JSONB query that type-checks; the SeaORM spike compiles
with the `sqlx-postgres` backend enabled). Runtime behaviour against a
real PostgreSQL — in particular how `Any` binds a text parameter into
a JSONB column — still needs one confirmation run in Phase 3.

Versions resolved by Cargo: sqlx 0.8.6, sea-orm 1.1.20,
rusqlite 0.37.0 (libsqlite3-sys, bundled amalgamation = SQLite 3.50.2),
system SQLite 3.45.1 (Ubuntu package `libsqlite3-0`).

---

## Spike 1 — Query approach: sqlx runtime queries + repository vs SeaORM

One document type (`organizations`: `id`, `name`, `account_id` as
extracted columns + a JSON payload column), four operations (insert,
get by id, list by `account_id`, update payload), plus an upsert and a
query *inside* the JSON payload. Both implementations were run against
in-memory SQLite via `cargo test` — **both test suites pass**
(1 test each, covering all operations end to end).

### (a) sqlx + hand-written repository — `query/sqlx-repo/` (254 lines incl. tests)

Runs on both backends through `sqlx::AnyPool`: the driver is picked
from the URL scheme (`sqlite::memory:`, `postgres://…`) after
`sqlx::any::install_default_drivers()`, and plain `?` placeholders are
translated by the Any driver. What worked well:

- The repository is explicit: every query is visible SQL, easy to
  audit against the golden-master behaviour, and errors are plain
  `sqlx::Error`s.
- Per-driver typed pools (`PgPool`) give full-power typed JSONB
  (`sqlx::types::Json<Value>` binds/maps natively) — verified by the
  compile-only `pg_only_jsonb_containment()` function using `$1` and
  the `@>` operator.

Friction found (all reproduced, see code comments):

1. **`Json<Value>` does not work through `Any`.** `Json<T>` implements
   `Type<Postgres>` and `Type<Sqlite>` but not `Type<Any>` /
   `Decode<Any>` (compile error E0277). Through Any, the payload must
   travel as a serialized `String` (`serde_json::to_string` on bind,
   `String` + `from_str` on decode). This is the single biggest Any
   wart for a JSONB-centric design.
2. **`Any` no longer tells you which backend you are on.** In
   sqlx 0.8.6, `AnyKind` is deprecated ("not used or returned by any
   API") and there is no `pool.any_kind()`. The repository parses the
   backend from the URL itself and carries its own dialect flag.
3. **Dialect leaks are real but few and localised** — exactly three
   branch points, all marked `DIALECT LEAK` in the code:
   (1) DDL payload type (`JSONB` vs `TEXT`); (2) upsert's excluded-row
   qualifier (`EXCLUDED.` on PostgreSQL vs `excluded.` on SQLite);
   (3) JSON-path predicates (`payload ->> 'k'` vs
   `json_extract(payload, '$.k')`). Everything else — inserts, selects,
   updates, placeholder style — is shared verbatim.
4. **In-memory SQLite + pooling pitfall:** with `sqlite::memory:`,
   each pooled connection is a *separate* database ("no such table"
   on the second connection). The pool must be capped at 1 connection
   for in-memory use. File-backed SQLite and PostgreSQL are unaffected.
5. Runtime (non-macro) queries were used deliberately: no compile-time
   `DATABASE_URL` / offline `.sqlx` cache to maintain, at the cost of
   no compile-time SQL checking. With `Any` the macro path is not
   available anyway.

### (b) SeaORM — `query/seaorm-repo/` (148 lines incl. tests)

Same entity and operations. `Database::connect(url)` selects the
backend at runtime with **both** `sqlx-sqlite` and `sqlx-postgres`
features compiled in. What worked well:

- Less code for plain CRUD (~40% fewer lines): `find_by_id`,
  `filter(...).order_by_asc(...)`, `ActiveModel` insert/update read
  declaratively, and `payload: Json` (serde_json::Value) just works on
  both backends — no string round-trip like sqlx-Any.
- Schema creation from the entity (`Schema::create_table_from_entity`)
  derives the right column types per backend (JSONB on PostgreSQL)
  with no hand-written DDL branch.

Friction found:

1. **The ORM leaks at exactly the same place as raw SQL:** there is no
   portable JSON-path predicate in sea-query, so
   `find_by_payload_key` drops to a raw statement
   (`Statement::from_sql_and_values` with `json_extract`) and loses
   type safety there anyway. An upsert likewise needs
   sea-query's `OnConflict` builder with backend-specific behaviour.
   For a JSONB-document workload, the interesting queries are
   precisely the ones the ORM cannot abstract.
2. **Boilerplate per entity** (Model + Relation enum +
   ActiveModelBehavior) and trait-import hunting (`QueryOrder` for
   `order_by_asc`) — small, but it repeats for every one of the ~15
   document types.
3. **Dependency weight:** the SeaORM spike's `Cargo.lock` resolves
   **244 packages** vs **191** for the sqlx spike (+28%). SeaORM,
   sea-query and sea-orm-migration are also fast-moving 1.x crates —
   more upstream churn to track, which cuts directly against the
   project's core motivation (escaping dependency/security
   maintenance).
4. SeaORM is itself layered on sqlx, so choosing it does not remove
   sqlx from the tree; it adds a second abstraction to debug through
   when a generated query misbehaves.

### Recommendation — Spike 1

**Use sqlx with runtime queries and a hand-written repository layer —
but structure it as two typed pool implementations (PgPool for
PostgreSQL, SqlitePool for SQLite) behind one repository trait, not
as `AnyPool`.**

Reasoning: the JSONB-payload pattern is this design's centre of
gravity, and that is exactly where `Any` is weakest (no typed
`Json<Value>`) while typed pools are strongest (native JSONB binding,
`@>`/`->>` operators, compile-checked against the real dialect).
The spike showed the genuinely shared logic is the *repository
contract*, not the SQL text: only three small dialect branch points
exist per entity, and they are clearer as two honest SQL spellings
behind a trait than as `Any` string-payload workarounds. SeaORM was
pleasant for plain CRUD, but it leaks at the same JSON-path points,
adds per-entity boilerplate, and pulls ~28% more crates with a
faster-moving API — the wrong trade for a project whose reason to
exist is reducing maintenance burden. SeaORM remains a reasonable
fallback if Phase 3 finds the hand-written repositories growing
repetitive across many entities.

---

## Spike 2 — SQLite embedding: bundled vs system libsqlite3

Same tiny program (create table, insert JSON, `json_extract`
round-trip, print `sqlite_version()`) built twice with rusqlite 0.37
(`sqlite-embedding/bundled/`, `sqlite-embedding/system/`). Release
profile, warm Cargo registry, `CARGO_BUILD_JOBS=2`, clean builds.

| | Bundled | System-linked |
|---|---|---|
| Cargo feature | `rusqlite = { version = "0.37", features = ["bundled"] }` (libsqlite3-sys compiles the amalgamation) | `rusqlite = { version = "0.37" }` (no `bundled`) |
| Clean release build time | **2 m 43 s** | **12.8 s** |
| Binary size | **2,504,320 bytes** | **496,568 bytes** |
| `ldd` | no `libsqlite3` (only libc/libm/libgcc_s) | `libsqlite3.so.0 => /lib/x86_64-linux-gnu/libsqlite3.so.0` |
| `sqlite_version()` at runtime | **3.50.2** (pinned by libsqlite3-sys) | **3.45.1** (whatever the OS ships) |
| Output | `sqlite_version=3.50.2 roundtrip_name=Acme` | `sqlite_version=3.45.1 roundtrip_name=Acme` |

Notes and friction:

- The size delta is 2,007,752 bytes (~2.0 MB, ~5×): that is the whole
  SQLite engine, statically linked. For a single-binary server this is
  negligible; it also means the binary runs on any Linux of the same
  arch with **no library dependency at all** — the property the
  SQLite-embedded deployment form exists for.
- The build-time delta (~2.5 min) is the C amalgamation compile. It is
  paid once per clean build / per libsqlite3-sys version bump, and is
  cached by Cargo otherwise.
- The system variant initially **failed to link in this VM**
  (`rust-lld: error: unable to find library -lsqlite3`): only the
  runtime package (`libsqlite3.so.0`) is installed, not
  `libsqlite3-dev`. It was built by adding a local symlink
  (`sqlite-embedding/system/lib/libsqlite3.so → /usr/lib/.../libsqlite3.so.0`,
  `RUSTFLAGS="-L …/lib"`). On a normal dev machine `libsqlite3-dev`
  provides this; on a *deployment* machine the system variant also
  requires the runtime library to be present and ABI-compatible.
- Version skew is a real behavioural difference: the two binaries ran
  *different SQLite versions* (3.50.2 vs 3.45.1) with different bug
  sets and JSON-function details. Bundled makes the version a property
  of the release; system makes it a property of the host.
- Maintenance implication, stated plainly:
  - **Bundled:** a SQLite CVE is fixed by bumping libsqlite3-sys /
    rusqlite and rebuilding — i.e. *we* own the update, and a release
    that is never rebuilt keeps the vulnerable engine forever.
  - **System:** the OS package manager carries SQLite security
    updates with no rebuild — but only on hosts that actually patch,
    and the application's tested version silently changes under it.

### Recommendation — Spike 2

**Bundle SQLite statically (`rusqlite`/`sqlx` `bundled` feature) for
the SQLite-embedded form.**

Reasoning: the embedded form's entire value proposition is "one
binary, no server, no host dependencies" — for the small/lab
deployments in PLAN §5.1, hosts cannot be assumed to have
`libsqlite3` installed or patched. Bundling costs ~2 MB and ~2.5 min
of clean-build time, both irrelevant at this scale, and it makes the
shipped binary self-contained and its SQLite version reproducible
(the same binary the developer tested is the binary that runs). The
CVE ownership this creates is bounded and visible — one line in the
dependency list, handled by the same "rebuild on dependency bump"
discipline the project already needs for its Rust crates — whereas
the system-linked variant silently inherits whatever version and
patch state each host happens to have. (For the PostgreSQL form this
question does not arise: the database is an external server by
design.)

---

## Summary for PLAN §5.1

1. **Query layer:** sqlx runtime queries + hand-written repositories,
   one trait with per-backend typed-pool implementations (PgPool /
   SqlitePool); avoid `AnyPool` (no typed JSON, deprecated kind
   detection) and skip SeaORM (leaks at the same JSON points, +28%
   dependency weight).
2. **SQLite embedding:** statically bundled SQLite via the `bundled`
   feature; ~2 MB larger binary, zero host library requirements.
3. **Still to verify in Phase 3:** one live run of the repository
   against real PostgreSQL (no server was available in this VM).
