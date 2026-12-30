//! Shared test helpers: fixed-seed SplitMix64 PRNG and random journal builders.

#![allow(dead_code)]

use weight_journal::record::{Hlc, Kind, QuantFormat, Record, Region, MAX_REGIONS};
use weight_journal::sha256::sha256;
use weight_journal::{Journal, DEFAULT_CAPACITY};

/// Fixed-seed SplitMix64: deterministic across debug/release and platforms.
pub struct SplitMix64(u64);

impl SplitMix64 {
    /// New generator from a seed.
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Next 64-bit output.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform value in `0..n` (n > 0).
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }

    /// Uniform value in `lo..hi` (lo < hi).
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo)
    }
}

/// Tensor-id pool used by random builders (small pool so conflicts happen).
pub const TENSOR_POOL: [u64; 4] = [1001, 2002, 3003, 4004];

/// Deterministic digest for a tag byte.
pub fn digest_of(tag: u8) -> [u8; 32] {
    sha256(&[tag])
}

/// Random region set for a record: 1..=3 regions, offsets 0..512, lens 1..64.
pub fn random_regions(rng: &mut SplitMix64, out: &mut [Region; MAX_REGIONS]) -> usize {
    let count = 1 + rng.below(3) as usize;
    *out = [Region::default(); MAX_REGIONS];
    for slot in out.iter_mut().take(count) {
        let offset = rng.range(0, 512);
        let len = rng.range(1, 64);
        *slot = Region::new(offset, len).unwrap();
    }
    count
}

/// Random record for lane `actor` at position `seq`.
pub fn random_record(rng: &mut SplitMix64, actor: u32, seq: u64) -> Record {
    let mut regions = [Region::default(); MAX_REGIONS];
    let count = random_regions(rng, &mut regions);
    let quant = QuantFormat::ALL[rng.below(QuantFormat::ALL.len() as u64) as usize];
    let kind = Kind::ALL[rng.below(3) as usize];
    let ts = Hlc::new(1_700_000_000_000 + rng.range(0, 1000), rng.below(16) as u16).unwrap();
    Record {
        seq,
        tensor_id: TENSOR_POOL[rng.below(TENSOR_POOL.len() as u64) as usize],
        regions,
        region_count: count as u8,
        old_digest: digest_of(seq as u8 ^ 0x11),
        new_digest: digest_of((seq ^ 7) as u8),
        quant_format: quant,
        actor,
        ts: ts.0,
        prev_hash: digest_of(seq as u8),
        kind,
    }
}

/// Random journal: `n` records over the given actors, capacity `N`.
pub fn random_journal<const N: usize>(
    rng: &mut SplitMix64,
    actors: &[u32],
    n: usize,
) -> Journal<N> {
    let mut journal = Journal::<N>::new();
    for seq in 0..n {
        let actor = actors[rng.below(actors.len() as u64) as usize];
        push_record(&mut journal, actor, seq as u64, rng);
    }
    journal
}

/// Append one random record through the public API.
pub fn push_record<const N: usize>(
    journal: &mut Journal<N>,
    actor: u32,
    _seq: u64,
    rng: &mut SplitMix64,
) {
    let tensor_id = TENSOR_POOL[rng.below(TENSOR_POOL.len() as u64) as usize];
    let mut regions = [Region::default(); MAX_REGIONS];
    let count = random_regions(rng, &mut regions);
    let quant = QuantFormat::ALL[rng.below(QuantFormat::ALL.len() as u64) as usize];
    let kind = Kind::ALL[rng.below(3) as usize];
    let ts = Hlc::new(1_700_000_000_000 + rng.range(0, 1000), rng.below(16) as u16)
        .unwrap()
        .0;
    let old = digest_of(rng.below(256) as u8);
    let new = digest_of(rng.below(256) as u8 ^ 0x55);
    journal
        .append(
            tensor_id,
            &regions[..count],
            old,
            new,
            quant,
            actor,
            ts,
            kind,
        )
        .expect("capacity respected");
}

/// Default-capacity journal helper for tests that do not care about size.
pub fn small_journal(rng: &mut SplitMix64, actors: &[u32], n: usize) -> Journal<DEFAULT_CAPACITY> {
    random_journal::<DEFAULT_CAPACITY>(rng, actors, n)
}
