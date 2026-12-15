//! The Kyma app's own tables (split S8): saved setups, Create's drafts and
//! With Kyma talks, the Journal, Backstage and the guide's test table. Each
//! step keeps its number from the old single history (`engine::schema`).

use crate::schema::{Do, Schema, Step};

pub static SCHEMA: Schema = Schema {
    owner: "app",
    steps: &[
        Step { legacy: 5, does: Do::Sql(crate::setups::SETUPS_SCHEMA) },
        Step { legacy: 6, does: Do::Sql(crate::create::CREATE_SCHEMA) },
        Step { legacy: 12, does: Do::Sql(crate::assist::ASSIST_SCHEMA_V12) },
        Step { legacy: 13, does: Do::Sql(crate::assist::ASSIST_SCHEMA_V13) },
        Step { legacy: 14, does: Do::Sql(crate::scene_assist::SCENE_ASSIST_SCHEMA_V14) },
        // Sittings, the Journal, and designer test beats (Kyma Canon).
        Step { legacy: 22, does: Do::Sql(crate::journal::SCHEMA_V22) },
        // Backstage: the talk with Kyma, and entrances set for later (Canon handoff part 2).
        Step { legacy: 23, does: Do::Sql(crate::backstage::SCHEMA_V23) },
        // The test table: results of the guide's tests and bug notes.
        Step { legacy: 26, does: Do::Sql(crate::guide_tests::SCHEMA_V26) },
        // One Create layout (D-191): monsters get a With Kyma conversation; items, settings, scenes and monsters get materials.
        Step { legacy: 31, does: Do::Sql(crate::assist::ASSIST_SCHEMA_V31) },
        // SillyTavern chat import: the file as received and where each of its lines went.
        Step { legacy: 0, does: Do::Sql(crate::st_chat::SCHEMA_ST_CHAT) },
        // Grow from a lorebook (B2): what you chose for each name a book could be, and cards a grown character follows.
        Step { legacy: 0, does: Do::Sql(crate::grow::SCHEMA_GROW) },
        // Roster age edits, kept beside the versions they made (N3; D-295).
        Step { legacy: 0, does: Do::Sql(crate::met::SCHEMA_MET) },
        // Provider-lane auth generalization: model_setup gains auth + headers
        // (kyma-provider-lanes-d1). v-numbered in the old history's sequence
        // (max was v32); rides the post-split ladder as a legacy-0 step.
        // Guarded by PRAGMA table_info inside, so a library that already has
        // the columns replays it cleanly.
        Step { legacy: 0, does: Do::Run(crate::setups::setups_schema_v33) },
        // G2 (kyma-engine-borrowings-v0): model_setup gains context_window,
        // the saved setup's context window for the prompt budget. v-numbered
        // after v33 in the old history's sequence; rides the post-split ladder
        // as a legacy-0 step. Guarded by PRAGMA table_info inside (the v33
        // idempotent pattern), so a library that already has the column
        // replays it cleanly.
        Step { legacy: 0, does: Do::Run(crate::setups::setups_schema_v34) },
    ],
};
