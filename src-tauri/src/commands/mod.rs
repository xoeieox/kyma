//! Tauri commands, one file per area. Each is a thin wrapper: lock the
//! database, call the module that owns the logic, and never hold the lock
//! across a model call. Registered in `lib.rs`.

pub mod audio;
pub mod backstage;
pub mod body;
pub mod budget;
pub mod bundles;
pub mod canon;
pub mod cards;
pub mod cast;
pub mod character;
pub mod chat;
pub mod corroboration;
pub mod create;
pub mod creation;
pub mod digest;
pub mod digestion;
pub mod drafts;
pub mod edges;
pub mod encounter;
pub mod rules;
pub mod settings;
pub mod enrichment;
pub mod explore;
pub mod game_systems;
pub mod grow;
pub mod guide;
pub mod gui_scenario;
pub mod journal;
pub mod kinds;
pub mod library;
pub mod links;
pub mod lore;
pub mod lorebook;
pub mod playground;
pub mod propagation;
pub mod powers;
pub mod render;
pub mod community;
pub mod seams;
pub mod review;
pub mod scenes;
pub mod search;
pub mod sessions;
pub mod setups;
pub mod st_chat;
pub mod stcard;
pub mod summary;
pub mod trackers;
pub mod world_primitives;

#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod seams_tests;
#[cfg(test)]
mod community_tests;
