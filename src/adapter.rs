//! Mapping from journal runs onto the `verdict-log/run/v1` record shape.
//!
//! This module emits JSON objects whose keys and value types follow the
//! published `verdict-log/run/v1` schema (all 14 core keys always present, in
//! canonical order, plus the optional `extensions` slot). It does **not**
//! depend on the `verdict-log` crate; the mapping table that justifies every
//! field lives in `docs/verdict-log-mapping.md`.
//!
//! Two emitters:
//!
//! - [`run_record`]: one CheckRun describing the whole journal (chain status,
//!   record count, conflicts, encoding digest).
//! - [`record_runs`]: one CheckRun per journal record (each weight write as an
//!   individual checked artifact).

use crate::journal::Journal;
use crate::record::Record;

/// Schema identifier this module targets (for documentation; the crate does
/// not depend on the schema's implementation).
pub const TARGET_SCHEMA: &str = "verdict-log/run/v1";

/// Tool name emitted in every record.
pub const TOOL: &str = "weight-journal";

/// Crate version emitted in `tool_version`.
pub const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");

/// One CheckRun for a whole journal run.
///
/// Status mapping (see `docs/verdict-log-mapping.md`):
///
/// - chain verifies and zero conflicts -> `pass`
/// - chain verifies, conflicts reported -> `pass` (conflicts are findings,
///   listed in `diagnostic` and `extensions.weight_journal.conflicts`)
/// - chain broken -> `no_verdict` with cause `broken_input` (a tampered or
///   truncated journal is malformed input, never a rejection)
/// - empty journal -> `no_verdict` with cause `not_run`
pub fn run_record<const N: usize>(journal: &Journal<N>) -> String {
    let conflicts = journal.self_conflicts();
    let (status, cause, diagnostic) = match journal.verify_chain() {
        Ok(()) => {
            let diag = format!(
                "{} record(s), {} actor(s), {} conflict(s); chain verified",
                journal.len(),
                distinct_actors(journal),
                conflicts.len()
            );
            ("pass", None, diag)
        }
        Err(e) => {
            let diag = format!("chain broken: {:?}", e);
            ("no_verdict", Some("broken_input"), diag)
        }
    };
    let (status, cause, diagnostic) = if journal.is_empty() {
        (
            "no_verdict",
            Some("not_run"),
            "empty journal: no writes recorded".to_string(),
        )
    } else {
        (status, cause, diagnostic)
    };

    let encoded = journal.to_vec();
    let digest = crate::encoding::encoding_digest(&encoded);
    let mut hex = [0u8; 64];
    crate::sha256::hex_digest(&mut hex, &digest).expect("64 bytes");

    let first_ts = journal
        .get(0)
        .map(|s| crate::record::Hlc(s.record.ts).physical_ms());
    let last_ts = if journal.is_empty() {
        None
    } else {
        journal
            .get(journal.len() - 1)
            .map(|s| crate::record::Hlc(s.record.ts).physical_ms())
    };

    let mut out = String::new();
    out.push('{');
    json_kv_start(&mut out, "check");
    json_string(&mut out, "weight-journal");
    out.push(',');
    json_kv_start(&mut out, "tool");
    json_string(&mut out, TOOL);
    out.push(',');
    json_kv_start(&mut out, "tool_version");
    json_string(&mut out, TOOL_VERSION);
    out.push(',');
    json_kv_start(&mut out, "started_at");
    match first_ts {
        Some(ms) => json_string(&mut out, &rfc3339_from_ms(ms)),
        None => out.push_str("null"),
    }
    out.push(',');
    json_kv_start(&mut out, "ended_at");
    match last_ts {
        Some(ms) => json_string(&mut out, &rfc3339_from_ms(ms)),
        None => out.push_str("null"),
    }
    out.push(',');
    json_kv_start(&mut out, "exit_code");
    out.push_str("null");
    out.push(',');
    json_kv_start(&mut out, "status");
    json_string(&mut out, status);
    out.push(',');
    json_kv_start(&mut out, "cause");
    match cause {
        Some(c) => json_string(&mut out, c),
        None => out.push_str("null"),
    }
    out.push(',');
    json_kv_start(&mut out, "coverage");
    let checked: u64 = journal
        .iter()
        .flat_map(|s| s.record.regions.iter().take(s.record.region_count as usize))
        .map(|r| r.len)
        .sum();
    out.push_str(&format!(
        "{{\"checked\":{},\"total\":{},\"unit\":\"region_bytes\"}}",
        checked, checked
    ));
    out.push(',');
    json_kv_start(&mut out, "peak_mem_bytes");
    out.push_str("null");
    out.push(',');
    json_kv_start(&mut out, "diagnostic");
    json_string(&mut out, &diagnostic);
    out.push(',');
    json_kv_start(&mut out, "artifact");
    json_string(&mut out, "weight-journal-encoding");
    out.push(',');
    json_kv_start(&mut out, "artifact_digest");
    json_string(
        &mut out,
        &format!("sha256:{}", std::str::from_utf8(&hex).unwrap()),
    );
    out.push(',');
    json_kv_start(&mut out, "timeline");
    out.push('[');
    for (i, slot) in journal.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        timeline_event(&mut out, slot.record);
    }
    out.push(']');
    out.push(',');
    json_kv_start(&mut out, "extensions");
    out.push_str("{\"weight_journal\":{");
    out.push_str(&format!(
        "\"count\":{},\"head_hash\":\"{}\",",
        journal.len(),
        hex_of(&journal.head_hash())
    ));
    out.push_str(&format!(
        "\"conflicts\":[{}]]}}",
        conflicts_json(&conflicts)
    ));
    out.push('}');
    out
}

/// One CheckRun per journal record.
pub fn record_runs<const N: usize>(journal: &Journal<N>) -> Vec<String> {
    journal.iter().map(|slot| record_run(slot.record)).collect()
}

/// CheckRun for a single record.
pub fn record_run(record: Record) -> String {
    let mut hex = [0u8; 64];
    crate::sha256::hex_digest(&mut hex, &record.new_digest).expect("64 bytes");
    let mut out = String::new();
    out.push('{');
    json_kv_start(&mut out, "check");
    json_string(&mut out, record.kind.name());
    out.push(',');
    json_kv_start(&mut out, "tool");
    json_string(&mut out, TOOL);
    out.push(',');
    json_kv_start(&mut out, "tool_version");
    json_string(&mut out, TOOL_VERSION);
    out.push(',');
    json_kv_start(&mut out, "started_at");
    out.push_str("null");
    out.push(',');
    json_kv_start(&mut out, "ended_at");
    json_string(
        &mut out,
        &rfc3339_from_ms(crate::record::Hlc(record.ts).physical_ms()),
    );
    out.push(',');
    json_kv_start(&mut out, "exit_code");
    out.push_str("null");
    out.push(',');
    json_kv_start(&mut out, "status");
    json_string(&mut out, "pass");
    out.push(',');
    json_kv_start(&mut out, "cause");
    out.push_str("null");
    out.push(',');
    json_kv_start(&mut out, "coverage");
    let bytes: u64 = record
        .regions
        .iter()
        .take(record.region_count as usize)
        .map(|r| r.len)
        .sum();
    out.push_str(&format!(
        "{{\"checked\":{},\"total\":{},\"unit\":\"region_bytes\"}}",
        bytes, bytes
    ));
    out.push(',');
    json_kv_start(&mut out, "peak_mem_bytes");
    out.push_str("null");
    out.push(',');
    json_kv_start(&mut out, "diagnostic");
    json_string(
        &mut out,
        &format!(
            "seq={} tensor={:016x} actor={} quant={} regions={} prev={}",
            record.seq,
            record.tensor_id,
            record.actor,
            record.quant_format.name(),
            record.region_count,
            hex_of(&record.prev_hash)
        ),
    );
    out.push(',');
    json_kv_start(&mut out, "artifact");
    json_string(&mut out, &format!("tensor:{:016x}", record.tensor_id));
    out.push(',');
    json_kv_start(&mut out, "artifact_digest");
    json_string(
        &mut out,
        &format!("sha256:{}", std::str::from_utf8(&hex).unwrap()),
    );
    out.push(',');
    json_kv_start(&mut out, "timeline");
    out.push('[');
    timeline_event(&mut out, record);
    out.push(']');
    out.push(',');
    json_kv_start(&mut out, "extensions");
    out.push_str("{\"weight_journal_record\":{");
    out.push_str(&format!(
        "\"seq\":{},\"tensor_id\":{},\"actor\":{},\"ts\":{},",
        record.seq, record.tensor_id, record.actor, record.ts
    ));
    out.push_str(&format!(
        "\"quant_format\":\"{}\",\"kind\":\"{}\",",
        record.quant_format.name(),
        record.kind.name()
    ));
    out.push_str(&format!(
        "\"old_digest\":\"{}\",\"new_digest\":\"{}\",",
        hex_of(&record.old_digest),
        hex_of(&record.new_digest)
    ));
    out.push_str(&format!(
        "\"prev_hash\":\"{}\",\"record_hash\":\"{}\"",
        hex_of(&record.prev_hash),
        hex_of(&record.hash())
    ));
    out.push_str(&regions_json(&record));
    out.push_str("}}}");
    out.push('}');
    out
}

fn regions_json(record: &Record) -> String {
    let mut s = String::from(",\"regions\":[");
    for (i, r) in record
        .regions
        .iter()
        .take(record.region_count as usize)
        .enumerate()
    {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!("{{\"offset\":{},\"len\":{}}}", r.offset, r.len));
    }
    s.push(']');
    s
}

fn timeline_event(out: &mut String, record: Record) {
    out.push('{');
    out.push_str("\"at\":");
    json_string(
        out,
        &rfc3339_from_ms(crate::record::Hlc(record.ts).physical_ms()),
    );
    out.push_str(",\"event\":");
    json_string(out, record.kind.name());
    out.push_str(",\"detail\":");
    json_string(
        out,
        &format!(
            "seq={} tensor={:016x} actor={} quant={} old={} new={}",
            record.seq,
            record.tensor_id,
            record.actor,
            record.quant_format.name(),
            hex_of(&record.old_digest),
            hex_of(&record.new_digest)
        ),
    );
    out.push('}');
}

fn conflicts_json(conflicts: &[crate::merge::Conflict]) -> String {
    let mut s = String::new();
    for (i, c) in conflicts.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"kind\":\"{}\",\"tensor_id\":{},\"left_actor\":{},\"left_seq\":{},\"left_offset\":{},\"left_len\":{},\"right_actor\":{},\"right_seq\":{},\"right_offset\":{},\"right_len\":{}}}",
            match c.kind {
                crate::merge::ConflictKind::RegionOverlap => "region_overlap",
                crate::merge::ConflictKind::LaneDivergence => "lane_divergence",
            },
            c.tensor_id, c.left_actor, c.left_seq, c.left_offset, c.left_len,
            c.right_actor, c.right_seq, c.right_offset, c.right_len
        ));
    }
    s
}

fn distinct_actors<const N: usize>(journal: &Journal<N>) -> usize {
    let mut actors: Vec<u32> = journal.iter().map(|s| s.record.actor).collect();
    actors.sort_unstable();
    actors.dedup();
    actors.len()
}

fn hex_of(digest: &[u8; 32]) -> String {
    let mut hex = [0u8; 64];
    crate::sha256::hex_digest(&mut hex, digest).expect("64 bytes");
    std::str::from_utf8(&hex).unwrap().to_string()
}

fn json_kv_start(out: &mut String, key: &str) {
    out.push('"');
    out.push_str(key);
    out.push_str("\":");
}

/// JSON string value with minimal escaping (quotes, backslash, control
/// characters). Emitted strings here are hex, integers and fixed labels.
fn json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// RFC 3339 UTC timestamp from milliseconds since the Unix epoch (seconds
/// resolution; sub-second digits are truncated).
pub fn rfc3339_from_ms(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        y,
        m,
        d,
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

/// Howard Hinnant's `civil_from_days`: days from 1970-01-01 to a proleptic
/// Gregorian (year, month, day).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Hlc, Kind, QuantFormat, Region};

    #[test]
    fn civil_dates_known_vectors() {
        assert_eq!(rfc3339_from_ms(1_700_000_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(rfc3339_from_ms(0), "1970-01-01T00:00:00Z");
        // 2024-02-29T00:00:00Z = 1709164800 s
        assert_eq!(rfc3339_from_ms(1_709_164_800_000), "2024-02-29T00:00:00Z");
    }

    fn sample() -> crate::journal::Journal<4> {
        let mut j = crate::journal::Journal::new();
        j.append(
            crate::record::tensor_id_from_name(b"blk.0.attn_q.weight"),
            &[Region::new(0, 32).unwrap()],
            [1; 32],
            [2; 32],
            QuantFormat::Q4_K,
            7,
            Hlc::new(1_700_000_000_000, 0).unwrap().0,
            Kind::Write,
        )
        .unwrap();
        j
    }

    #[test]
    fn run_record_has_all_core_keys() {
        let j = sample();
        let s = run_record(&j);
        for key in [
            "check",
            "tool",
            "tool_version",
            "started_at",
            "ended_at",
            "exit_code",
            "status",
            "cause",
            "coverage",
            "peak_mem_bytes",
            "diagnostic",
            "artifact",
            "artifact_digest",
            "timeline",
            "extensions",
        ] {
            assert!(s.contains(&format!("\"{}\"", key)), "missing key {}", key);
        }
        assert!(s.contains("\"status\":\"pass\""));
        assert!(s.contains("2023-11-14T22:13:20Z"));
        assert!(s.starts_with('{') && s.ends_with('}'));
    }

    #[test]
    fn empty_journal_is_not_run() {
        let j = crate::journal::Journal::<4>::new();
        let s = run_record(&j);
        assert!(s.contains("\"status\":\"no_verdict\""));
        assert!(s.contains("\"cause\":\"not_run\""));
    }

    #[test]
    fn record_runs_one_per_record() {
        let j = sample();
        let runs = record_runs(&j);
        assert_eq!(runs.len(), 1);
        assert!(runs[0].contains("\"check\":\"write\""));
        assert!(runs[0].contains("\"status\":\"pass\""));
    }
}
