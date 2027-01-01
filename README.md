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
  the merge, the verdict-log adapter, a growable journal, and a name side table.
- SHA-256 implemented from FIPS 180-4 (public standard); unit-pinned vectors.
- MSRV: 1.70 (verified; see `RESULTS.md`).

## What is in the box

| Module | What it does |
|---|---|
| `record` | Fixed-size `Record` (≤8 regions), `Region`, `QuantFormat` (F32/F16/Q4_0/Q4_1/Q4_K/Q5_0/Q5_1/Q8_0/Q8_1), `Kind` (Write/Restore/Sync), `Hlc` (join = `max`), `tensor_id_from_name` |
| `journal` | `Journal<N>`: checked-capacity append, `verify_chain` failing at the exact tampered record index |
| `growable` | `GrowableJournal` (`std`): the same chain and the same `WLJN` bytes, without a compile-time capacity |
| `names` | `NameTable` (`std`): binds a full tensor name to its truncated id and refuses a second name that would share that id |
| `encoding` | Canonical bytes: magic `WLJN`, version 1, big-endian fixed layout; one valid byte string per journal |
| `merge` | Join-semilattice merge of concurrent journals: commutative, associative, idempotent; same-tensor region overlaps between actors are reported as conflicts, never resolved. Record counts above 128 use a tensor-id index; the conflict set stays the same |
| `adapter` | Maps a journal run onto the `verdict-log/run/v1` record shape without depending on that crate; mapping table in `docs/verdict-log-mapping.md` |

## Quick start

```rust
use weight_journal::record::{Hlc, Kind, QuantFormat, Region};
use weight_journal::Journal;

let old_digest = [1u8; 32];
let new_digest = [2u8; 32];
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

A journal that must grow past a chosen slab uses `GrowableJournal`. The bytes
match a fixed journal that holds the same records:

```rust
use weight_journal::record::{Kind, QuantFormat, Region};
use weight_journal::{GrowableJournal, Journal};

let mut grow = GrowableJournal::new();
let mut slab = Journal::<4>::new();
grow.append(11, &[Region::new(0, 16).unwrap()], [1; 32], [2; 32], QuantFormat::F32, 7, 1000, Kind::Write).unwrap();
slab.append(11, &[Region::new(0, 16).unwrap()], [1; 32], [2; 32], QuantFormat::F32, 7, 1000, Kind::Write).unwrap();
assert_eq!(grow.to_vec(), slab.to_vec());
assert_eq!(grow.len(), 1);
```

Names stay outside the encoding. The side table refuses a colliding second name
instead of binding two tensors to one id:

```rust
use weight_journal::NameTable;

let mut names = NameTable::new();
let id = names.insert(b"blk.0.attn_q.weight").unwrap();
assert_eq!(names.name_of(id).unwrap(), b"blk.0.attn_q.weight");
assert_eq!(names.insert(b"blk.0.attn_q.weight").unwrap(), id);
```

Merging two editors' journals:

```rust
use weight_journal::record::{Kind, QuantFormat, Region};
use weight_journal::{merge, Journal};

let mut journal_a = Journal::<8>::new();
let mut journal_b = Journal::<8>::new();
journal_a.append(10, &[Region::new(0, 16).unwrap()], [1; 32], [2; 32], QuantFormat::Q8_0, 1, 1000, Kind::Write).unwrap();
journal_b.append(20, &[Region::new(0, 16).unwrap()], [3; 32], [4; 32], QuantFormat::Q8_0, 2, 1000, Kind::Write).unwrap();
let m = merge(&journal_a, &journal_b);
for c in m.conflicts() {
    let _ = c; // reported, never silently resolved
}
assert!(m.conflicts().is_empty());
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

- `Journal<N>` is a fixed-capacity slab: it cannot grow beyond `N` (compile-time)
  and a full slab returns `AppendError::Full`. `GrowableJournal` lifts that bound
  under the `std` feature.
- `tensor_id` is a 64-bit truncation of the name's SHA-256. Collisions remain
  possible in principle. `NameTable` refuses a second distinct name that truncates
  to an id already bound; it does not widen the on-wire id, and the side table is
  not part of the `WLJN` bytes.
- Merge conflict detection is quadratic in the worst case, when many records share
  one tensor. Counts above 128 use a tensor-id index; counts at or below 128 keep
  the published quadratic scan. The index does not change the conflict set.
- Timestamps are caller-provided HLC words; the crate neither generates nor checks
  wall-clock correctness.

## Layout

- `docs/verdict-log-mapping.md` — field mapping table for the adapter
- `RESULTS.md` — measured counts, evidence, honest limits
- `LICENSE-MIT`, `LICENSE-APACHE`
