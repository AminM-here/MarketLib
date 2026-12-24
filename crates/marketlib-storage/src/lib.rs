//! Implementations of the core `Store` trait.

mod columns;
mod disk;
mod memory;
mod merge;

pub use disk::ParquetStore;
pub use memory::MemoryStore;
