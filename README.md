# weight-journal

**Claim (falsifiable):** any single-byte tamper in a canonical `weight-journal`
encoding is detected by verification at the exact record index — measured: 18,413 of
18,413 single-byte mutations caught on a 64-record fixture (100%) and 1,000 of 1,000
randomized mutations caught on a 1,000-record fixture, with 0 merge-law violations
over 600 random commutativity/associativity/idempotence trials. Threshold: detection
must be 100% and law violations must be 0; the test suite fails otherwise.

An append-only, hash-chained journal for live weight edits. When a tool edits the
weights of a running model, its write log becomes inspectable evidence: every record
names the tensor regions touched (stable id + byte ranges), the old and new digests,
the storage quantization format, the actor, a hybrid logical-clock timestamp, and the
previous record's hash.

- Zero external dependencies. `#![forbid(unsafe_code)]`.
- Core is `no_std` and heap-free (`--no-default-features`): fixed-size slab storage,
  buffer-based canonical encoding. Default feature `std` adds `Vec` conveniences,
  the merge, and the verdict-log adapter.
- SHA-256 implemented from FIPS 180-4 (public standard); unit-pinned vectors.
- MSRV: 1.70 (verified; see `RESULTS.md`).

## What is in the box

| Module | What it does |
|---|---|
| `record` | Fixed-size `Record` (≤8 regions), `Region`, `QuantFormat` (F32/F16/Q4_0/Q4_1/Q4_K/Q5_0/Q5_1/Q8_0/Q8_1), `Kind` (Write/Restore/Sync), `Hlc` (join = `max`), `tensor_id_from_name` |
| `journal` | `Journal<N>`: checked-capacity append, `verify_chain` failing at the exact tampered record index |
| `encoding` | Canonical bytes: magic `WLJN`, version 1, big-endian fixed layout; one valid byte string per journal |
| `merge` | Join-semilattice merge of concurrent journals: commutative, associative, idempotent; same-tensor region overlaps between actors are reported as conflicts, never resolved |
| `adapter` | Maps a journal run onto the `verdict-log/run/v1` record shape without depending on that crate; mapping table in `docs/verdict-log-mapping.md` |

## Quick start

```rust
use weight_journal::record::{Hlc, Kind, QuantFormat, Region};
use weight_journal::Journal;

let mut j = Journal::<64>::new();
j.append(
    weight_journal::tensor_id_from_name(b"blk.0.attn_q.weight"),
    &[Region::new(0, 32).unwrap()],
    old_digest, new_digest,
    QuantFormat::Q4_K, 7,
    Hlc::new(1_700_000_000_000, 0).unwrap().0,
    Kind::Write,
).unwrap();
assert!(j.verify_chain().is_ok());
let bytes = j.to_vec();               // canonical encoding
let k = Journal::<64>::from_bytes(&bytes).unwrap();
assert_eq!(k.to_vec(), bytes);
```

Merging two editors' journals:

```rust
let m = weight_journal::merge(&journal_a, &journal_b);
for c in m.conflicts() {
    // reported, never silently resolved
}
```

## Evidence labels

| Label | Meaning |
|---|---|
| [measured] | Numbers produced by this crate's own test suite in this workspace; see `RESULTS.md` |
| [proved: path] | Read directly in a cited file of this workspace |
| [unverified] | Not checkable here |

## Position against live-weights (read-only comparison)

The inspiration tooling is `Aero-by-AI/live-weights` (Python, AGPL-3.0), a panel that
edits the weights of a running inference engine in place [proved:
weightloom/RE-LIVE-WEIGHTS.md §1]. Its timeline view and `diario.jsonl` log record
*that* edits happened, but the per-run restore journal records how to put old bytes
back rather than the operation that produced new bytes, and it is bound to a single
engine identity, so it cannot serve as an audit trail [proved: RE-LIVE-WEIGHTS.md
§2.1 rows 2–3; weightloom/CRATE-MAP.md C3]. `weight-journal` fills exactly that gap:
a chained, format-neutral, mergeable write log that survives engine identity changes.
The comparison is read-for-understanding only; no code was copied (see below).

## What it is for

An audit layer for live weight editing. Every tensor write becomes a hash-chained
record, so a journal answers *what changed, in which order, by which actor* even if
the writer disagrees with the reader later. Concurrent journals from different actors
merge deterministically and report region conflicts instead of silently resolving them.
It is the same practice as a live-editor's write timeline, with a chained, verifiable
record instead of an append-anyway log — designed as the evidence substrate for merge,
verdict, and replay tooling around model-weight state.

## Clean-room note

`Aero-by-AI/live-weights` is AGPL-3.0 and was read for understanding only. No code
was copied from it into this crate. The hash-chained ledger pattern is the house
pattern of this workspace (chess-plato's public transcript; the quilt-way ledger);
SHA-256 is implemented from the FIPS 180-4 specification; GGUF format names are
public file-format facts. The merge algebra follows this workspace's own bare-lattice
`MaxCell` discipline (per-actor sequence, monotone max), lifted from cells to
journals. License: MIT OR Apache-2.0.

## What this crate is not

It does not touch a running engine, parse GGUF, or integrate with any live editor.
It is storage, merge and verification only. No signatures or transparency log: wrap
the encoding digest externally if attestation is needed.

## Limitations

- Fixed-capacity slabs: a journal cannot grow beyond `N` (compile-time).
- `tensor_id` is a 64-bit truncation of the name's SHA-256: collisions possible in
  principle; keep a name side table if you cannot tolerate one.
- Merge is O(k²) in record pairs (conflict detection); fine for editor-session
  journals, not for millions of records.
- Timestamps are caller-provided HLC words; the crate neither generates nor checks
  wall-clock correctness.

## Layout

- `docs/verdict-log-mapping.md` — field mapping table for the adapter
- `RESULTS.md` — measured counts, evidence, honest limits
- `LICENSE-MIT`, `LICENSE-APACHE`
