//! The engine (D-167): the ledger, the commit gate, the turn, the records
//! and the model seats. No screen and no Tauri here; it never reaches into a
//! mod or the app (the boundary test in `boundaries.rs` holds it to that).
pub mod agent;
pub mod branch;
pub mod budget;
pub mod bundles;
pub mod canon;
pub mod chance;
pub mod claims;
pub mod chat;
pub mod checks;
pub mod compaction;
pub mod consent;
pub mod digest;
pub mod gate;
pub mod constants;
pub mod library;
pub mod lineage;
pub mod lore;
pub mod packs;
pub mod llm;
pub mod play;
pub mod replies;
pub mod registry;
pub mod rounds;
pub mod rules;
pub mod scenes;
pub mod seam;
pub mod schema;
pub mod fields;
pub mod kinds;
pub mod settings;
pub mod staging;
pub mod things;
pub mod turn;
pub mod vault;
pub mod world;
