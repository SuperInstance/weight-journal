//! Journal record type: one weight edit, its digest pair, and its chain link.
//!
//! A [`Record`] is fixed-size by construction (at most [`MAX_REGIONS`] regions)
//! so a journal can be a fixed-size slab with no heap. `tensor_id` is a stable
//! 64-bit id derived from the tensor name via [`tensor_id_from_name`]; the name
//! itself is not stored (callers that need it keep a side table keyed by id).

use crate::sha256::sha256;

/// Maximum number of `(offset, len)` regions carried by one record.
pub const MAX_REGIONS: usize = 8;

/// A byte range inside one tensor's storage: `offset` from the tensor start,
/// `len` bytes long. `len` must be non-zero and `offset + len` must not
/// overflow `u64`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Region {
    /// Byte offset from the tensor start.
    pub offset: u64,
    /// Number of bytes.
    pub len: u64,
}

impl Region {
    /// New region; `None` if `len == 0` or `offset + len` overflows `u64`.
    pub const fn new(offset: u64, len: u64) -> Option<Self> {
        if len == 0 {
            return None;
        }
        match offset.checked_add(len) {
            Some(_) => Some(Self { offset, len }),
            None => None,
        }
    }

    /// End offset (`offset + len`); `None` on overflow.
    pub const fn end(&self) -> Option<u64> {
        self.offset.checked_add(self.len)
    }

    /// Whether two regions on the same tensor share at least one byte.
    pub const fn overlaps(&self, other: &Self) -> bool {
        match (self.end(), other.end()) {
            (Some(a), Some(b)) => self.offset < b && other.offset < a,
            _ => false,
        }
    }
}

/// Storage quantization format of the region a record touches.
///
/// Wire tags are fixed; unknown tags fail to decode.
#[allow(non_camel_case_types)] // GGML format names are canonical as-is (Q4_K etc.)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum QuantFormat {
    /// IEEE-754 binary32.
    F32 = 0,
    /// IEEE-754 binary16.
    F16 = 1,
    /// GGML `Q4_0` block quantization.
    Q4_0 = 2,
    /// GGML `Q4_1` block quantization.
    Q4_1 = 3,
    /// GGML `Q4_K` k-quant block quantization.
    Q4_K = 4,
    /// GGML `Q5_0` block quantization.
    Q5_0 = 5,
    /// GGML `Q5_1` block quantization.
    Q5_1 = 6,
    /// GGML `Q8_0` block quantization.
    Q8_0 = 7,
    /// GGML `Q8_1` block quantization.
    Q8_1 = 8,
}

impl QuantFormat {
    /// All formats in tag order.
    pub const ALL: [QuantFormat; 9] = [
        QuantFormat::F32,
        QuantFormat::F16,
        QuantFormat::Q4_0,
        QuantFormat::Q4_1,
        QuantFormat::Q4_K,
        QuantFormat::Q5_0,
        QuantFormat::Q5_1,
        QuantFormat::Q8_0,
        QuantFormat::Q8_1,
    ];

    /// Wire tag.
    pub const fn tag(self) -> u8 {
        self as u8
    }

    /// Parse a wire tag; `None` if unknown.
    pub const fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(QuantFormat::F32),
            1 => Some(QuantFormat::F16),
            2 => Some(QuantFormat::Q4_0),
            3 => Some(QuantFormat::Q4_1),
            4 => Some(QuantFormat::Q4_K),
            5 => Some(QuantFormat::Q5_0),
            6 => Some(QuantFormat::Q5_1),
            7 => Some(QuantFormat::Q8_0),
            8 => Some(QuantFormat::Q8_1),
            _ => None,
        }
    }

    /// Short canonical name, e.g. `"Q4_K"`-style labels.
    pub const fn name(self) -> &'static str {
        match self {
            QuantFormat::F32 => "F32",
            QuantFormat::F16 => "F16",
            QuantFormat::Q4_0 => "Q4_0",
            QuantFormat::Q4_1 => "Q4_1",
            QuantFormat::Q4_K => "Q4_K",
            QuantFormat::Q5_0 => "Q5_0",
            QuantFormat::Q5_1 => "Q5_1",
            QuantFormat::Q8_0 => "Q8_0",
            QuantFormat::Q8_1 => "Q8_1",
        }
    }
}

/// What a record represents.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    /// New bytes were written over old ones.
    Write = 0,
    /// Old bytes were restored over edited ones.
    Restore = 1,
    /// A synchronization exchange between lanes/journals.
    Sync = 2,
}

impl Kind {
    /// All kinds in tag order.
    pub const ALL: [Kind; 3] = [Kind::Write, Kind::Restore, Kind::Sync];

    /// Wire tag.
    pub const fn tag(self) -> u8 {
        self as u8
    }

    /// Parse a wire tag; `None` if unknown.
    pub const fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(Kind::Write),
            1 => Some(Kind::Restore),
            2 => Some(Kind::Sync),
            _ => None,
        }
    }

    /// Short canonical name.
    pub const fn name(self) -> &'static str {
        match self {
            Kind::Write => "write",
            Kind::Restore => "restore",
            Kind::Sync => "sync",
        }
    }
}

/// One journal entry: a weight edit over tensor regions, bounded by the
/// digests of the old and new state and linked to the previous record.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Record {
    /// Position in the journal (0-based append index).
    pub seq: u64,
    /// Stable tensor id, see [`tensor_id_from_name`].
    pub tensor_id: u64,
    /// Regions touched; entries beyond `region_count` are zero-filled.
    pub regions: [Region; MAX_REGIONS],
    /// Number of valid entries in `regions` (1..=`MAX_REGIONS`).
    pub region_count: u8,
    /// SHA-256 of the old bytes of the touched regions.
    pub old_digest: [u8; 32],
    /// SHA-256 of the new bytes of the touched regions.
    pub new_digest: [u8; 32],
    /// Storage format of the touched regions.
    pub quant_format: QuantFormat,
    /// Editor/lane identifier.
    pub actor: u32,
    /// Hybrid-logical-clock word, see [`Hlc`]; join semantics is `max`.
    pub ts: u64,
    /// Hash of the previous record (genesis: [`GENESIS_HASH`]).
    pub prev_hash: [u8; 32],
    /// Record kind.
    pub kind: Kind,
}

/// Genesis chain value: the `prev_hash` of the first record.
pub const GENESIS_HASH: [u8; 32] = [0u8; 32];

/// Stable 64-bit tensor id from a tensor name: the first 8 bytes of the
/// name's SHA-256, big-endian.
///
/// 64-bit truncation means collisions are possible in principle (birthday
/// bound around 2^32 distinct names); callers that cannot tolerate a collision
/// keep the full name in a side table and verify on lookup.
pub fn tensor_id_from_name(name: &[u8]) -> u64 {
    let d = sha256(name);
    let mut b = [0u8; 8];
    b.copy_from_slice(&d[..8]);
    u64::from_be_bytes(b)
}

/// Hybrid logical clock word stored in [`Record::ts`].
///
/// Layout: 48-bit physical milliseconds in the high bits, 16-bit logical
/// counter in the low bits. The join (merge) semantics of the word is `max`,
/// which is monotone in physical time and, for equal physical time, in the
/// logical counter — the same discipline bare-lattice's `MaxCell` uses.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Hlc(pub u64);

impl Hlc {
    /// Bits reserved for the logical counter.
    pub const LOGIC_BITS: u32 = 16;

    /// Pack a physical millisecond value and a logical counter.
    ///
    /// `None` if `physical_ms` does not fit in 48 bits.
    pub const fn new(physical_ms: u64, logical: u16) -> Option<Self> {
        if physical_ms >> (64 - Self::LOGIC_BITS) != 0 {
            return None;
        }
        Some(Self((physical_ms << Self::LOGIC_BITS) | logical as u64))
    }

    /// Physical milliseconds component.
    pub const fn physical_ms(self) -> u64 {
        self.0 >> Self::LOGIC_BITS
    }

    /// Logical counter component.
    pub const fn logical(self) -> u16 {
        (self.0 & ((1u64 << Self::LOGIC_BITS) - 1)) as u16
    }

    /// Join of two clock words: the word maximum.
    pub const fn max(self, other: Self) -> Self {
        if self.0 >= other.0 {
            self
        } else {
            other
        }
    }
}

/// Canonical body encoding length of a [`Record`], in bytes (without the
/// trailing record hash). Fixed size: see `crate::encoding` for the layout.
pub const RECORD_BODY_LEN: usize = 8 + 8 + 1 + 16 * 8 + 32 + 32 + 1 + 1 + 4 + 8 + 32;

impl Record {
    /// Validate region fields: `region_count` in `1..=MAX_REGIONS`, every
    /// valid region non-empty and non-overflowing, and the slots beyond
    /// `region_count` zero-filled.
    pub fn regions_valid(&self) -> bool {
        if self.region_count == 0 || self.region_count as usize > MAX_REGIONS {
            return false;
        }
        for i in 0..MAX_REGIONS {
            let r = self.regions[i];
            if i < self.region_count as usize {
                if r.len == 0 || r.offset.checked_add(r.len).is_none() {
                    return false;
                }
            } else if r.offset != 0 || r.len != 0 {
                return false;
            }
        }
        true
    }

    /// Canonical body bytes (fixed layout, big-endian) of this record, written
    /// into `out` (needs [`RECORD_BODY_LEN`] bytes). Returns `None` if `out` is
    /// too short. The record hash covers exactly these bytes.
    pub fn write_body(&self, out: &mut [u8]) -> Option<()> {
        if out.len() < RECORD_BODY_LEN {
            return None;
        }
        let mut p = 0usize;
        out[p..p + 8].copy_from_slice(&self.seq.to_be_bytes());
        p += 8;
        out[p..p + 8].copy_from_slice(&self.tensor_id.to_be_bytes());
        p += 8;
        out[p] = self.region_count;
        p += 1;
        for i in 0..MAX_REGIONS {
            out[p..p + 8].copy_from_slice(&self.regions[i].offset.to_be_bytes());
            p += 8;
            out[p..p + 8].copy_from_slice(&self.regions[i].len.to_be_bytes());
            p += 8;
        }
        out[p..p + 32].copy_from_slice(&self.old_digest);
        p += 32;
        out[p..p + 32].copy_from_slice(&self.new_digest);
        p += 32;
        out[p] = self.quant_format.tag();
        p += 1;
        out[p] = self.kind.tag();
        p += 1;
        out[p..p + 4].copy_from_slice(&self.actor.to_be_bytes());
        p += 4;
        out[p..p + 8].copy_from_slice(&self.ts.to_be_bytes());
        p += 8;
        out[p..p + 32].copy_from_slice(&self.prev_hash);
        Some(())
    }

    /// SHA-256 of the canonical body: the record's chain digest.
    pub fn hash(&self) -> [u8; 32] {
        let mut body = [0u8; RECORD_BODY_LEN];
        // write_body cannot fail: the buffer is exactly the right size.
        self.write_body(&mut body)
            .expect("buffer sized to RECORD_BODY_LEN");
        sha256(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_validation() {
        assert!(Region::new(0, 1).is_some());
        assert!(Region::new(0, 0).is_none());
        assert!(Region::new(u64::MAX, 1).is_none());
        assert!(Region::new(u64::MAX - 1, 2).is_none());
        let a = Region::new(0, 10).unwrap();
        let b = Region::new(5, 10).unwrap();
        let c = Region::new(10, 5).unwrap();
        assert!(a.overlaps(&b));
        assert!(b.overlaps(&a));
        assert!(!a.overlaps(&c)); // adjacent, not overlapping
        assert!(!c.overlaps(&a));
    }

    #[test]
    fn hlc_pack_and_join() {
        let a = Hlc::new(1_700_000_000_000, 0).unwrap();
        let b = Hlc::new(1_700_000_000_000, 3).unwrap();
        assert_eq!(a.physical_ms(), 1_700_000_000_000);
        assert_eq!(b.logical(), 3);
        assert_eq!(Hlc::max(a, b), b);
        assert_eq!(Hlc::max(b, a), b);
        assert!(Hlc::new(1u64 << 48, 0).is_none());
    }

    #[test]
    fn tensor_id_stable_and_distinct() {
        let id1 = tensor_id_from_name(b"blk.0.attn_q.weight");
        let id2 = tensor_id_from_name(b"blk.0.attn_q.weight");
        let id3 = tensor_id_from_name(b"blk.0.attn_k.weight");
        assert_eq!(id1, id2);
        assert_ne!(id1, id3);
    }

    #[test]
    fn quant_and_kind_tags_roundtrip() {
        for q in QuantFormat::ALL {
            assert_eq!(QuantFormat::from_tag(q.tag()), Some(q));
        }
        assert_eq!(QuantFormat::from_tag(9), None);
        for k in Kind::ALL {
            assert_eq!(Kind::from_tag(k.tag()), Some(k));
        }
        assert_eq!(Kind::from_tag(3), None);
    }

    #[test]
    fn body_roundtrip_and_hash_determinism() {
        let r = Record {
            seq: 7,
            tensor_id: 0xdead_beef,
            regions: {
                let mut a = [Region::default(); MAX_REGIONS];
                a[0] = Region::new(16, 32).unwrap();
                a[1] = Region::new(64, 16).unwrap();
                a
            },
            region_count: 2,
            old_digest: [1; 32],
            new_digest: [2; 32],
            quant_format: QuantFormat::Q4_K,
            actor: 42,
            ts: Hlc::new(999, 1).unwrap().0,
            prev_hash: [3; 32],
            kind: Kind::Write,
        };
        assert!(r.regions_valid());
        let mut buf = [0u8; RECORD_BODY_LEN];
        r.write_body(&mut buf).unwrap();
        let h1 = r.hash();
        let h2 = r.hash();
        assert_eq!(h1, h2);
        // changing any byte of the body changes the hash
        let mut tampered = buf;
        tampered[100] ^= 1;
        assert_ne!(sha256(&tampered), h1);
        // body length matches the constant
        assert_eq!(RECORD_BODY_LEN, 255);
    }

    #[test]
    fn zero_padded_regions_are_canonical() {
        let mut a = [Region::default(); MAX_REGIONS];
        a[0] = Region::new(1, 2).unwrap();
        let r = Record {
            seq: 0,
            tensor_id: 1,
            regions: a,
            region_count: 1,
            old_digest: [0; 32],
            new_digest: [0; 32],
            quant_format: QuantFormat::F32,
            actor: 0,
            ts: 0,
            prev_hash: GENESIS_HASH,
            kind: Kind::Write,
        };
        assert!(r.regions_valid());
        let mut bad = r;
        bad.regions[3] = Region::new(9, 9).unwrap();
        assert!(!bad.regions_valid());
        bad.region_count = 0;
        assert!(!bad.regions_valid());
    }
}
