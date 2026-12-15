//! The psychology mod (D-168, split S7): archetypes, readings and the
//! decomposition that reads a card into them. Its data is the archetypes
//! pack. Through its hooks (`hooks.rs`, `PSYCHOLOGY`) it gives the engine
//! speaker weights and the catalog scenes are written against.
#[allow(dead_code)] // engine lands in S0; commands wire it in S1 (cast view)
pub mod archetypes;
pub mod decompose;
pub mod hooks;
pub mod primitives;
pub mod reading_queue;
pub mod readings;
pub mod scenes;
pub mod species;

pub use hooks::PSYCHOLOGY;
