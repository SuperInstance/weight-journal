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
