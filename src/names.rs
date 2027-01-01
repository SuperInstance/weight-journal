//! Collision-safe tensor names for the truncated on-wire id.
//!
//! [`tensor_id_from_name`] keeps the first 8 bytes of the name's SHA-256.
//! Two distinct names can share that id. A [`NameTable`] stores the full
//! name beside the id and refuses a second distinct name that would bind
//! the same id. The refusal leaves the table unchanged. The journal
//! encoding itself is not widened: the on-wire id stays 64 bits.

use std::collections::BTreeMap;

use crate::record::tensor_id_from_name;

/// Why a name-table operation failed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum NameError {
    /// `incoming` hashes to an id already bound to a different name.
    /// The table is unchanged.
    Collision {
        /// Truncated id shared by both names.
        id: u64,
        /// Name already bound to `id`.
        existing: Vec<u8>,
        /// Name that was refused.
        incoming: Vec<u8>,
    },
    /// No name is bound to this id.
    UnknownId,
    /// This exact name was never inserted.
    UnknownName,
}

/// Name side table. One truncated id binds at most one name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct NameTable {
    by_id: BTreeMap<u64, Vec<u8>>,
    by_name: BTreeMap<Vec<u8>, u64>,
}

impl NameTable {
    /// Empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of bound names.
    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    /// Whether the table is empty.
    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    /// Bind `name` to [`tensor_id_from_name`].
    ///
    /// Inserting the same name again is idempotent and returns the id.
    /// Inserting a different name with the same truncated id returns
    /// [`NameError::Collision`] and does not store the new name.
    pub fn insert(&mut self, name: &[u8]) -> Result<u64, NameError> {
        let id = tensor_id_from_name(name);
        if let Some(existing) = self.by_id.get(&id) {
            if existing.as_slice() == name {
                return Ok(id);
            }
            return Err(NameError::Collision {
                id,
                existing: existing.clone(),
                incoming: name.to_vec(),
            });
        }
        self.by_id.insert(id, name.to_vec());
        self.by_name.insert(name.to_vec(), id);
        Ok(id)
    }

    /// Id bound to this exact name.
    pub fn id_of(&self, name: &[u8]) -> Result<u64, NameError> {
        self.by_name
            .get(name)
            .copied()
            .ok_or(NameError::UnknownName)
    }

    /// The single name bound to `id`.
    ///
    /// A colliding second name is never stored, so this lookup cannot
    /// silently pick one of two names.
    pub fn name_of(&self, id: u64) -> Result<&[u8], NameError> {
        self.by_id
            .get(&id)
            .map(Vec::as_slice)
            .ok_or(NameError::UnknownId)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_names_bind_and_repeat_insert_is_idempotent() {
        let mut table = NameTable::new();
        let a = table.insert(b"blk.0.attn_q.weight").unwrap();
        let again = table.insert(b"blk.0.attn_q.weight").unwrap();
        let b = table.insert(b"blk.0.attn_k.weight").unwrap();
        assert_eq!(a, again);
        assert_ne!(a, b);
        assert_eq!(table.len(), 2);
        assert_eq!(table.name_of(a).unwrap(), b"blk.0.attn_q.weight");
        assert_eq!(table.id_of(b"blk.0.attn_k.weight").unwrap(), b);
    }

    #[test]
    fn unknown_lookups_fail() {
        let table = NameTable::new();
        assert_eq!(table.id_of(b"missing"), Err(NameError::UnknownName));
        assert_eq!(table.name_of(1), Err(NameError::UnknownId));
        assert!(table.is_empty());
    }
}
