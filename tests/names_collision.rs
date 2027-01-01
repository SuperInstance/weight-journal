//! Truncation-collision pair: the side table refuses the second name.
//! The pair was found by an offline search and checked with an independent
//! SHA-256. The test fails if the names stop colliding.

use weight_journal::{tensor_id_from_name, NameError, NameTable};

/// Distinct 8-byte names whose SHA-256 prefixes agree.
const NAME_A: [u8; 8] = [0xfe, 0x77, 0x88, 0x38, 0x0b, 0xde, 0x30, 0x8d];
const NAME_B: [u8; 8] = [0x44, 0x8b, 0x66, 0x15, 0x17, 0x86, 0x37, 0x60];
const SHARED_ID: u64 = 0x4e11_1525_5ac6_e350;

#[test]
fn truncation_collision_pair_is_refused_not_merged() {
    assert_ne!(NAME_A, NAME_B);
    let id_a = tensor_id_from_name(&NAME_A);
    let id_b = tensor_id_from_name(&NAME_B);
    assert_eq!(id_a, SHARED_ID);
    assert_eq!(id_b, SHARED_ID);

    let mut table = NameTable::new();
    assert_eq!(table.insert(&NAME_A).unwrap(), SHARED_ID);
    match table.insert(&NAME_B) {
        Err(NameError::Collision {
            id,
            existing,
            incoming,
        }) => {
            assert_eq!(id, SHARED_ID);
            assert_eq!(existing, NAME_A);
            assert_eq!(incoming, NAME_B);
        }
        other => panic!("expected Collision, got {other:?}"),
    }
    assert_eq!(table.len(), 1);
    assert_eq!(table.name_of(SHARED_ID).unwrap(), NAME_A);
    assert_eq!(table.id_of(&NAME_A).unwrap(), SHARED_ID);
    assert_eq!(table.id_of(&NAME_B), Err(NameError::UnknownName));
    eprintln!(
        "collision pair refused: names 2/2 distinct, shared id {:016x}, table len {}/1",
        SHARED_ID,
        table.len()
    );
}
