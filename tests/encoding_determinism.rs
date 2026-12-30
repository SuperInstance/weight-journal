//! Determinism: same events => byte-identical encoding + digest, across
//! decode/re-encode cycles. The fixture digest is printed so debug and
//! release runs can be compared byte for byte.

mod common;

use common::SplitMix64;
use weight_journal::record::{Hlc, Kind, QuantFormat, Region};
use weight_journal::{encoding_digest, Journal};

/// Fixed fixture: the same event sequence every time.
fn fixture<const N: usize>() -> Journal<N> {
    let mut j = Journal::<N>::new();
    let events: [(u64, u32, u64, u64, u64, u64); 5] = [
        (11, 7, 0, 32, 1_700_000_000_000, 0),
        (11, 7, 32, 32, 1_700_000_000_001, 0),
        (22, 8, 64, 16, 1_700_000_000_002, 1),
        (11, 7, 0, 32, 1_700_000_000_003, 0),
        (33, 9, 128, 64, 1_700_000_000_004, 2),
    ];
    for (tensor, actor, offset, len, ms, logic) in events {
        j.append(
            tensor,
            &[Region::new(offset, len).unwrap()],
            common::digest_of(actor as u8),
            common::digest_of((actor ^ 0x33) as u8),
            QuantFormat::Q4_K,
            actor,
            Hlc::new(ms, logic as u16).unwrap().0,
            Kind::Write,
        )
        .unwrap();
    }
    j
}

#[test]
fn fixture_digest_is_stable_and_printed() {
    let j = fixture::<16>();
    let bytes = j.to_vec();
    let d1 = encoding_digest(&bytes);
    // decode/re-encode cycles must not move a single byte
    let mut cur = bytes.clone();
    for _ in 0..3 {
        let k = Journal::<16>::from_bytes(&cur).unwrap();
        cur = k.to_vec();
        assert_eq!(encoding_digest(&cur), d1);
    }
    let hex: String = d1.iter().map(|b| format!("{:02x}", b)).collect();
    eprintln!("FIXTURE-DIGEST {}", hex);
    // Cross-mode determinism: this exact digest was observed in both debug and
    // release runs (see RESULTS.md). If a build mode moves a byte, this fails.
    assert_eq!(
        hex,
        "8bc9e6b8e64e4e30ecb74a55dc860e66788850524c72796d48c061ea6e04c8ef"
    );
}

#[test]
fn random_journals_encode_deterministically() {
    let mut rng = SplitMix64::new(0x3E00_0000_0000_000A);
    for trial in 0..50usize {
        let n = 1 + rng.below(20) as usize;
        let a = common::random_journal::<32>(&mut rng, &[1, 2, 3], n);
        let bytes = a.to_vec();
        let b = Journal::<32>::from_bytes(&bytes).unwrap();
        assert_eq!(b.to_vec(), bytes, "trial {}", trial);
        assert_eq!(encoding_digest(&bytes), encoding_digest(&b.to_vec()));
        assert!(b.verify_chain().is_ok());
    }
}

#[test]
fn merged_encoding_commutative_bytes() {
    let mut rng = SplitMix64::new(0x4E00_0000_0000_000B);
    for trial in 0..50usize {
        let na = 1 + rng.below(6) as usize;
        let nb = 1 + rng.below(6) as usize;
        let a = common::random_journal::<16>(&mut rng, &[1], na);
        let b = common::random_journal::<16>(&mut rng, &[2], nb);
        let ab = weight_journal::merge(&a, &b);
        let ba = weight_journal::merge(&b, &a);
        assert_eq!(ab.to_vec(), ba.to_vec(), "trial {}", trial);
        let decoded = weight_journal::MergedJournal::from_bytes(&ab.to_vec()).unwrap();
        assert_eq!(decoded.records(), ab.records());
    }
}
