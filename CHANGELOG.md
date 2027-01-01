# Changelog

All notable changes to this project will be documented in this file.

## 0.2.0 — 2027-01-01

### Added

- `GrowableJournal` under the default `std` feature: the same chain rules and
  the same `WLJN` bytes as `Journal<N>`, without a compile-time capacity.
  `Journal<N>` is unchanged and still returns `AppendError::Full`.
- `NameTable` under `std`: binds a full tensor name to `tensor_id_from_name`
  and refuses a second distinct name that truncates to an id already bound.
  The on-wire id stays 64 bits. The side table is not part of the encoding.
- Merge conflict detection for deduplicated record counts above 128 uses a
  tensor-id index. Counts at or below 128 keep the published quadratic scan.
  The index emits the same conflict vector and the same merged bytes.

### Notes

- Published consumers pin `weight-journal` `0.1.2` or `=0.1.2`. Those
  requirements do not select `0.2.0`.
- MSRV remains 1.70. The lockfile stays version 3.

## 0.1.2 — 2026-12-30

### Fixed

- clippy 1.101 drift: needless_range_loop rewrite, behavior-preserving.
  `src/record.rs` now iterates `self.regions` directly instead of indexing it
  with a range loop. The canonical record encoding — and therefore the pinned
  fixture digest
  `8bc9e6b8e64e4e30ecb74a55dc860e66788850524c72796d48c061ea6e04c8ef` — is
  unchanged.

### Changed

- The published manifest is the human `Cargo.toml`; `repository`,
  `homepage` and `documentation` values are unchanged and `.github/` is now
  excluded from the package. No behaviour change beyond the rewrite above.

## 0.1.0 — 2026-12-30

### Added

- `record`: fixed-size `Record` (seq, tensor_id, ≤8 regions, old/new SHA-256
digests, `QuantFormat` F32/F16/Q4_0/Q4_1/Q4_K/Q5_0/Q5_1/Q8_0/Q8_1, actor, HLC
`ts`, `prev_hash`, `Kind` Write/Restore/Sync); `tensor_id_from_name`; `Hlc` with
`max` join semantics.
- `journal`: `Journal<N>` fixed-capacity append-only slab; `verify_chain` localizes
any single-byte tamper to the exact record index.
- `sha256`: streaming SHA-256 from FIPS 180-4, no heap; pinned test vectors.
- `encoding`: canonical byte encoding, magic `WLJN` + version 1; `encoding_digest`.
- `merge` (feature `std`): join-semilattice merge of concurrent journals;
commutative/associative/idempotent; deterministic conflict set (region overlaps
across actors, lane divergence) reported, never resolved.
- `adapter` (feature `std`): `verdict-log/run/v1`-shaped run and per-record JSON;
mapping table in `docs/verdict-log-mapping.md`; no dependency on verdict-log.
- Test suite: exhaustive + randomized tamper detection, merge-law property tests
over fixed-seed SplitMix64, 9 golden conflict fixtures, cross-mode determinism
fixture digest.

### Notes

- MSRV 1.70, verified on installed toolchains (see RESULTS.md).
- Zero dependencies; `#![forbid(unsafe_code)]`.
