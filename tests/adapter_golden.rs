//! Adapter golden tests: journal runs mapped onto verdict-log/run/v1 shape.

mod common;

use weight_journal::adapter::{record_runs, run_record, TARGET_SCHEMA, TOOL, TOOL_VERSION};
use weight_journal::record::{Hlc, Kind, QuantFormat, Region};
use weight_journal::{Journal, VerifyError};

fn fixture() -> Journal<8> {
    let mut j = Journal::<8>::new();
    j.append(
        weight_journal::tensor_id_from_name(b"blk.0.attn_q.weight"),
        &[Region::new(0, 32).unwrap()],
        common::digest_of(1),
        common::digest_of(2),
        QuantFormat::Q4_K,
        7,
        Hlc::new(1_700_000_000_000, 0).unwrap().0,
        Kind::Write,
    )
    .unwrap();
    j.append(
        weight_journal::tensor_id_from_name(b"blk.0.attn_k.weight"),
        &[Region::new(0, 16).unwrap(), Region::new(64, 16).unwrap()],
        common::digest_of(3),
        common::digest_of(4),
        QuantFormat::Q8_0,
        7,
        Hlc::new(1_700_000_001_000, 1).unwrap().0,
        Kind::Restore,
    )
    .unwrap();
    j
}

#[test]
fn run_record_targets_the_schema_and_has_all_keys() {
    let j = fixture();
    let s = run_record(&j);
    assert_eq!(TARGET_SCHEMA, "verdict-log/run/v1");
    for key in [
        "\"check\":",
        "\"tool\":",
        "\"tool_version\":",
        "\"started_at\":",
        "\"ended_at\":",
        "\"exit_code\":",
        "\"status\":",
        "\"cause\":",
        "\"coverage\":",
        "\"peak_mem_bytes\":",
        "\"diagnostic\":",
        "\"artifact\":",
        "\"artifact_digest\":",
        "\"timeline\":",
        "\"extensions\":",
    ] {
        assert!(s.contains(key), "missing {}", key);
    }
    assert!(s.contains(&format!("\"tool\":\"{}\"", TOOL)));
    assert!(s.contains(&format!("\"tool_version\":\"{}\"", TOOL_VERSION)));
    assert!(s.contains("\"status\":\"pass\""));
    assert!(s.contains("\"cause\":null"));
    // timestamps from the HLC physical component
    assert!(s.contains("2023-11-14T22:13:20Z"));
    assert!(s.contains("2023-11-14T22:13:21Z"));
    // artifact_digest is sha256 of the canonical encoding
    let digest = weight_journal::encoding_digest(&j.to_vec());
    let mut hex = [0u8; 64];
    weight_journal::sha256::hex_digest(&mut hex, &digest).unwrap();
    let hex_str = std::str::from_utf8(&hex).unwrap();
    assert!(s.contains(&format!("\"artifact_digest\":\"sha256:{}\"", hex_str)));
    // balanced braces/brackets (crude JSON sanity)
    let open = s.matches('{').count() + s.matches('[').count();
    let close = s.matches('}').count() + s.matches(']').count();
    assert_eq!(open, close);
}

#[test]
fn broken_chain_maps_to_no_verdict_broken_input() {
    let mut j = fixture();
    j.get_mut(1).unwrap().record.new_digest[0] ^= 0xff;
    assert!(matches!(
        j.verify_chain(),
        Err(VerifyError::DigestMismatch { index: 1 })
    ));
    let s = run_record(&j);
    assert!(s.contains("\"status\":\"no_verdict\""));
    assert!(s.contains("\"cause\":\"broken_input\""));
    assert!(s.contains("chain broken"));
}

#[test]
fn empty_journal_maps_to_not_run() {
    let j = Journal::<8>::new();
    let s = run_record(&j);
    assert!(s.contains("\"status\":\"no_verdict\""));
    assert!(s.contains("\"cause\":\"not_run\""));
    assert!(s.contains("\"started_at\":null"));
    assert!(s.contains("\"ended_at\":null"));
}

#[test]
fn per_record_runs_carry_kind_and_digests() {
    let j = fixture();
    let runs = record_runs(&j);
    assert_eq!(runs.len(), 2);
    assert!(runs[0].contains("\"check\":\"write\""));
    assert!(runs[1].contains("\"check\":\"restore\""));
    assert!(runs[1].contains("\"unit\":\"region_bytes\""));
    // record 1 has two regions: 16 + 16 = 32 bytes covered
    assert!(runs[1].contains("\"checked\":32,\"total\":32"));
    // artifact names the tensor id
    let tid = weight_journal::tensor_id_from_name(b"blk.0.attn_k.weight");
    assert!(runs[1].contains(&format!("\"artifact\":\"tensor:{:016x}\"", tid)));
    // extensions carry the full record payload
    assert!(runs[0].contains("weight_journal_record"));
    assert!(runs[0].contains("record_hash"));
}

#[test]
fn conflicts_are_reported_in_extensions_not_resolved() {
    // One journal, two actors, overlapping regions: the chain still verifies,
    // the conflict is reported as a finding.
    let mut j = Journal::<8>::new();
    for actor in [1u32, 2u32] {
        j.append(
            100,
            &[Region::new(0, 32).unwrap()],
            common::digest_of(actor as u8),
            common::digest_of((actor + 9) as u8),
            QuantFormat::Q8_0,
            actor,
            1_700_000_000_000,
            Kind::Write,
        )
        .unwrap();
    }
    let s = run_record(&j);
    assert!(s.contains("\"status\":\"pass\""));
    assert!(s.contains("1 conflict(s)"));
    assert!(s.contains("region_overlap"));
}
