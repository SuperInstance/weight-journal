//! Canonical byte encoding: magic + version + header + fixed-size records.
//!
//! Layout (all integers big-endian):
//!
//! ```text
//! header:  magic[4] = b"WLJN" | version u8 = 1 | count u64 | head_hash[32]
//! record:  RECORD_BODY_LEN bytes (see Record::write_body) | record_hash[32]
//! ```
//!
//! The encoding is canonical: the same event sequence always produces the same
//! bytes and the same SHA-256 of those bytes, in debug and release alike.
//! Region slots beyond `region_count` are zero-filled and decoding rejects
//! non-zero filler, so there is exactly one valid byte string per journal.

use crate::journal::{Journal, Slot};
use crate::record::{Record, Region, GENESIS_HASH, MAX_REGIONS, RECORD_BODY_LEN};
use crate::sha256::sha256;

/// Magic bytes at the start of every encoded journal.
pub const MAGIC: [u8; 4] = *b"WLJN";

/// Encoding version this crate writes and reads.
pub const VERSION: u8 = 1;

/// Size of the encoded header in bytes.
pub const HEADER_LEN: usize = 4 + 1 + 8 + 32;

/// Size of one encoded record (body + trailing record hash).
pub const ENCODED_RECORD_LEN: usize = RECORD_BODY_LEN + 32;

/// Total encoded size of a journal with capacity `N`.
pub const fn encoded_size<const N: usize>() -> usize {
    HEADER_LEN + ENCODED_RECORD_LEN * N
}

/// Errors from [`Journal::from_bytes`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DecodeError {
    /// Input shorter than the header.
    ShortHeader,
    /// Magic bytes mismatch.
    BadMagic,
    /// Unsupported version byte.
    BadVersion,
    /// Input shorter than the declared record count implies.
    ShortRecords,
    /// Trailing bytes beyond the declared record count.
    TrailingBytes,
    /// Declared count exceeds the journal's capacity.
    Capacity,
    /// A record failed semantic validation (regions, tags, chain links).
    InvalidRecord {
        /// Exact index of the offending record.
        index: usize,
    },
    /// The chain does not verify after decoding.
    ChainBroken,
}

impl<const N: usize> Journal<N> {
    /// Encode the journal into `out`. Returns the bytes written, or `None` if
    /// `out` is shorter than `HEADER_LEN + len * ENCODED_RECORD_LEN`. No
    /// allocation.
    pub fn write_to(&self, out: &mut [u8]) -> Option<usize> {
        if out.len() < HEADER_LEN + self.len * ENCODED_RECORD_LEN {
            return None;
        }
        out[..4].copy_from_slice(&MAGIC);
        out[4] = VERSION;
        out[5..13].copy_from_slice(&(self.len as u64).to_be_bytes());
        out[13..45].copy_from_slice(&self.head_hash);
        let mut p = HEADER_LEN;
        for slot in self.iter() {
            slot.record
                .write_body(&mut out[p..p + RECORD_BODY_LEN])
                .expect("sized");
            out[p + RECORD_BODY_LEN..p + ENCODED_RECORD_LEN].copy_from_slice(&slot.hash);
            p += ENCODED_RECORD_LEN;
        }
        Some(p)
    }

    /// Encode into a fresh `Vec` (requires the `std` feature / an allocator).
    #[cfg(feature = "std")]
    pub fn to_vec(&self) -> std::vec::Vec<u8> {
        let size = HEADER_LEN + self.len * ENCODED_RECORD_LEN;
        let mut v = vec![0u8; size];
        let n = self.write_to(&mut v).expect("buffer sized to record count");
        v.truncate(n);
        v
    }

    /// Decode a canonical journal of capacity exactly `N` from `bytes`.
    ///
    /// Rejects: bad magic/version, short or trailing input, count above
    /// capacity, invalid region fields, unknown tags, broken `seq` order and
    /// any chain violation. On success the result re-verifies by construction
    /// (verified once more here).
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
        let count = u64::from_be_bytes(bytes[5..13].try_into().unwrap());
        if count > N as u64 {
            return Err(DecodeError::Capacity);
        }
        let head_hash: [u8; 32] = bytes[13..45].try_into().unwrap();
        let count = count as usize;
        let need = HEADER_LEN + count * ENCODED_RECORD_LEN;
        if bytes.len() < need {
            return Err(DecodeError::ShortRecords);
        }
        if bytes.len() != need {
            return Err(DecodeError::TrailingBytes);
        }
        let mut journal = Journal::new();
        journal.head_hash = head_hash;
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
            journal.slots[i] = Some(Slot { record, hash });
            journal.len += 1;
        }
        journal
            .verify_chain()
            .map_err(|_| DecodeError::ChainBroken)?;
        Ok(journal)
    }
}

/// Parse a canonical record body; `None` on unknown tags or invalid regions.
pub(crate) fn read_body(body: [u8; RECORD_BODY_LEN]) -> Option<Record> {
    let seq = u64::from_be_bytes(body[0..8].try_into().unwrap());
    let tensor_id = u64::from_be_bytes(body[8..16].try_into().unwrap());
    let region_count = body[16];
    let mut regions = [Region::default(); MAX_REGIONS];
    let mut p = 17;
    for slot in regions.iter_mut() {
        let offset = u64::from_be_bytes(body[p..p + 8].try_into().unwrap());
        let len = u64::from_be_bytes(body[p + 8..p + 16].try_into().unwrap());
        *slot = Region { offset, len };
        p += 16;
    }
    let mut old_digest = [0u8; 32];
    old_digest.copy_from_slice(&body[p..p + 32]);
    p += 32;
    let mut new_digest = [0u8; 32];
    new_digest.copy_from_slice(&body[p..p + 32]);
    p += 32;
    let quant_format = crate::record::QuantFormat::from_tag(body[p])?;
    p += 1;
    let kind = crate::record::Kind::from_tag(body[p])?;
    p += 1;
    let actor = u32::from_be_bytes(body[p..p + 4].try_into().unwrap());
    p += 4;
    let ts = u64::from_be_bytes(body[p..p + 8].try_into().unwrap());
    p += 8;
    let mut prev_hash = [0u8; 32];
    prev_hash.copy_from_slice(&body[p..p + 32]);
    let record = Record {
        seq,
        tensor_id,
        regions,
        region_count,
        old_digest,
        new_digest,
        quant_format,
        actor,
        ts,
        prev_hash,
        kind,
    };
    if !record.regions_valid() {
        return None;
    }
    Some(record)
}

/// SHA-256 of a canonical encoding: the encoding digest.
pub fn encoding_digest(bytes: &[u8]) -> [u8; 32] {
    sha256(bytes)
}

/// Genesis head hash constant, re-exported for header checks.
pub const fn genesis() -> [u8; 32] {
    GENESIS_HASH
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Hlc, Kind, QuantFormat, Region};

    fn small() -> Journal<4> {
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

    #[test]
    fn roundtrip_identical_bytes() {
        let j = small();
        let a = j.to_vec();
        let k = Journal::<4>::from_bytes(&a).unwrap();
        assert_eq!(k.to_vec(), a);
        assert_eq!(encoding_digest(&a), encoding_digest(&k.to_vec()));
        assert_eq!(a.len(), HEADER_LEN + ENCODED_RECORD_LEN);
    }

    #[test]
    fn rejects_bad_magic_version_and_trailing() {
        let j = small();
        let mut a = j.to_vec();
        a[0] = b"X"[0];
        assert_eq!(Journal::<4>::from_bytes(&a), Err(DecodeError::BadMagic));
        let mut b = j.to_vec();
        b[4] = 2;
        assert_eq!(Journal::<4>::from_bytes(&b), Err(DecodeError::BadVersion));
        let mut c = j.to_vec();
        c.push(0);
        assert_eq!(
            Journal::<4>::from_bytes(&c),
            Err(DecodeError::TrailingBytes)
        );
    }

    #[test]
    fn single_byte_tamper_in_encoding_fails_decode_or_verify() {
        let j = small();
        let a = j.to_vec();
        for i in 0..a.len() {
            let mut t = a.clone();
            t[i] ^= 0x01;
            // every single-byte tamper must be rejected: either at decode or
            // (for the header head_hash field) at chain verification
            assert!(
                Journal::<4>::from_bytes(&t).is_err(),
                "byte {} not caught",
                i
            );
        }
    }
}
