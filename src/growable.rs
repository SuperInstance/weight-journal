//! Growable append-only journal. Same chain rules and the same `WLJN`
//! bytes as [`Journal`], without a compile-time capacity.
//!
//! [`Journal<N>`](crate::Journal) stays the `no_std` slab and still returns
//! [`AppendError::Full`]. This type is available with the `std` feature.

use crate::encoding::{read_body, DecodeError, ENCODED_RECORD_LEN, HEADER_LEN, MAGIC, VERSION};
use crate::journal::{AppendError, Slot, VerifyError};
use crate::record::{
    Kind, QuantFormat, Record, Region, GENESIS_HASH, MAX_REGIONS, RECORD_BODY_LEN,
};

/// Append-only hash-chained journal that grows with the record count.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GrowableJournal {
    slots: Vec<Slot>,
    head_hash: [u8; 32],
}

impl GrowableJournal {
    /// New empty journal.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            head_hash: GENESIS_HASH,
        }
    }

    /// Number of records.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether the journal is empty.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Hash of the last record, or [`GENESIS_HASH`] when empty.
    pub fn head_hash(&self) -> [u8; 32] {
        self.head_hash
    }

    /// Record at position `i`, if any.
    pub fn get(&self, i: usize) -> Option<&Slot> {
        self.slots.get(i)
    }

    /// Mutable record at position `i`, if any. Mutating a stored slot breaks
    /// the chain by design; [`GrowableJournal::verify_chain`] then fails at
    /// that exact index.
    pub fn get_mut(&mut self, i: usize) -> Option<&mut Slot> {
        self.slots.get_mut(i)
    }

    /// Iterate over stored slots in append order.
    pub fn iter(&self) -> impl Iterator<Item = &Slot> {
        self.slots.iter()
    }

    /// Append a record. Same field rules as [`crate::Journal::append`].
    /// The journal grows; this method does not return [`AppendError::Full`].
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
        let mut packed = [Region::default(); MAX_REGIONS];
        for (i, r) in regions.iter().enumerate() {
            if r.len == 0 || r.offset.checked_add(r.len).is_none() {
                return Err(AppendError::BadRegion);
            }
            packed[i] = *r;
        }
        let record = Record {
            seq: self.slots.len() as u64,
            tensor_id,
            regions: packed,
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
        self.slots.push(Slot { record, hash });
        self.head_hash = hash;
        Ok(self.slots.len() - 1)
    }

    /// Verify the whole chain. The first violation is reported with its
    /// exact record index.
    pub fn verify_chain(&self) -> Result<(), VerifyError> {
        for i in 0..self.slots.len() {
            let slot = &self.slots[i];
            if slot.record.hash() != slot.hash {
                return Err(VerifyError::DigestMismatch { index: i });
            }
            if slot.record.seq != i as u64 {
                return Err(VerifyError::SeqBreak { index: i });
            }
            if i > 0 && slot.record.prev_hash != self.slots[i - 1].hash {
                return Err(VerifyError::ChainBreak { index: i });
            }
        }
        let expected = if self.slots.is_empty() {
            GENESIS_HASH
        } else {
            self.slots[self.slots.len() - 1].hash
        };
        if self.head_hash != expected {
            return Err(VerifyError::HeadMismatch);
        }
        Ok(())
    }

    /// Encode the journal into `out`. Returns the bytes written, or `None`
    /// if `out` is too short.
    pub fn write_to(&self, out: &mut [u8]) -> Option<usize> {
        let need = HEADER_LEN + self.slots.len() * ENCODED_RECORD_LEN;
        if out.len() < need {
            return None;
        }
        out[..4].copy_from_slice(&MAGIC);
        out[4] = VERSION;
        out[5..13].copy_from_slice(&(self.slots.len() as u64).to_be_bytes());
        out[13..45].copy_from_slice(&self.head_hash);
        let mut p = HEADER_LEN;
        for slot in &self.slots {
            slot.record
                .write_body(&mut out[p..p + RECORD_BODY_LEN])
                .expect("sized");
            out[p + RECORD_BODY_LEN..p + ENCODED_RECORD_LEN].copy_from_slice(&slot.hash);
            p += ENCODED_RECORD_LEN;
        }
        Some(p)
    }

    /// Encode into a fresh `Vec`.
    pub fn to_vec(&self) -> Vec<u8> {
        let size = HEADER_LEN + self.slots.len() * ENCODED_RECORD_LEN;
        let mut v = vec![0u8; size];
        let n = self.write_to(&mut v).expect("buffer sized to record count");
        v.truncate(n);
        v
    }

    /// Decode a canonical `WLJN` journal of any record count that fits in
    /// the input. The declared count is rejected before allocation when its
    /// byte length overflows or exceeds the input.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        if bytes.len() < HEADER_LEN {
            return Err(DecodeError::ShortHeader);
        }
        if bytes[..4] != MAGIC {
            return Err(DecodeError::BadMagic);
        }
        if bytes[4] != VERSION {
            return Err(DecodeError::BadVersion);
        }
        let count_u64 = u64::from_be_bytes(bytes[5..13].try_into().unwrap());
        let count = usize::try_from(count_u64).map_err(|_| DecodeError::Capacity)?;
        let body = count
            .checked_mul(ENCODED_RECORD_LEN)
            .ok_or(DecodeError::Capacity)?;
        let need = HEADER_LEN.checked_add(body).ok_or(DecodeError::Capacity)?;
        if bytes.len() < need {
            return Err(DecodeError::ShortRecords);
        }
        if bytes.len() != need {
            return Err(DecodeError::TrailingBytes);
        }
        let head_hash: [u8; 32] = bytes[13..45].try_into().unwrap();
        let mut journal = GrowableJournal::new();
        journal.head_hash = head_hash;
        journal.slots.reserve(count);
        for i in 0..count {
            let base = HEADER_LEN + i * ENCODED_RECORD_LEN;
            let mut body = [0u8; RECORD_BODY_LEN];
            body.copy_from_slice(&bytes[base..base + RECORD_BODY_LEN]);
            let record = read_body(body).ok_or(DecodeError::InvalidRecord { index: i })?;
            let hash: [u8; 32] = bytes[base + RECORD_BODY_LEN..base + ENCODED_RECORD_LEN]
                .try_into()
                .unwrap();
            if record.hash() != hash {
                return Err(DecodeError::InvalidRecord { index: i });
            }
            if !record.regions_valid() {
                return Err(DecodeError::InvalidRecord { index: i });
            }
            if record.seq != i as u64 {
                return Err(DecodeError::InvalidRecord { index: i });
            }
            journal.slots.push(Slot { record, hash });
        }
        journal
            .verify_chain()
            .map_err(|_| DecodeError::ChainBroken)?;
        Ok(journal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::Journal;
    use crate::record::{Hlc, Kind, QuantFormat, Region};

    fn fill_fixed() -> Journal<4> {
        let mut j = Journal::new();
        j.append(
            5,
            &[Region::new(0, 8).unwrap()],
            [7; 32],
            [8; 32],
            QuantFormat::Q4_K,
            1,
            Hlc::new(42, 0).unwrap().0,
            Kind::Write,
        )
        .unwrap();
        j
    }

    fn fill_growable() -> GrowableJournal {
        let mut j = GrowableJournal::new();
        j.append(
            5,
            &[Region::new(0, 8).unwrap()],
            [7; 32],
            [8; 32],
            QuantFormat::Q4_K,
            1,
            Hlc::new(42, 0).unwrap().0,
            Kind::Write,
        )
        .unwrap();
        j
    }

    #[test]
    fn growable_bytes_match_fixed_journal() {
        let fixed = fill_fixed();
        let grow = fill_growable();
        assert_eq!(grow.to_vec(), fixed.to_vec());
        assert!(grow.verify_chain().is_ok());
        let decoded = GrowableJournal::from_bytes(&grow.to_vec()).unwrap();
        assert_eq!(decoded.to_vec(), grow.to_vec());
    }

    #[test]
    fn growable_grows_past_a_small_slab() {
        let mut j = GrowableJournal::new();
        for i in 0..300u64 {
            j.append(
                i,
                &[Region::new(0, 1).unwrap()],
                [0; 32],
                [1; 32],
                QuantFormat::F32,
                1,
                i,
                Kind::Write,
            )
            .unwrap();
        }
        assert_eq!(j.len(), 300);
        assert!(j.verify_chain().is_ok());
        let mut slab = Journal::<2>::new();
        slab.append(
            1,
            &[Region::new(0, 1).unwrap()],
            [0; 32],
            [0; 32],
            QuantFormat::F32,
            0,
            0,
            Kind::Write,
        )
        .unwrap();
        slab.append(
            1,
            &[Region::new(0, 1).unwrap()],
            [0; 32],
            [0; 32],
            QuantFormat::F32,
            0,
            0,
            Kind::Write,
        )
        .unwrap();
        assert_eq!(
            slab.append(
                1,
                &[Region::new(0, 1).unwrap()],
                [0; 32],
                [0; 32],
                QuantFormat::F32,
                0,
                0,
                Kind::Write
            ),
            Err(AppendError::Full)
        );
    }

    #[test]
    fn growable_decode_rejects_overflowing_count_before_use() {
        let mut bytes = fill_growable().to_vec();
        // Declared count whose record bytes cannot fit in usize arithmetic
        // on this target is rejected as Capacity or ShortRecords, and the
        // input is not treated as a valid journal.
        bytes[5..13].copy_from_slice(&u64::MAX.to_be_bytes());
        let err = GrowableJournal::from_bytes(&bytes).unwrap_err();
        assert!(matches!(
            err,
            DecodeError::Capacity | DecodeError::ShortRecords
        ));
    }
}
