//! `weight-journal`: an append-only, hash-chained journal for live weight
//! edits.
//!
//! A running weight editor's write log becomes inspectable evidence: every
//! record names the tensor regions it touched (by stable id and byte range),
//! the old and new digests, the storage format, the actor and a hybrid
//! logical-clock timestamp, and links to the previous record by hash.
//!
//! # What the crate does
//!
//! - [`Journal`]: fixed-capacity, append-only, hash-chained slab (no heap in
//!   the core). [`Journal::verify_chain`] fails at the **exact record index**
//!   of any single-byte tamper — the falsifiable MVP of this crate.
//! - [`record`]: fixed-size [`Record`], [`Region`], [`QuantFormat`], [`Kind`],
//!   [`Hlc`] (join semantics = `max`) and [`tensor_id_from_name`].
//! - [`sha256`]: streaming SHA-256 implemented from FIPS 180-4; no heap.
//! - [`encoding`]: canonical byte encoding (magic `WLJN`, version 1) with a
//!   single valid byte string per journal; [`encoding::encoding_digest`]
//!   fingerprints it.
//! - [`mod@merge`] (feature `std`): two journals from concurrent actors merge as a
//!   join-semilattice over record sets — commutative, associative, idempotent;
//!   same-tensor region overlaps between actors are **reported** as conflicts,
//!   never silently resolved.
//! - [`adapter`] (feature `std`): maps a journal run onto the
//!   `verdict-log/run/v1` record shape without depending on that crate; the
//!   field mapping table lives in `docs/verdict-log-mapping.md`.
//!
//! # Feature layout
//!
//! Default feature `std` adds `Vec`-based conveniences (`to_vec`, `merge`,
//! `adapter`). Build with `--no-default-features` for the `no_std`, heap-free
//! core: records, journal, chain verification and buffer-based encoding.
//!
//! # What the crate does not do
//!
//! It does not touch a running engine, parse GGUF, or integrate with any live
//! editor; it is storage, merge and verification only. See `README.md` for the
//! honest demand statement and the clean-room note.
//!
//! With the default `std` feature, [`GrowableJournal`] lifts the fixed slab
//! and [`NameTable`] refuses a second tensor name that truncates to an id
//! already bound. The no_std [`Journal`] slab is unchanged.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![doc = include_str!("../README.md")]

pub mod encoding;
pub mod journal;
pub mod record;
pub mod sha256;

#[cfg(feature = "std")]
pub mod adapter;
#[cfg(feature = "std")]
pub mod growable;
#[cfg(feature = "std")]
pub mod merge;
#[cfg(feature = "std")]
pub mod names;

pub use encoding::{encoding_digest, DecodeError, MAGIC, VERSION};
pub use journal::{AppendError, DefaultJournal, Journal, Slot, VerifyError, DEFAULT_CAPACITY};
pub use record::{
    tensor_id_from_name, Hlc, Kind, QuantFormat, Record, Region, GENESIS_HASH, MAX_REGIONS,
    RECORD_BODY_LEN,
};

#[cfg(feature = "std")]
pub use growable::GrowableJournal;
#[cfg(feature = "std")]
pub use merge::{
    merge, merge_records, Conflict, ConflictKind, MergeSummary, MergedJournal,
    MERGE_INDEX_THRESHOLD,
};
#[cfg(feature = "std")]
pub use names::{NameError, NameTable};
