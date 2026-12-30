# verdict-log/run/v1 mapping for weight-journal

The `adapter` module emits JSON objects shaped like the `verdict-log/run/v1`
`CheckRun` record (all 14 core keys always present, canonical key order, plus the
optional `extensions` slot). It does **not** depend on the `verdict-log` crate; this
table is the contract between the two shapes.

Schema reference: `verdict-log/run/v1` as documented by the workspace's
`gln-crates/stage3/verdict-log` (README §Schema): keys `check`, `tool`,
`tool_version`, `started_at`, `ended_at`, `exit_code`, `status`, `cause`,
`coverage`, `peak_mem_bytes`, `diagnostic`, `artifact`, `artifact_digest`,
`timeline`, optional `extensions`.

## Run record (`adapter::run_record`)

One CheckRun per journal run.

| verdict-log key | weight-journal source | Notes |
|---|---|---|
| `check` | constant `"weight-journal"` | check label |
| `tool` | constant `"weight-journal"` | |
| `tool_version` | `env!("CARGO_PKG_VERSION")` | |
| `started_at` | RFC3339 of first record's HLC physical ms | `null` when journal empty |
| `ended_at` | RFC3339 of last record's HLC physical ms | `null` when journal empty; sub-second digits truncated |
| `exit_code` | `null` | a journal is not a process |
| `status` | `pass` when `verify_chain` is Ok | `no_verdict` when the chain is broken or the journal is empty |
| `cause` | `broken_input` for a broken chain; `not_run` for an empty journal; `null` otherwise | a tampered/truncated journal is malformed input, never a `reject` |
| `coverage` | `{checked, total, unit:"region_bytes"}` with checked = total = Σ region lengths | schema requires checked ≤ total |
| `peak_mem_bytes` | `null` | |
| `diagnostic` | record/actor/conflict counts + chain verdict, or the exact `VerifyError` | conflicts are findings, not verdict-changers |
| `artifact` | constant `"weight-journal-encoding"` | the artifact checked is the canonical encoding |
| `artifact_digest` | `sha256:<hex>` of `encoding_digest(journal.to_vec())` | convention `sha256:<64 hex>` |
| `timeline` | one `{at, event, detail}` per record: `at` = record ts, `event` = kind name, `detail` = seq/tensor/actor/quant/digest summary | |
| `extensions` | `weight_journal: {count, head_hash, conflicts[]}` | conflicts carry kind, tensor_id, both sides' actor/seq/region |

Status mapping rules:

1. `verify_chain` Ok and zero conflicts → `pass`.
2. `verify_chain` Ok with conflicts → `pass`; conflicts are listed in
   `diagnostic` and `extensions.weight_journal.conflicts` (reported, not resolved).
3. `verify_chain` Err → `no_verdict` + `cause: broken_input`; `diagnostic` names
   the exact failing record index.
4. Empty journal → `no_verdict` + `cause: not_run`.

There is no `reject` mapping: a journal records evidence; refusing an edit is a
verdict-layer concern (the lane's `verdict-weight` candidate), not a journal one.

## Per-record runs (`adapter::record_runs`)

One CheckRun per journal record.

| verdict-log key | weight-journal source |
|---|---|
| `check` | record kind name: `write` / `restore` / `sync` |
| `tool`, `tool_version` | as above |
| `started_at` | `null` (the record itself is the event) |
| `ended_at` | RFC3339 of the record's HLC physical ms |
| `exit_code` | `null` |
| `status` | `pass` (the record exists and is structurally valid; chain status lives in the run record) |
| `cause` | `null` |
| `coverage` | `{checked, total, unit:"region_bytes"}` over this record's regions |
| `peak_mem_bytes` | `null` |
| `diagnostic` | `seq=… tensor=… actor=… quant=… regions=… prev=…` |
| `artifact` | `tensor:<16-hex tensor_id>` |
| `artifact_digest` | `sha256:<hex of new_digest>` — the stored-value digest of the write |
| `timeline` | single event `{at, event: kind, detail: seq/tensor/actor/quant/old/new}` |
| `extensions` | `weight_journal_record`: seq, tensor_id, actor, ts, quant_format, kind, old_digest, new_digest, prev_hash, record_hash, regions[] |

## Timestamps

`Record::ts` is an HLC-style word: 48-bit physical milliseconds in the high bits,
16-bit logical counter in the low bits; join semantics is word `max` (the
bare-lattice `MaxCell` discipline). RFC3339 rendering uses the physical component
at seconds resolution; sub-second digits are truncated (documented, deterministic).
Test vector: `1_700_000_000_000` ms → `2023-11-14T22:13:20Z`.

## What the adapter does not do

- It does not validate against a JSON Schema implementation (the crate has zero
  dependencies); the shape rules above are the contract.
- It does not sign or attest; wrap the encoding digest externally.
- It does not import the `verdict-log` crate; coupling is by documented shape only.
