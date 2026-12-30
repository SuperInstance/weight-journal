//! Merge law tests: commutativity, associativity, idempotence over
//! fixed-seed SplitMix64 journals. Every trial must produce 0 violations.

mod common;

use common::SplitMix64;
use weight_journal::{merge, merge_records};

/// Canonical byte encoding of a merged record set, for byte-identity checks.
fn bytes_of(m: &weight_journal::MergedJournal) -> Vec<u8> {
    m.to_vec()
}

#[test]
fn commutative_200_trials() {
    let mut rng = SplitMix64::new(0xC0FF_EE00_0000_0001);
    let mut violations = 0usize;
    for trial in 0..200usize {
        let na = 1 + rng.below(12) as usize;
        let nb = 1 + rng.below(12) as usize;
        let a = common::random_journal::<64>(&mut rng, &[1, 3], na);
        let b = common::random_journal::<64>(&mut rng, &[2, 4], nb);
        let ab = merge(&a, &b);
        let ba = merge(&b, &a);
        if ab.records() != ba.records()
            || ab.conflicts() != ba.conflicts()
            || ab.summary() != ba.summary()
            || bytes_of(&ab) != bytes_of(&ba)
        {
            violations += 1;
            eprintln!("commutativity violation at trial {}", trial);
        }
    }
    eprintln!("commutative: 200 trials, {} violations", violations);
    assert_eq!(violations, 0);
}

#[test]
fn associative_200_trials() {
    let mut rng = SplitMix64::new(0xA550_C15A_0000_0002);
    let mut violations = 0usize;
    for trial in 0..200usize {
        let n1 = 1 + rng.below(8) as usize;
        let n2 = 1 + rng.below(8) as usize;
        let n3 = 1 + rng.below(8) as usize;
        let a = common::random_journal::<32>(&mut rng, &[1], n1);
        let b = common::random_journal::<32>(&mut rng, &[2], n2);
        let c = common::random_journal::<32>(&mut rng, &[3], n3);
        let ra = a.iter().map(|s| s.record).collect::<Vec<_>>();
        let rb = b.iter().map(|s| s.record).collect::<Vec<_>>();
        let rc = c.iter().map(|s| s.record).collect::<Vec<_>>();
        // (a + b) + c
        let ab = merge_records(&ra, &rb);
        let abc = merge_records(ab.records(), &rc);
        // a + (b + c)
        let bc = merge_records(&rb, &rc);
        let abc2 = merge_records(&ra, bc.records());
        if abc.records() != abc2.records()
            || abc.conflicts() != abc2.conflicts()
            || abc.summary() != abc2.summary()
            || bytes_of(&abc) != bytes_of(&abc2)
        {
            violations += 1;
            eprintln!("associativity violation at trial {}", trial);
        }
    }
    eprintln!("associative: 200 trials, {} violations", violations);
    assert_eq!(violations, 0);
}

#[test]
fn idempotent_200_trials() {
    let mut rng = SplitMix64::new(0x1D3E_0000_0000_0003);
    let mut violations = 0usize;
    for trial in 0..200usize {
        let n = 1 + rng.below(10) as usize;
        let a = common::random_journal::<32>(&mut rng, &[1, 2], n);
        let ra = a.iter().map(|s| s.record).collect::<Vec<_>>();
        let aa = merge_records(&ra, &ra);
        // Merging a journal with itself must reproduce the journal's own
        // canonical summary and conflict set, byte for byte.
        let summary_a = a.summary();
        let conflicts_a = a.self_conflicts();
        if aa.summary() != summary_a || aa.conflicts() != conflicts_a {
            violations += 1;
            eprintln!("idempotence violation at trial {}", trial);
        }
        // And merging the merged set with itself again is a fixed point.
        let aaa = merge_records(aa.records(), &ra);
        if aaa.summary() != summary_a || aaa.records() != aa.records() {
            violations += 1;
            eprintln!("fixed-point violation at trial {}", trial);
        }
    }
    eprintln!("idempotent: 200 trials, {} violations", violations);
    assert_eq!(violations, 0);
}

#[test]
fn merged_records_are_chain_valid_per_record() {
    // Every merged record must still digest to its own content: the merge
    // never rewrites record bytes, so per-record tamper checks survive.
    let mut rng = SplitMix64::new(0xC4A1_E000_0000_0004);
    let a = common::random_journal::<32>(&mut rng, &[1], 5);
    let b = common::random_journal::<32>(&mut rng, &[2], 5);
    let m = merge(&a, &b);
    assert!(m.verify().is_ok());
    let bytes = m.to_vec();
    let decoded = weight_journal::MergedJournal::from_bytes(&bytes).unwrap();
    assert_eq!(decoded.records(), m.records());
    assert_eq!(decoded.conflicts(), m.conflicts());
}
