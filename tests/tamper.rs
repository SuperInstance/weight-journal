//! Tamper detection: the falsifiable MVP.
//!
//! Acceptance: every single-byte mutation of a canonical encoding is caught,
//! and a mutation inside a record body localizes to that record's exact index.

use common::SplitMix64;
use weight_journal::record::Region;
use weight_journal::{DecodeError, Journal, VerifyError};

mod common;

/// Build a `count`-record journal with deterministic content.
fn fixture<const N: usize>(count: usize) -> Journal<N> {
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

#[test]
fn exhaustive_single_byte_tamper_64_records() {
    const COUNT: usize = 64;
    let j = fixture::<COUNT>(COUNT);
    let bytes = j.to_vec();
    let mut caught = 0usize;
    let mut missed = 0usize;
    for i in 0..bytes.len() {
        let mut t = bytes.clone();
        t[i] ^= 0x01;
        match Journal::<COUNT>::from_bytes(&t) {
            Err(_) => caught += 1,
            Ok(decoded) => {
                // If decode somehow succeeded, the chain must still fail.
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
        "exhaustive: {} bytes, {} caught, {} missed",
        bytes.len(),
        caught,
        missed
    );
    assert_eq!(missed, 0, "tamper detection must be 100%");
    assert_eq!(caught, bytes.len());
}

#[test]
fn tamper_localizes_to_exact_record_index() {
    const COUNT: usize = 32;
    let j = fixture::<COUNT>(COUNT);
    let bytes = j.to_vec();
    let record_len = weight_journal::encoding::ENCODED_RECORD_LEN;
    let header = weight_journal::encoding::HEADER_LEN;
    // One probe byte per record, inside its body (seq field) and inside its
    // stored hash: both must fail with InvalidRecord{index}.
    for i in 0..COUNT {
        let base = header + i * record_len;
        let mut t1 = bytes.clone();
        t1[base] ^= 0x80; // seq high byte
        match Journal::<COUNT>::from_bytes(&t1) {
            Err(DecodeError::InvalidRecord { index }) => {
                assert_eq!(index, i, "record {} seq tamper", i)
            }
            other => panic!("record {} seq tamper: unexpected {:?}", i, other),
        }
        let mut t2 = bytes.clone();
        t2[base + weight_journal::record::RECORD_BODY_LEN] ^= 0x01; // stored hash low byte
        match Journal::<COUNT>::from_bytes(&t2) {
            Err(DecodeError::InvalidRecord { index }) => {
                assert_eq!(index, i, "record {} hash tamper", i)
            }
            other => panic!("record {} hash tamper: unexpected {:?}", i, other),
        }
    }
}

#[test]
fn in_memory_slot_tamper_localizes() {
    const COUNT: usize = 16;
    let j = fixture::<COUNT>(COUNT);
    assert!(j.verify_chain().is_ok());
    for i in 0..COUNT {
        let mut jj = j.clone();
        let slot = jj.get_mut(i).unwrap();
        slot.record.new_digest[13] ^= 0x40;
        match jj.verify_chain() {
            Err(VerifyError::DigestMismatch { index }) => assert_eq!(index, i),
            other => panic!("unexpected {:?}", other),
        }
    }
    // prev_hash tamper also localizes (it is inside the hashed body).
    let mut jj = j.clone();
    jj.get_mut(5).unwrap().record.prev_hash[0] ^= 0xff;
    match jj.verify_chain() {
        Err(VerifyError::DigestMismatch { index }) => assert_eq!(index, 5),
        other => panic!("unexpected {:?}", other),
    }
}

#[test]
fn randomized_tamper_1000_records() {
    // Journal<1000> is a ~300 KB fixed slab; in debug builds several such
    // frames nest, so run the body on a thread with an explicit large stack.
    let handle = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(randomized_tamper_body)
        .unwrap();
    handle.join().unwrap();
}

fn randomized_tamper_body() {
    const COUNT: usize = 1000;
    let j = fixture::<COUNT>(COUNT);
    let bytes = j.to_vec();
    let mut rng = SplitMix64::new(0x0017_0000_0000_0001);
    let trials = 1000usize;
    let mut caught = 0usize;
    for _ in 0..trials {
        let idx = rng.below(bytes.len() as u64) as usize;
        let flip = 1u8 << rng.below(8);
        let mut t = bytes.clone();
        t[idx] ^= flip;
        let detected = match Journal::<COUNT>::from_bytes(&t) {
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
        "randomized: {} trials on {} bytes, {} caught",
        trials,
        bytes.len(),
        caught
    );
    assert_eq!(caught, trials, "tamper detection must be 100%");
}

#[test]
fn untampered_fixture_verifies_and_roundtrips() {
    const COUNT: usize = 200;
    let j = fixture::<COUNT>(COUNT);
    assert!(j.verify_chain().is_ok());
    let bytes = j.to_vec();
    let k = Journal::<COUNT>::from_bytes(&bytes).unwrap();
    assert!(k.verify_chain().is_ok());
    assert_eq!(k.to_vec(), bytes);
}
