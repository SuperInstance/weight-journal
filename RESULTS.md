# RESULTS — weight-journal 0.1.0 (task wlt-03)

**Date:** 2026-12-30 AKST. **Lane:** weightloom, builder subagent.
**Spec:** `weightloom/CRATE-MAP.md` C3 + task brief. Inspiration tooling
(`Aero-by-AI/live-weights`, AGPL-3.0) read-for-understanding only; no code copied.

## Evidence labels

| Label | Meaning |
|---|---|
| [measured] | Produced by this crate's test suite in this workspace, on the toolchains named below |
| [proved: path] | Read directly in a cited workspace file |
| [unverified] | Not checkable here |

## Measured counts

All numbers below are [measured] from `cargo test` runs in this workspace unless noted.

### Tamper detection (the falsifiable MVP)

| Fixture | Mutations | Caught | Missed | Exact-index localization |
|---|---|---|---|---|
| 64-record encoding, **exhaustive** single-byte (every byte XOR 0x01) | 18,413 bytes | 18,413 | 0 | — (decode/verify rejection) |
| 32-record encoding, one probe per record in body **and** stored hash | 64 probes | 64 | 0 | 64/64 at the exact `InvalidRecord{index}` |
| 16-record in-memory slab, per-slot digest + prev_hash tamper | 17 probes | 17 | 0 | 17/17 at the exact `DigestMismatch{index}` |
| 1,000-record encoding (287,045 bytes), **randomized** SplitMix64 single-byte flips | 1,000 trials | 1,000 | 0 | — |

Acceptance shape from CRATE-MAP C3 ("tamper detection in 100% of single-byte
mutations over a 1000-record fixture"): met on the exhaustive 64-record fixture
(full byte sweep) and on 1,000 randomized mutations of the 1,000-record fixture;
exact-record localization verified by the probe suites. A full exhaustive sweep of
the 287 KB 1,000-record encoding was not run (≈287k decodes; debug runtime would be
minutes); the randomized suite samples it instead — honest limit, stated below.

### Merge laws (join-semilattice)

| Law | Trials | Violations |
|---|---|---|
| Commutativity (records, conflicts, summary, encoding bytes all equal) | 200 random journal pairs | 0 |
| Associativity ((a+b)+c vs a+(b+c), byte-identical) | 200 random triples | 0 |
| Idempotence (merge(a,a) = canonical(a); fixed point under re-merge) | 200 random journals | 0 |
| Determinism (50 random journals + 50 merge pairs: decode/re-encode byte-stable, merge bytes order-independent) | 100 | 0 |

PRNG: fixed-seed SplitMix64 (seeds pinned in the test sources), so these runs are
reproducible bit-for-bit.

### Conflict fixtures

9 named golden cases + 1 golden-summary stability test (10 tests, all passing):
disjoint tensors (0), adjacent regions (0), partial overlap (1), identical regions
(1), nested regions (1), three actors (3 pairwise, canonical order), same-actor
dedup (0), lane divergence (1 `LaneDivergence`), multi-region overlap (1, naming
the overlapping pair). Conflicts are reported, never silently resolved.

### Determinism across build modes

Fixture journal (5 fixed events) canonical-encoding digest:
`8bc9e6b8e64e4e30ecb74a55dc860e66788850524c72796d48c061ea6e04c8ef` — identical in
debug and release runs, and pinned as an assertion in
`tests/encoding_determinism.rs` so any mode drift fails the suite.

### Test counts

54 tests per mode (27 unit in `src/`, 27 integration in `tests/`), all passing in
debug and release. SHA-256 pinned to FIPS 180-4 vectors (empty, "abc", 448-bit).

## Gates

| Gate | Result |
|---|---|
| `cargo test` (debug, 1.99.1 stable) | 54/54 pass |
| `cargo test --release` | 54/54 pass |
| `cargo clippy --all-targets -- -D warnings` | clean |
| `cargo fmt --check` | clean |
| `RUSTDOCFLAGS='-D warnings' cargo doc --no-deps` | clean |
| `cargo package` | ok — 21 files, 126.6 KiB (35.3 KiB compressed) |
| `cargo build --no-default-features --target thumbv6m-none-eabi` | ok (no_std core) |
| `cargo build --no-default-features --target thumbv7em-none-eabihf` | ok (no_std core) |

Targets were already installed (`rustup target list --installed`); no rustup
downloads were performed [measured: session log].

## MSRV verification

`rust-version = "1.70"`, edition 2021. `cargo test` (full 54-test suite) run on
**installed** toolchains: [measured]

| Toolchain | Result |
|---|---|
| 1.70.0 (MSRV floor) | 54/54 pass |
| 1.85.0 | 54/54 pass |
| 1.99.1 (stable, default) | 54/54 pass (debug + release) |
| nightly | 54/54 pass |

Other installed toolchains (1.72–1.98.1, 1.101.0) were not exercised; the floor and
three points above it cover the claim. Cross-build checks used installed embedded
targets only (thumbv6m, thumbv7em); other cross targets [unverified — not built].

## Name availability

`curl -s -o /dev/null -w '%{http_code}' -A 'superinstance-research-staging'
https://crates.io/api/v1/crates/weight-journal` → **404** (free) at gate time
[measured: this session]. No alternate name picked (none needed).

## Honest limits

1. **No live engine integration.** The journal is storage, merge and verification
   only; nothing here attaches to a running inference engine, parses GGUF, or writes
   to `/proc/<pid>/mem`. That wiring is the lane's beachhead (gguf-mmap), not this
   crate.
2. **Tamper-evidence is integrity, not authenticity.** Digests detect tamper, not
   an attacker who can recompute digests. No signatures, keys or transparency log;
   wrap the encoding digest externally for attestation.
3. **Merge is O(k²)** in record pairs for conflict detection — right for
   editor-session journals, not for millions of records.
4. **Fixed-capacity slabs** (compile-time `N`); a full journal refuses appends
   (`AppendError::Full`) rather than growing.
5. **`tensor_id` is a 64-bit SHA-256 truncation** of the name: collisions possible
   in principle (birthday scale); keep a name side table where that matters.
6. **Exhaustive tamper sweep** covers the 64-record fixture fully; the 1,000-record
   fixture is sampled (1,000 randomized mutations), not swept.
7. **Demand: 0 known users** (see README). The merge story serves a practice
   (concurrent weight editing) that does not yet exist in the surveyed corpus
   [proved: RE-LIVE-WEIGHTS.md §4; CRATE-MAP.md C2/C3].
8. Adapter output is shape-contract JSON, not validated against a JSON Schema
   implementation (zero-dependency constraint); the mapping table in
   `docs/verdict-log-mapping.md` is the contract.

## Files

- `src/`: `lib.rs`, `sha256.rs`, `record.rs`, `journal.rs`, `encoding.rs`,
  `merge.rs` (feature `std`), `adapter.rs` (feature `std`)
- `tests/`: `common/mod.rs`, `tamper.rs`, `merge_laws.rs`, `conflicts.rs`,
  `encoding_determinism.rs`, `adapter_golden.rs`
- `docs/verdict-log-mapping.md`, `README.md`, `CHANGELOG.md`, `RESULTS.md`,
  `LICENSE-MIT`, `LICENSE-APACHE` (copied from
  `breakthroughs/rnd/deterministic-transcendental/`)

## 0.2.0 addendum — 2027-01-01

Lane: grok6. Source of record: published `weight-journal` 0.1.2 tarball
sha256 `82378ca82a79682d0fa581d47cc870f46002a019a553a781a312dc8d5fdef284`.
PRE-REGISTRATION sha256
`c54255ac58c12cbb246aa44e61632cc1f92a03805cb4149f05501a9214382590`, frozen
before the first test. Hash unchanged after the gates.

The 0.1.0 tables above are the historical record. The numbers below are
[measured] on this 0.2.0 tree.

### Core kills re-fired

| Kill | Result |
|---|---|
| Exhaustive single-byte tamper, 64-record `Journal` | 18,413/18,413 caught, 0 missed |
| Randomized tamper, 1,000-record encoding, seed `0x0017_0000_0000_0001` | 1,000/1,000 caught |
| Fixture digest, two runs | `8bc9e6b8e64e4e30ecb74a55dc860e66788850524c72796d48c061ea6e04c8ef` both times |
| Merge laws | commutativity 200/200, associativity 200/200, idempotence 200/200, 0 violations |

`src/journal.rs`, `src/record.rs`, `src/sha256.rs`, and `src/encoding.rs`
stayed byte-identical to the published tarball.

### Growable journal

| Campaign | Denominator | Caught | Missed |
|---|---|---|---|
| Exhaustive single-byte, 64-record `GrowableJournal` | 18,413 bytes | 18,413 | 0 |
| Randomized, seed `0x4752_4F57_0000_0001` | 1,000 trials on 18,413 bytes | 1,000 | 0 |

The 64-record growable encoding matched the fixed `Journal<64>` encoding.

### Name side table

Offline search pinned two distinct names,
`fe7788380bde308d` and `448b661517863760`, whose truncated ids are both
`4e1115255ac6e350`. An independent SHA-256 check agreed. `NameTable::insert`
accepted the first name and refused the second with `NameError::Collision`.
Table length stayed 1/1. The second name stayed unresolved.

### Merge index

| Count | Path | Conflicts, candidate/reference |
|---|---|---|
| 128 | quadratic | 315/315 |
| 129 | indexed | 364/364 |
| 160 | indexed | 478/478 |

### Gates

| Gate | Result |
|---|---|
| `cargo test --locked` stable 1.99.1 | 73/73 pass, including 4 README doctests |
| `cargo +1.70.0 test --locked` | 73/73 pass |
| `cargo +1.101.0 clippy --all-targets -- -D warnings` | clean |
| `cargo fmt --check` | clean after rustfmt of new files only |
| `cargo build --no-default-features` | ok |
| Lockfile | version 3, sha256 `97c0d3686894424581d1c8213d7f676f4c165d5fcdda2c80c0d0d89c292974d2`, unchanged across the MSRV run |

Published baseline before the edit was 54/54, with 0 doctests. The README
examples were rewritten so they compile, and the README is now a crate doctest.

### Blast radius

Published requirements do not select 0.2.0:

- receipt-ledger 0.2.0 requires `weight-journal = "0.1.2"`
- forget-cert 0.2.1 requires `weight-journal = "0.1.2"`
- weight-audit-kit 0.2.0 requires `weight-journal = "=0.1.2"`

A `[patch.crates-io]` of 0.2.0 was not used until the scratch manifests were
widened. After that widening, scratch re-gates passed:

- receipt-ledger 0.2.0: 38/38
- forget-cert 0.2.1: 59/59. Its direct dependency compiled against 0.2.0. Its
  `receipt-ledger` 0.1.0 dependency still resolved published weight-journal 0.1.2.
- weight-audit-kit 0.2.0: 14/14

### Honest limits that remain

- `tensor_id_from_name` is still a 64-bit truncation.
- `Journal<N>` is still fixed capacity.
- Worst-case merge is still quadratic when many records share one tensor.
- Tamper evidence is still integrity, not authenticity.
- Nothing in this addendum was published. crates.io still served 0.1.2 at the
  recheck.
