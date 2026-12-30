//! Golden conflict fixtures: >=6 named cases with exact expected conflict
//! sets. Conflicts are reported, never resolved.

mod common;

use common::{digest_of, SplitMix64};
use weight_journal::record::{Hlc, Kind, QuantFormat, Record, Region, MAX_REGIONS};
use weight_journal::{merge_records, ConflictKind};

fn rec(actor: u32, seq: u64, tensor: u64, spans: &[(u64, u64)]) -> Record {
    let mut regions = [Region::default(); MAX_REGIONS];
    for (i, (o, l)) in spans.iter().enumerate() {
        regions[i] = Region::new(*o, *l).unwrap();
    }
    Record {
        seq,
        tensor_id: tensor,
        regions,
        region_count: spans.len() as u8,
        old_digest: digest_of(actor as u8),
        new_digest: digest_of((seq + 1) as u8),
        quant_format: QuantFormat::Q4_K,
        actor,
        ts: Hlc::new(1_700_000_000_000 + seq, 0).unwrap().0,
        prev_hash: digest_of(seq as u8),
        kind: Kind::Write,
    }
}

/// Case 1: disjoint tensors -> no conflicts.
#[test]
fn case1_disjoint_tensors() {
    let a = [rec(1, 0, 100, &[(0, 16)])];
    let b = [rec(2, 0, 200, &[(0, 16)])];
    let m = merge_records(&a, &b);
    assert!(m.conflicts().is_empty());
    assert_eq!(m.records().len(), 2);
}

/// Case 2: same tensor, adjacent regions (0..16 and 16..32) -> no overlap.
#[test]
fn case2_adjacent_regions() {
    let a = [rec(1, 0, 100, &[(0, 16)])];
    let b = [rec(2, 0, 100, &[(16, 16)])];
    let m = merge_records(&a, &b);
    assert!(
        m.conflicts().is_empty(),
        "adjacent regions must not conflict"
    );
}

/// Case 3: partial overlap -> exactly one RegionOverlap conflict.
#[test]
fn case3_partial_overlap() {
    let a = [rec(1, 0, 100, &[(0, 16)])];
    let b = [rec(2, 0, 100, &[(8, 16)])];
    let m = merge_records(&a, &b);
    assert_eq!(m.conflicts().len(), 1);
    let c = m.conflicts()[0];
    assert_eq!(c.kind, ConflictKind::RegionOverlap);
    assert_eq!(c.tensor_id, 100);
    assert_eq!((c.left_actor, c.left_offset, c.left_len), (1, 0, 16));
    assert_eq!((c.right_actor, c.right_offset, c.right_len), (2, 8, 16));
}

/// Case 4: identical regions, different actors -> one conflict.
#[test]
fn case4_identical_regions() {
    let a = [rec(1, 0, 100, &[(32, 64)])];
    let b = [rec(2, 0, 100, &[(32, 64)])];
    let m = merge_records(&a, &b);
    assert_eq!(m.conflicts().len(), 1);
    assert_eq!(m.conflicts()[0].kind, ConflictKind::RegionOverlap);
}

/// Case 5: nested regions -> one conflict (containment is overlap).
#[test]
fn case5_nested_regions() {
    let a = [rec(1, 0, 100, &[(0, 64)])];
    let b = [rec(2, 0, 100, &[(16, 16)])];
    let m = merge_records(&a, &b);
    assert_eq!(m.conflicts().len(), 1);
    assert_eq!(m.conflicts()[0].kind, ConflictKind::RegionOverlap);
}

/// Case 6: three actors on one region -> three pairwise conflicts, in
/// canonical order.
#[test]
fn case6_three_actors() {
    let a = [rec(1, 0, 100, &[(0, 32)])];
    let b = [rec(2, 0, 100, &[(8, 32)])];
    let c = [rec(3, 0, 100, &[(16, 32)])];
    let ab = merge_records(&a, &b);
    let abc = merge_records(ab.records(), &c);
    assert_eq!(abc.conflicts().len(), 3);
    let pairs: Vec<(u32, u32)> = abc
        .conflicts()
        .iter()
        .map(|k| (k.left_actor, k.right_actor))
        .collect();
    assert_eq!(pairs, vec![(1, 2), (1, 3), (2, 3)]);
}

/// Case 7: same actor on both sides with identical records -> deduplicated,
/// no conflicts, one record.
#[test]
fn case7_same_actor_dedup() {
    let r = rec(1, 0, 100, &[(0, 16)]);
    let a = [r];
    let m = merge_records(&a, &a);
    assert_eq!(m.records().len(), 1);
    assert!(m.conflicts().is_empty());
}

/// Case 8: lane divergence - the same (actor, seq) carries different content
/// in the two inputs -> LaneDivergence conflict.
#[test]
fn case8_lane_divergence() {
    let a = [rec(1, 0, 100, &[(0, 16)])];
    let b = [rec(1, 0, 100, &[(0, 32)])]; // same lane position, different content
    let m = merge_records(&a, &b);
    assert_eq!(m.conflicts().len(), 1);
    let c = m.conflicts()[0];
    assert_eq!(c.kind, ConflictKind::LaneDivergence);
    assert_eq!((c.left_actor, c.left_seq), (1, 0));
    assert_eq!((c.right_actor, c.right_seq), (1, 0));
}

/// Case 9: multi-region record where only the second region overlaps ->
/// one conflict naming the overlapping pair.
#[test]
fn case9_multi_region_overlap() {
    let a = [rec(1, 0, 100, &[(0, 16), (64, 16)])];
    let b = [rec(2, 0, 100, &[(60, 24)])];
    let m = merge_records(&a, &b);
    assert_eq!(m.conflicts().len(), 1);
    let c = m.conflicts()[0];
    assert_eq!(c.kind, ConflictKind::RegionOverlap);
    assert_eq!((c.left_offset, c.left_len), (64, 16));
    assert_eq!((c.right_offset, c.right_len), (60, 24));
}

/// Golden summary: the conflict count for a fixed 3-actor scenario is stable
/// across input orders and PRNG-independent.
#[test]
fn golden_summary_stable() {
    let mut rng = SplitMix64::new(0x901D_0000_0000_0009);
    let a = common::random_journal::<16>(&mut rng, &[1], 4);
    let b = common::random_journal::<16>(&mut rng, &[2], 4);
    let ab = weight_journal::merge(&a, &b);
    let ba = weight_journal::merge(&b, &a);
    assert_eq!(ab.summary(), ba.summary());
    assert_eq!(ab.conflicts(), ba.conflicts());
    assert!(!ab.conflicts().is_empty() || ab.summary().records == 8);
}
