//! Merge of two concurrent journals as a join-semilattice over record sets.
//!
//! Each journal is one editor lane's append-only log. Merging does not
//! resolve anything: it takes the union of records (deduplicated by content),
//! orders them canonically by `(actor, seq, tensor_id, ts, body bytes)`, and
//! reports every cross-actor region overlap and every lane divergence as a
//! [`Conflict`]. Because the merged record set and the conflict set are pure
//! functions of the input record set, the merge is commutative, associative
//! and idempotent — the same discipline bare-lattice's `MaxCell` gives its
//! join cells (per-actor sequence, monotone max), lifted from cells to
//! journals.
//!
//! Records are preserved byte-for-byte: the merge never re-chains them. The
//! per-record chain digest stays meaningful, so a merged record set can
//! itself be encoded and tamper-checked ([`MergedJournal::verify`]).

use crate::journal::Journal;
use crate::record::{Record, RECORD_BODY_LEN};

/// Why two records conflict.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConflictKind {
    /// Different actors edited overlapping regions of the same tensor.
    RegionOverlap,
    /// The same `(actor, seq)` lane position carries different content in
    /// the two inputs.
    LaneDivergence,
}

/// One reported conflict. Conflicts are data, never silently resolved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Conflict {
    /// Conflict classification.
    pub kind: ConflictKind,
    /// Tensor both records touch (for `LaneDivergence`, the left record's).
    pub tensor_id: u64,
    /// Left record's actor.
    pub left_actor: u32,
    /// Left record's lane sequence.
    pub left_seq: u64,
    /// Left record's first overlapping region offset (right record's for
    /// `LaneDivergence`: its first region).
    pub left_offset: u64,
    /// Left record's first overlapping region length.
    pub left_len: u64,
    /// Right record's actor.
    pub right_actor: u32,
    /// Right record's lane sequence.
    pub right_seq: u64,
    /// Right record's first overlapping region offset.
    pub right_offset: u64,
    /// Right record's first overlapping region length.
    pub right_len: u64,
}

/// Order-independent summary of a merged record set. Two inputs merge to the
/// same summary iff their record sets and conflict sets are identical.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MergeSummary {
    /// Number of unique records.
    pub records: usize,
    /// Number of reported conflicts.
    pub conflicts: usize,
    /// Distinct actor ids.
    pub actors: usize,
    /// Distinct tensor ids.
    pub tensors: usize,
    /// SHA-256 over the canonical encoding of the record set: a byte-strong
    /// fingerprint of the merge result.
    pub records_digest: [u8; 32],
}

/// Canonical sort key of a record: lane first, then lane sequence, then
/// content, with full body bytes as the final tie-break so the order is a
/// total function of the record set.
fn sort_key(r: &Record) -> (u32, u64, u64, u64, [u8; RECORD_BODY_LEN]) {
    let mut body = [0u8; RECORD_BODY_LEN];
    r.write_body(&mut body).expect("sized");
    (r.actor, r.seq, r.tensor_id, r.ts, body)
}

/// Merge two record sets into a canonically ordered, deduplicated set plus
/// the deterministic conflict set. Core operation; [`merge`] adapts journals.
pub fn merge_records(a: &[Record], b: &[Record]) -> MergedJournal {
    let mut all: Vec<(Record, [u8; RECORD_BODY_LEN])> = Vec::with_capacity(a.len() + b.len());
    for r in a.iter().chain(b.iter()) {
        let mut body = [0u8; RECORD_BODY_LEN];
        r.write_body(&mut body).expect("sized");
        all.push((*r, body));
    }
    all.sort_by_key(|x| sort_key(&x.0));
    // Deduplicate adjacent equal records (same body bytes).
    let mut records: Vec<Record> = Vec::with_capacity(all.len());
    let mut bodies: Vec<[u8; RECORD_BODY_LEN]> = Vec::with_capacity(all.len());
    for (r, body) in all {
        match bodies.last() {
            Some(prev) if *prev == body => continue,
            _ => {}
        }
        records.push(r);
        bodies.push(body);
    }
    let conflicts = conflicts_of(&records, &bodies);
    MergedJournal { records, conflicts }
}

/// Deduplicated record counts at or below this ceiling use the published
/// quadratic conflict scan. Counts above it use the tensor-id index.
/// The ceiling is 128 so a merge of two published weight-audit-kit lanes
/// (`JOURNAL_CAPACITY = 64`) stays on the quadratic path.
pub const MERGE_INDEX_THRESHOLD: usize = 128;

/// Conflicts as a pure function of the canonical record set.
fn conflicts_of(records: &[Record], bodies: &[[u8; RECORD_BODY_LEN]]) -> Vec<Conflict> {
    if records.len() <= MERGE_INDEX_THRESHOLD {
        conflicts_of_quadratic(records, bodies)
    } else {
        conflicts_of_indexed(records, bodies)
    }
}

/// Published quadratic scan. Pair order is `i < j` on the canonical array.
fn conflicts_of_quadratic(records: &[Record], bodies: &[[u8; RECORD_BODY_LEN]]) -> Vec<Conflict> {
    let mut out = lane_divergences(records, bodies);
    // Region overlap: cross-actor record pairs on the same tensor with
    // overlapping regions; one conflict per record pair (first overlap).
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
    sort_conflicts(&mut out);
    out
}

/// Indexed scan for large record sets. Emits the same pairs, with the same
/// left/right orientation, as [`conflicts_of_quadratic`].
fn conflicts_of_indexed(records: &[Record], bodies: &[[u8; RECORD_BODY_LEN]]) -> Vec<Conflict> {
    let mut out = lane_divergences(records, bodies);
    let mut by_tensor: std::collections::BTreeMap<u64, Vec<usize>> =
        std::collections::BTreeMap::new();
    for (i, record) in records.iter().enumerate() {
        by_tensor.entry(record.tensor_id).or_default().push(i);
    }
    for i in 0..records.len() {
        let group = &by_tensor[&records[i].tensor_id];
        for &j in group {
            if j <= i {
                continue;
            }
            let (l, r) = (&records[i], &records[j]);
            if l.actor == r.actor {
                continue;
            }
            if let Some(conflict) = first_overlap(l, r) {
                out.push(conflict);
            }
        }
    }
    sort_conflicts(&mut out);
    out
}

/// Lane divergence: adjacent records sharing `(actor, seq)` but not body.
/// One conflict per adjacent pair, not one per pair of a longer run.
fn lane_divergences(records: &[Record], bodies: &[[u8; RECORD_BODY_LEN]]) -> Vec<Conflict> {
    let mut out = Vec::new();
    for i in 1..records.len() {
        let (l, r) = (&records[i - 1], &records[i]);
        if l.actor == r.actor && l.seq == r.seq && bodies[i - 1] != bodies[i] {
            out.push(Conflict {
                kind: ConflictKind::LaneDivergence,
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
    out
}

/// Quadratic reference used by the differential test. Same result the
/// published 0.1.2 scan produced for every record count.
#[cfg(test)]
pub(crate) fn conflicts_quadratic_reference(
    records: &[Record],
    bodies: &[[u8; RECORD_BODY_LEN]],
) -> Vec<Conflict> {
    conflicts_of_quadratic(records, bodies)
}

/// Which conflict scan a deduplicated record count selects.
#[cfg(test)]
pub(crate) fn merge_scan_name(count: usize) -> &'static str {
    if count <= MERGE_INDEX_THRESHOLD {
        "quadratic"
    } else {
        "indexed"
    }
}

/// First overlapping region pair of two records, as a conflict, if any.
fn first_overlap(l: &Record, r: &Record) -> Option<Conflict> {
    for li in 0..l.region_count as usize {
        for ri in 0..r.region_count as usize {
            let lr = &l.regions[li];
            let rr = &r.regions[ri];
            if lr.overlaps(rr) {
                return Some(Conflict {
                    kind: ConflictKind::RegionOverlap,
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

/// Canonical order of the conflict set: total order on all fields.
fn sort_conflicts(conflicts: &mut [Conflict]) {
    conflicts.sort_by(|x, y| {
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
}

/// Merge two journals from concurrent actors.
///
/// The result preserves every record byte-for-byte, ordered canonically;
/// conflicts are reported, never resolved. Merging is a join: order of the
/// two inputs is irrelevant, repeated merges are idempotent, and merging a
/// merge with a third journal equals merging the three together.
pub fn merge<const N1: usize, const N2: usize>(a: &Journal<N1>, b: &Journal<N2>) -> MergedJournal {
    merge_records(&a_records(a), &a_records(b))
}

fn a_records<const N: usize>(j: &Journal<N>) -> Vec<Record> {
    j.iter().map(|s| s.record).collect()
}

/// Summary of a journal's own record set (the idempotence reference point).
impl<const N: usize> Journal<N> {
    /// Order-independent summary of this journal's records.
    pub fn summary(&self) -> MergeSummary {
        merge_records(&a_records(self), &[]).summary()
    }

    /// Conflicts internal to this journal's own record set (cross-actor
    /// overlaps). Empty for the usual one-actor-per-journal convention.
    pub fn self_conflicts(&self) -> Vec<Conflict> {
        merge_records(&a_records(self), &[]).conflicts
    }
}

/// A canonically ordered, deduplicated record set produced by a merge.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MergedJournal {
    records: Vec<Record>,
    conflicts: Vec<Conflict>,
}

impl MergedJournal {
    /// The merged records, in canonical order.
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// The reported conflicts, in canonical order.
    pub fn conflicts(&self) -> &[Conflict] {
        &self.conflicts
    }

    /// Order-independent summary.
    pub fn summary(&self) -> MergeSummary {
        let mut actors: Vec<u32> = self.records.iter().map(|r| r.actor).collect();
        actors.sort_unstable();
        actors.dedup();
        let mut tensors: Vec<u64> = self.records.iter().map(|r| r.tensor_id).collect();
        tensors.sort_unstable();
        tensors.dedup();
        MergeSummary {
            records: self.records.len(),
            conflicts: self.conflicts.len(),
            actors: actors.len(),
            tensors: tensors.len(),
            records_digest: self.records_digest(),
        }
    }

    /// SHA-256 over the canonical encoding (bodies + per-record hashes).
    pub fn records_digest(&self) -> [u8; 32] {
        let mut h = crate::sha256::Sha256::new();
        for r in &self.records {
            let mut body = [0u8; RECORD_BODY_LEN];
            r.write_body(&mut body).expect("sized");
            h.update(&body);
            h.update(&r.hash());
        }
        h.finish()
    }

    /// Encode the merged record set: magic `WLMG`, version 1, count, then
    /// each record's body + hash. Deterministic.
    #[cfg(feature = "std")]
    pub fn to_vec(&self) -> std::vec::Vec<u8> {
        let mut out =
            std::vec::Vec::with_capacity(13 + self.records.len() * (RECORD_BODY_LEN + 32));
        out.extend_from_slice(&MAGIC);
        out.push(VERSION);
        out.extend_from_slice(&(self.records.len() as u64).to_be_bytes());
        for r in &self.records {
            let mut body = [0u8; RECORD_BODY_LEN];
            r.write_body(&mut body).expect("sized");
            out.extend_from_slice(&body);
            out.extend_from_slice(&r.hash());
        }
        out
    }

    /// Decode a merged record set produced by [`MergedJournal::to_vec`].
    #[cfg(feature = "std")]
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, crate::encoding::DecodeError> {
        use crate::encoding::DecodeError;
        if bytes.len() < 13 {
            return Err(DecodeError::ShortHeader);
        }
        if bytes[..4] != MAGIC {
            return Err(DecodeError::BadMagic);
        }
        if bytes[4] != VERSION {
            return Err(DecodeError::BadVersion);
        }
        let count = u64::from_be_bytes(bytes[5..13].try_into().unwrap()) as usize;
        let need = 13 + count * (RECORD_BODY_LEN + 32);
        if bytes.len() < need {
            return Err(DecodeError::ShortRecords);
        }
        if bytes.len() != need {
            return Err(DecodeError::TrailingBytes);
        }
        let mut records = Vec::with_capacity(count);
        let mut bodies = Vec::with_capacity(count);
        for i in 0..count {
            let base = 13 + i * (RECORD_BODY_LEN + 32);
            let mut body = [0u8; RECORD_BODY_LEN];
            body.copy_from_slice(&bytes[base..base + RECORD_BODY_LEN]);
            let record =
                crate::encoding::read_body(body).ok_or(DecodeError::InvalidRecord { index: i })?;
            if !record.regions_valid() {
                return Err(DecodeError::InvalidRecord { index: i });
            }
            let hash: [u8; 32] = bytes[base + RECORD_BODY_LEN..base + RECORD_BODY_LEN + 32]
                .try_into()
                .unwrap();
            if record.hash() != hash {
                return Err(DecodeError::InvalidRecord { index: i });
            }
            records.push(record);
            bodies.push(body);
        }
        let conflicts = conflicts_of(&records, &bodies);
        Ok(Self { records, conflicts })
    }

    /// Structural check of the record set: every record's regions must be
    /// valid. Returns the exact index of the first invalid record.
    ///
    /// Tamper localization for a *persisted* merged set goes through
    /// `MergedJournal::from_bytes`, which re-derives every record digest from
    /// content and rejects a mismatch at its index.
    pub fn verify(&self) -> Result<(), usize> {
        for (i, r) in self.records.iter().enumerate() {
            if !r.regions_valid() {
                return Err(i);
            }
        }
        Ok(())
    }
}

/// Magic for the merged-record-set encoding.
pub const MAGIC: [u8; 4] = *b"WLMG";
/// Version for the merged-record-set encoding.
pub const VERSION: u8 = 1;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Hlc, Kind, QuantFormat, Region, MAX_REGIONS};

    fn rec(actor: u32, seq: u64, tensor: u64, offset: u64, len: u64) -> Record {
        Record {
            seq,
            tensor_id: tensor,
            regions: {
                let mut a = [Region::default(); MAX_REGIONS];
                a[0] = Region::new(offset, len).unwrap();
                a
            },
            region_count: 1,
            old_digest: [actor as u8; 32],
            new_digest: [seq as u8; 32],
            quant_format: QuantFormat::Q8_0,
            actor,
            ts: Hlc::new(1000 + seq, 0).unwrap().0,
            prev_hash: [0; 32],
            kind: Kind::Write,
        }
    }

    #[test]
    fn disjoint_merge_no_conflicts() {
        let a = [rec(1, 0, 10, 0, 16)];
        let b = [rec(2, 0, 20, 0, 16)];
        let m = merge_records(&a, &b);
        assert_eq!(m.records().len(), 2);
        assert!(m.conflicts().is_empty());
    }

    #[test]
    fn overlap_merge_reports_conflict() {
        let a = [rec(1, 0, 10, 0, 16)];
        let b = [rec(2, 0, 10, 8, 16)];
        let m = merge_records(&a, &b);
        assert_eq!(m.conflicts().len(), 1);
        assert_eq!(m.conflicts()[0].kind, ConflictKind::RegionOverlap);
    }

    #[test]
    fn idempotent_records() {
        let a = [rec(1, 0, 10, 0, 16), rec(1, 1, 10, 32, 16)];
        let m = merge_records(&a, &a);
        assert_eq!(m.records(), &a[..]);
        assert!(m.conflicts().is_empty());
    }

    #[test]
    fn commutative_summary() {
        let a = [rec(1, 0, 10, 0, 16)];
        let b = [rec(2, 0, 10, 8, 16)];
        assert_eq!(
            merge_records(&a, &b).summary(),
            merge_records(&b, &a).summary()
        );
    }

    fn body_of(record: &Record) -> [u8; RECORD_BODY_LEN] {
        let mut body = [0u8; RECORD_BODY_LEN];
        record.write_body(&mut body).unwrap();
        body
    }

    fn distinct_lane(count: usize) -> Vec<Record> {
        (0..count)
            .map(|i| {
                let actor = if i % 2 == 0 { 1 } else { 2 };
                rec(
                    actor,
                    (i / 2) as u64,
                    10 + (i as u64 % 5),
                    (i as u64) * 3,
                    16,
                )
            })
            .collect()
    }

    #[test]
    fn indexed_scan_matches_quadratic_reference() {
        assert_eq!(merge_scan_name(128), "quadratic");
        assert_eq!(merge_scan_name(129), "indexed");
        for count in [128usize, 129, 160] {
            let records = distinct_lane(count);
            let merged = merge_records(&records, &[]);
            assert_eq!(merged.records().len(), count);
            let bodies: Vec<[u8; RECORD_BODY_LEN]> = merged.records().iter().map(body_of).collect();
            let reference = conflicts_quadratic_reference(merged.records(), &bodies);
            assert_eq!(merged.conflicts(), reference.as_slice(), "count {count}");
        }
    }
}
