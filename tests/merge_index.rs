//! Differential merge: the selected scan must match a quadratic reference.
//! Counts 128, 129, and 160. Denominators are printed.

mod common;

use common::SplitMix64;
use weight_journal::record::{Kind, QuantFormat, Record, Region, MAX_REGIONS, RECORD_BODY_LEN};
use weight_journal::{merge_records, MERGE_INDEX_THRESHOLD};

fn record(actor: u32, seq: u64, tensor: u64, offset: u64) -> Record {
    let mut regions = [Region::default(); MAX_REGIONS];
    regions[0] = Region::new(offset, 16).unwrap();
    Record {
        seq,
        tensor_id: tensor,
        regions,
        region_count: 1,
        old_digest: common::digest_of(actor as u8),
        new_digest: common::digest_of(seq as u8),
        quant_format: QuantFormat::Q8_0,
        actor,
        ts: 1_700_000_000_000 + seq,
        prev_hash: [0; 32],
        kind: Kind::Write,
    }
}

/// Independent quadratic reference: same pair rule as the published scan.
fn quadratic_conflicts(records: &[Record]) -> Vec<weight_journal::Conflict> {
    let mut bodies = Vec::with_capacity(records.len());
    for r in records {
        let mut body = [0u8; RECORD_BODY_LEN];
        r.write_body(&mut body).unwrap();
        bodies.push(body);
    }
    let mut out = Vec::new();
    for i in 1..records.len() {
        let (l, r) = (&records[i - 1], &records[i]);
        if l.actor == r.actor && l.seq == r.seq && bodies[i - 1] != bodies[i] {
            out.push(weight_journal::Conflict {
                kind: weight_journal::ConflictKind::LaneDivergence,
                tensor_id: l.tensor_id,
                left_actor: l.actor,
                left_seq: l.seq,
                left_offset: l.regions[0].offset,
                left_len: l.regions[0].len,
                right_actor: r.actor,
                right_seq: r.seq,
                right_offset: r.regions[0].offset,
                right_len: r.regions[0].len,
            });
        }
    }
    for i in 0..records.len() {
        for j in (i + 1)..records.len() {
            let (l, r) = (&records[i], &records[j]);
            if l.actor == r.actor || l.tensor_id != r.tensor_id {
                continue;
            }
            if let Some(conflict) = first_overlap(l, r) {
                out.push(conflict);
            }
        }
    }
    out.sort_by(|x, y| {
        (
            x.tensor_id,
            x.kind as u8,
            x.left_actor,
            x.left_seq,
            x.right_actor,
            x.right_seq,
            x.left_offset,
            x.left_len,
            x.right_offset,
            x.right_len,
        )
            .cmp(&(
                y.tensor_id,
                y.kind as u8,
                y.left_actor,
                y.left_seq,
                y.right_actor,
                y.right_seq,
                y.left_offset,
                y.left_len,
                y.right_offset,
                y.right_len,
            ))
    });
    out
}

fn first_overlap(l: &Record, r: &Record) -> Option<weight_journal::Conflict> {
    for li in 0..l.region_count as usize {
        for ri in 0..r.region_count as usize {
            let lr = &l.regions[li];
            let rr = &r.regions[ri];
            if lr.overlaps(rr) {
                return Some(weight_journal::Conflict {
                    kind: weight_journal::ConflictKind::RegionOverlap,
                    tensor_id: l.tensor_id,
                    left_actor: l.actor,
                    left_seq: l.seq,
                    left_offset: lr.offset,
                    left_len: lr.len,
                    right_actor: r.actor,
                    right_seq: r.seq,
                    right_offset: rr.offset,
                    right_len: rr.len,
                });
            }
        }
    }
    None
}

fn lanes(count: usize, seed: u64) -> (Vec<Record>, Vec<Record>) {
    let mut rng = SplitMix64::new(seed);
    let left_n = count / 2;
    let right_n = count - left_n;
    let mut left = Vec::new();
    let mut right = Vec::new();
    for seq in 0..left_n as u64 {
        let tensor = 100 + rng.below(7);
        let offset = rng.below(48);
        left.push(record(1, seq, tensor, offset));
    }
    for seq in 0..right_n as u64 {
        let tensor = 100 + rng.below(7);
        let offset = rng.below(48);
        right.push(record(2, seq, tensor, offset));
    }
    (left, right)
}

fn check_count(count: usize, seed: u64) {
    let (left, right) = lanes(count, seed);
    let merged = merge_records(&left, &right);
    assert_eq!(
        merged.records().len(),
        count,
        "fixture must keep {count} distinct records"
    );
    let reference = quadratic_conflicts(merged.records());
    let path = if merged.records().len() <= MERGE_INDEX_THRESHOLD {
        "quadratic"
    } else {
        "indexed"
    };
    eprintln!(
        "merge differential: count {} path {} conflicts {}/{}",
        count,
        path,
        merged.conflicts().len(),
        reference.len()
    );
    assert_eq!(merged.conflicts(), reference.as_slice());
    let again = merge_records(&right, &left);
    assert_eq!(merged.to_vec(), again.to_vec());
    assert_eq!(merged.conflicts(), again.conflicts());
}

#[test]
fn threshold_is_the_frozen_ceiling() {
    assert_eq!(MERGE_INDEX_THRESHOLD, 128);
}

#[test]
fn count_128_matches_quadratic_reference() {
    check_count(128, 0x4D45_5247_0000_0080);
}

#[test]
fn count_129_matches_quadratic_reference() {
    check_count(129, 0x4D45_5247_0000_0081);
}

#[test]
fn count_160_matches_quadratic_reference() {
    check_count(160, 0x4D45_5247_0000_00A0);
}
