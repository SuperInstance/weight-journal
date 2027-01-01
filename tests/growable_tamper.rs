//! Growable-journal tamper campaign. Seeded. Denominators are printed.

mod common;

use common::SplitMix64;
use weight_journal::record::Region;
use weight_journal::{GrowableJournal, Journal};

fn fill_fixed<const N: usize>(count: usize) -> Journal<N> {
    let mut j = Journal::<N>::new();
    for i in 0..count {
        j.append(
            1000 + i as u64,
            &[Region::new(i as u64 * 16, 32).unwrap()],
            common::digest_of(i as u8),
            common::digest_of((i ^ 0x40) as u8),
            weight_journal::QuantFormat::Q8_0,
            7,
            1_700_000_000_000 + i as u64,
            weight_journal::Kind::Write,
        )
        .unwrap();
    }
    j
}

fn fill_growable(count: usize) -> GrowableJournal {
    let mut j = GrowableJournal::new();
    for i in 0..count {
        j.append(
            1000 + i as u64,
            &[Region::new(i as u64 * 16, 32).unwrap()],
            common::digest_of(i as u8),
            common::digest_of((i ^ 0x40) as u8),
            weight_journal::QuantFormat::Q8_0,
            7,
            1_700_000_000_000 + i as u64,
            weight_journal::Kind::Write,
        )
        .unwrap();
    }
    j
}

#[test]
fn growable_encoding_matches_fixed_fixture() {
    const COUNT: usize = 64;
    let fixed = fill_fixed::<COUNT>(COUNT);
    let grow = fill_growable(COUNT);
    assert_eq!(grow.to_vec(), fixed.to_vec());
    assert!(grow.verify_chain().is_ok());
}

#[test]
fn growable_exhaustive_single_byte_tamper_64_records() {
    const COUNT: usize = 64;
    let j = fill_growable(COUNT);
    let bytes = j.to_vec();
    let mut caught = 0usize;
    let mut missed = 0usize;
    for i in 0..bytes.len() {
        let mut t = bytes.clone();
        t[i] ^= 0x01;
        match GrowableJournal::from_bytes(&t) {
            Err(_) => caught += 1,
            Ok(decoded) => {
                if decoded.verify_chain().is_ok() {
                    missed += 1;
                    eprintln!("MISSED byte {}", i);
                } else {
                    caught += 1;
                }
            }
        }
    }
    eprintln!(
        "growable exhaustive: {} bytes, {} caught, {} missed",
        bytes.len(),
        caught,
        missed
    );
    assert_eq!(missed, 0, "growable tamper detection must be 100%");
    assert_eq!(caught, bytes.len());
}

#[test]
fn growable_randomized_tamper_seeded() {
    const COUNT: usize = 64;
    let j = fill_growable(COUNT);
    let bytes = j.to_vec();
    let mut rng = SplitMix64::new(0x4752_4F57_0000_0001);
    let trials = 1000usize;
    let mut caught = 0usize;
    for _ in 0..trials {
        let idx = rng.below(bytes.len() as u64) as usize;
        let flip = 1u8 << rng.below(8);
        let mut t = bytes.clone();
        t[idx] ^= flip;
        let detected = match GrowableJournal::from_bytes(&t) {
            Err(_) => true,
            Ok(decoded) => decoded.verify_chain().is_err(),
        };
        if detected {
            caught += 1;
        } else {
            eprintln!("MISSED byte {}", idx);
        }
    }
    eprintln!(
        "growable randomized: {} trials on {} bytes, {} caught",
        trials,
        bytes.len(),
        caught
    );
    assert_eq!(caught, trials, "growable tamper detection must be 100%");
}

#[test]
fn two_encodings_of_the_same_growable_journal_match() {
    let a = fill_growable(64).to_vec();
    let b = fill_growable(64).to_vec();
    assert_eq!(a, b);
    let fixed = fill_fixed::<64>(64).to_vec();
    assert_eq!(a, fixed);
}
