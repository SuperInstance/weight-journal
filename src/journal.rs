//! The journal: a fixed-size, append-only, hash-chained slab of [`Record`]s.
//!
//! No heap: storage is `[Option<Slot>; N]` with a checked-capacity `append`.
//! Every record stores its own chain digest next to it, so [`Journal::verify_chain`]
//! can localize a single-byte tamper to the exact record index.

use crate::record::{Kind, QuantFormat, Record, Region, GENESIS_HASH, MAX_REGIONS};

/// One stored record plus its chain digest.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Slot {
    /// The record.
    pub record: Record,
    /// SHA-256 of the record's canonical body.
    pub hash: [u8; 32],
}

/// Default slab capacity.
pub const DEFAULT_CAPACITY: usize = 256;

/// Append-only hash-chained journal with fixed capacity `N`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Journal<const N: usize> {
    pub(crate) slots: [Option<Slot>; N],
    pub(crate) len: usize,
    pub(crate) head_hash: [u8; 32],
}

/// Convenience alias for the default-capacity journal.
pub type DefaultJournal = Journal<DEFAULT_CAPACITY>;

/// Errors from [`Journal::append`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AppendError {
    /// The slab is full.
    Full,
    /// `regions` was empty.
    NoRegions,
    /// A region had `len == 0` or `offset + len` overflowed `u64`.
    BadRegion,
    /// More regions than [`MAX_REGIONS`].
    TooManyRegions,
}

/// Errors from [`Journal::verify_chain`]. The index is the exact record at
/// which the chain broke.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VerifyError {
    /// The stored digest of record `index` does not match its content.
    DigestMismatch {
        /// Exact index of the offending record.
        index: usize,
    },
    /// Record `index` does not link to record `index - 1`.
    ChainBreak {
        /// Exact index of the offending record.
        index: usize,
    },
    /// Record `index` carries a `seq` other than its position.
    SeqBreak {
        /// Exact index of the offending record.
        index: usize,
    },
    /// The journal's head hash does not match the last record's digest.
    HeadMismatch,
}

impl<const N: usize> Journal<N> {
    /// New empty journal.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            slots: core::array::from_fn(|_| None),
            len: 0,
            head_hash: GENESIS_HASH,
        }
    }

    /// Number of records.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the journal is empty.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Remaining capacity.
    pub fn capacity(&self) -> usize {
        N - self.len
    }

    /// Hash of the last record, or [`GENESIS_HASH`] when empty.
    pub fn head_hash(&self) -> [u8; 32] {
        self.head_hash
    }

    /// Record at position `i`, if any.
    pub fn get(&self, i: usize) -> Option<&Slot> {
        if i < self.len {
            self.slots[i].as_ref()
        } else {
            None
        }
    }

    /// Mutable record at position `i`, if any. Mutating a stored slot breaks
    /// the chain by design; `verify_chain` then fails at that exact index.
    pub fn get_mut(&mut self, i: usize) -> Option<&mut Slot> {
        if i < self.len {
            self.slots[i].as_mut()
        } else {
            None
        }
    }

    /// Iterate over stored slots in append order.
    pub fn iter(&self) -> impl Iterator<Item = &Slot> {
        (0..self.len).filter_map(|i| self.slots[i].as_ref())
    }

    /// Append a record. `seq` is assigned as the current length; `prev_hash`
    /// is the current head hash; the record's chain digest is computed and
    /// stored with it.
    // The argument list mirrors the Record fields one-for-one; a builder type
    // would add API surface without adding safety here.
    #[allow(clippy::too_many_arguments)]
    pub fn append(
        &mut self,
        tensor_id: u64,
        regions: &[Region],
        old_digest: [u8; 32],
        new_digest: [u8; 32],
        quant_format: QuantFormat,
        actor: u32,
        ts: u64,
        kind: Kind,
    ) -> Result<usize, AppendError> {
        if regions.is_empty() {
            return Err(AppendError::NoRegions);
        }
        if regions.len() > MAX_REGIONS {
            return Err(AppendError::TooManyRegions);
        }
        let mut slots = [Region::default(); MAX_REGIONS];
        for (i, r) in regions.iter().enumerate() {
            if r.len == 0 || r.offset.checked_add(r.len).is_none() {
                return Err(AppendError::BadRegion);
            }
            slots[i] = *r;
        }
        if self.len == N {
            return Err(AppendError::Full);
        }
        let record = Record {
            seq: self.len as u64,
            tensor_id,
            regions: slots,
            region_count: regions.len() as u8,
            old_digest,
            new_digest,
            quant_format,
            actor,
            ts,
            prev_hash: self.head_hash,
            kind,
        };
        let hash = record.hash();
        self.slots[self.len] = Some(Slot { record, hash });
        self.head_hash = hash;
        self.len += 1;
        Ok(self.len - 1)
    }

    /// Verify the whole chain: every stored digest matches its content, every
    /// record links to its predecessor, `seq` equals position, and the head
    /// hash matches the last record. The first violation is reported with its
    /// exact record index.
    pub fn verify_chain(&self) -> Result<(), VerifyError> {
        for i in 0..self.len {
            let slot = match self.slots[i] {
                Some(ref s) => s,
                None => return Err(VerifyError::DigestMismatch { index: i }),
            };
            if slot.record.hash() != slot.hash {
                return Err(VerifyError::DigestMismatch { index: i });
            }
            if slot.record.seq != i as u64 {
                return Err(VerifyError::SeqBreak { index: i });
            }
            if i > 0 && slot.record.prev_hash != self.slots[i - 1].as_ref().unwrap().hash {
                return Err(VerifyError::ChainBreak { index: i });
            }
        }
        let expected = if self.len == 0 {
            GENESIS_HASH
        } else {
            self.slots[self.len - 1].as_ref().unwrap().hash
        };
        if self.head_hash != expected {
            return Err(VerifyError::HeadMismatch);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Hlc, Region};

    fn sample_journal() -> Journal<8> {
        let mut j = Journal::new();
        let ts = Hlc::new(1000, 0).unwrap().0;
        j.append(
            11,
            &[Region::new(0, 16).unwrap()],
            [1; 32],
            [2; 32],
            QuantFormat::F32,
            7,
            ts,
            Kind::Write,
        )
        .unwrap();
        j.append(
            11,
            &[Region::new(32, 16).unwrap()],
            [2; 32],
            [3; 32],
            QuantFormat::F32,
            7,
            Hlc::new(1001, 0).unwrap().0,
            Kind::Write,
        )
        .unwrap();
        j
    }

    #[test]
    fn append_and_verify() {
        let j = sample_journal();
        assert_eq!(j.len(), 2);
        assert!(j.verify_chain().is_ok());
        assert_ne!(j.head_hash(), GENESIS_HASH);
        assert_eq!(j.get(0).unwrap().record.seq, 0);
        assert_eq!(j.get(1).unwrap().record.prev_hash, j.get(0).unwrap().hash);
        assert_eq!(j.get(2), None);
    }

    #[test]
    fn tamper_fails_at_exact_index() {
        let mut j = sample_journal();
        // tamper the second record's new_digest
        let slot = j.get_mut(1).unwrap();
        slot.record.new_digest[5] ^= 0xff;
        match j.verify_chain() {
            Err(VerifyError::DigestMismatch { index }) => assert_eq!(index, 1),
            other => panic!("expected DigestMismatch{{1}}, got {:?}", other),
        }
    }

    #[test]
    fn capacity_is_checked() {
        let mut j = Journal::<2>::new();
        let ts = 0;
        j.append(
            1,
            &[Region::new(0, 1).unwrap()],
            [0; 32],
            [0; 32],
            QuantFormat::F32,
            0,
            ts,
            Kind::Write,
        )
        .unwrap();
        j.append(
            1,
            &[Region::new(0, 1).unwrap()],
            [0; 32],
            [0; 32],
            QuantFormat::F32,
            0,
            ts,
            Kind::Write,
        )
        .unwrap();
        assert_eq!(
            j.append(
                1,
                &[Region::new(0, 1).unwrap()],
                [0; 32],
                [0; 32],
                QuantFormat::F32,
                0,
                ts,
                Kind::Write
            ),
            Err(AppendError::Full)
        );
        assert_eq!(j.capacity(), 0);
    }

    #[test]
    fn append_rejects_bad_regions() {
        let mut j = Journal::<4>::new();
        assert_eq!(
            j.append(
                1,
                &[],
                [0; 32],
                [0; 32],
                QuantFormat::F32,
                0,
                0,
                Kind::Write
            ),
            Err(AppendError::NoRegions)
        );
        assert_eq!(
            j.append(
                1,
                &[Region::new(0, 0).unwrap_or(Region { offset: 0, len: 0 })],
                [0; 32],
                [0; 32],
                QuantFormat::F32,
                0,
                0,
                Kind::Write
            ),
            Err(AppendError::BadRegion)
        );
        let many = [Region { offset: 0, len: 1 }; MAX_REGIONS + 1];
        assert_eq!(
            j.append(
                1,
                &many,
                [0; 32],
                [0; 32],
                QuantFormat::F32,
                0,
                0,
                Kind::Write
            ),
            Err(AppendError::TooManyRegions)
        );
        assert_eq!(j.len(), 0);
    }

    #[test]
    fn empty_journal_verifies() {
        let j = Journal::<4>::new();
        assert!(j.verify_chain().is_ok());
        assert_eq!(j.head_hash(), GENESIS_HASH);
        assert!(j.is_empty());
    }
}
