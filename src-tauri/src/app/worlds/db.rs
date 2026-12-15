//! The Worlds half's storage: the worlds-and-campaigns index (`index.db`) and one
//! `world.db` per world, with every query for them. The Kyma half's data is in
//! `library.db` (see `library::migrate`).

use rusqlite::Connection;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::cpu::enrichment::EnrichmentPlan;
use crate::models::{World, Campaign, Seed, WorldCard, WorldEdge, ExplorationExchange, Session, SessionEntry, SessionFlag, SessionCardTouch, PlayerCharacter, CharacterExchange, CardChangelog, CreationScenario, CreationAnswer, WorldPrimitive, PrimitiveDecompositionEntry, WorldArchetypePrimitive};

/// Managed state: worlds+campaigns index DB + currently open world DB.
///
/// Scope invariants:
/// - World-only commands (seed, cards, edges, explore, world graph/summary) require
///   `world_db` + `world_id` set. `campaign_id` is ignored.
/// - Campaign-scoped commands (sessions, characters, plot-seeds, seed QA, threads)
///   require both `world_id` and `campaign_id`. Error clearly if `campaign_id` is None.
/// - Opening a campaign auto-opens its world.
pub struct DbState {
    pub index_db: Mutex<Connection>,
    pub world_db: Mutex<Option<Connection>>,
    pub world_id: Mutex<Option<String>>,
    pub campaign_id: Mutex<Option<String>>,
    pub game_system: Mutex<Option<String>>,
    pub worlds_dir: PathBuf,
    /// Cached enrichment plan — avoids round-tripping full card content through the Tauri bridge.
    pub enrichment_plan: Mutex<Option<EnrichmentPlan>>,
}

// --- Index DB (worlds + campaigns lists, denormalized for browsing) ---

pub fn init_index_db(app_data_dir: &PathBuf) -> Connection {
    fs::create_dir_all(app_data_dir).expect("Failed to create app data directory");
    let db_path = app_data_dir.join("index.db");
    let conn = Connection::open(&db_path).expect("Failed to open index database");

    // Phase B clean-slate: if a legacy `campaigns` table exists without
    // `world_id`, drop it (and any partial `worlds` table) and recreate from
    // the current schema. Existing local data is intentionally discarded per
    // the clean-slate migration decision.
    let legacy = conn.query_row(
        "SELECT sql FROM sqlite_master WHERE type='table' AND name='campaigns'",
        [],
        |row| row.get::<_, String>(0),
    ).map(|sql| !sql.contains("world_id")).unwrap_or(false);
    if legacy {
        let _ = conn.execute_batch("DROP TABLE IF EXISTS campaigns; DROP TABLE IF EXISTS worlds;");
    }

    conn.execute_batch(INDEX_SCHEMA).expect("Failed to create index schema");
    apply_index_db_migrations(&conn).expect("Failed to apply index.db migrations");
    conn
}

/// Schema version expected for index.db after all migrations have been
/// applied. Bump this and add a matching arm in `apply_index_db_migrations`
/// for each new migration. Tracked in PRAGMA user_version, mirroring the
/// world.db pattern (additive-only, column guards, idempotent on retry).
const INDEX_DB_SCHEMA_VERSION: i32 = 1;

/// Additive, user_version-gated migrations for index.db. v1: playground
/// flag on campaigns (hidden CPU-owned backing). The column is also in
/// INDEX_SCHEMA for fresh installs; this arm covers pre-existing index.db
/// files, always ALTERing before any query references the column.
fn apply_index_db_migrations(conn: &Connection) -> Result<(), String> {
    let current: i32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| format!("PRAGMA user_version failed: {}", e))?;
    if current >= INDEX_DB_SCHEMA_VERSION {
        return Ok(());
    }
    if current < 1 {
        if !column_exists(conn, "campaigns", "is_playground")? {
            conn.execute_batch(
                "ALTER TABLE campaigns ADD COLUMN is_playground INTEGER NOT NULL DEFAULT 0;"
            ).map_err(|e| format!("Failed to add is_playground column: {}", e))?;
        }
        // Index lives in the migration (not INDEX_SCHEMA) so a legacy
        // campaigns table is always altered BEFORE the column is referenced,
        // mirroring the world.db anchor-index fix of 2026-10-06.
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_campaigns_playground ON campaigns(is_playground) WHERE is_playground = 1;"
        ).map_err(|e| format!("Failed to create playground index: {}", e))?;
    }
    conn.execute_batch(&format!("PRAGMA user_version = {}", INDEX_DB_SCHEMA_VERSION))
        .map_err(|e| format!("Failed to set index user_version: {}", e))?;
    Ok(())
}

const INDEX_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS worlds (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        seed_preview TEXT,
        deleted_at TEXT,
        created_at TEXT NOT NULL DEFAULT (datetime('now')),
        updated_at TEXT NOT NULL DEFAULT (datetime('now'))
    );

    CREATE TABLE IF NOT EXISTS campaigns (
        id TEXT PRIMARY KEY,
        world_id TEXT NOT NULL REFERENCES worlds(id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        game_system TEXT,
        campaign_seed TEXT,
        campaign_seed_preview TEXT,
        is_playground INTEGER NOT NULL DEFAULT 0,
        deleted_at TEXT,
        created_at TEXT NOT NULL DEFAULT (datetime('now')),
        updated_at TEXT NOT NULL DEFAULT (datetime('now'))
    );
    CREATE INDEX IF NOT EXISTS idx_campaigns_world ON campaigns(world_id);
";

// --- World DB (per-world, contains world data AND campaign-scoped rows) ---

pub fn world_dir(worlds_dir: &PathBuf, world_id: &str) -> PathBuf {
    worlds_dir.join(world_id)
}

pub fn init_world_db(worlds_dir: &PathBuf, world_id: &str) -> Result<Connection, String> {
    let dir = world_dir(worlds_dir, world_id);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create world directory: {}", e))?;
    let db_path = dir.join("world.db");
    let conn = Connection::open(&db_path).map_err(|e| format!("Failed to open world database: {}", e))?;
    conn.execute_batch("PRAGMA foreign_keys = ON;").map_err(|e| format!("Failed to enable foreign keys: {}", e))?;
    conn.execute_batch(WORLD_SCHEMA).map_err(|e| format!("Failed to create world schema: {}", e))?;
    apply_world_db_migrations(&conn)?;
    Ok(conn)
}

pub fn open_world_db(worlds_dir: &PathBuf, world_id: &str) -> Result<Option<Connection>, String> {
    let db_path = world_dir(worlds_dir, world_id).join("world.db");
    if db_path.exists() {
        let conn = Connection::open(&db_path).map_err(|e| format!("Failed to open world database: {}", e))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;").map_err(|e| format!("Failed to enable foreign keys: {}", e))?;
        conn.execute_batch(WORLD_SCHEMA).map_err(|e| format!("Failed to apply schema on open: {}", e))?;
        apply_world_db_migrations(&conn)?;
        Ok(Some(conn))
    } else {
        Ok(None)
    }
}

/// Schema version expected after all migrations have been applied.
/// Bump this and add a matching arm in `apply_world_db_migrations` for each new
/// migration. Tracked in PRAGMA user_version so we don't re-inspect the schema
/// on every open.
const WORLD_DB_SCHEMA_VERSION: i32 = 2;

/// Lightweight migrations for world.db, gated by PRAGMA user_version. Cheap on
/// already-up-to-date dbs (single PRAGMA read) and fully idempotent if interrupted
/// (each step uses CREATE/ALTER guards plus PRAGMA table_info as a fallback check).
fn apply_world_db_migrations(conn: &Connection) -> Result<(), String> {
    let current: i32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| format!("PRAGMA user_version failed: {}", e))?;
    if current >= WORLD_DB_SCHEMA_VERSION {
        return Ok(());
    }

    // v1: anchor flag on world_cards. Guard with column_exists so an interrupted
    // run that already applied the ALTER doesn't error out on retry.
    if current < 1 {
        if !column_exists(conn, "world_cards", "is_anchor")? {
            conn.execute_batch(
                "ALTER TABLE world_cards ADD COLUMN is_anchor INTEGER NOT NULL DEFAULT 0;"
            ).map_err(|e| format!("Failed to add is_anchor column: {}", e))?;
        }
        // Index creation lives here (not in WORLD_SCHEMA) so a legacy table is
        // always altered BEFORE any reference to the column. IF NOT EXISTS +
        // the column guard make this fully idempotent, including an interrupted
        // run that committed the ALTER but not the index.
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_world_cards_anchor ON world_cards(is_anchor) WHERE is_anchor = 1;"
        ).map_err(|e| format!("Failed to create anchor index: {}", e))?;
    }

    // v2 (kyma-playground-v0 r7 SS2/SS3): card world-info storage shape -
    // the editable persona_instructions card field, the verbatim
    // card_world_info blob, and the normalized card_lore_entries rows.
    // column_exists guards make an interrupted run retry cleanly (same
    // posture as v1); the new table is CREATE TABLE IF NOT EXISTS.
    if current < 2 {
        if !column_exists(conn, "world_cards", "card_world_info")? {
            conn.execute_batch(
                "ALTER TABLE world_cards ADD COLUMN card_world_info TEXT;"
            ).map_err(|e| format!("Failed to add card_world_info column: {}", e))?;
        }
        if !column_exists(conn, "world_cards", "persona_instructions")? {
            conn.execute_batch(
                "ALTER TABLE world_cards ADD COLUMN persona_instructions TEXT;"
            ).map_err(|e| format!("Failed to add persona_instructions column: {}", e))?;
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS card_lore_entries (
                id TEXT PRIMARY KEY,
                card_id TEXT NOT NULL REFERENCES world_cards(id) ON DELETE CASCADE,
                entry_key TEXT NOT NULL,
                content TEXT NOT NULL,
                position TEXT NOT NULL DEFAULT 'before_char',
                insertion_order INTEGER NOT NULL DEFAULT 0,
                enabled INTEGER NOT NULL DEFAULT 1,
                source TEXT NOT NULL DEFAULT 'st_book',
                group_name TEXT,
                created_at TEXT NOT NULL DEFAULT (datetime('now')),
                UNIQUE(card_id, entry_key)
            );
            CREATE INDEX IF NOT EXISTS idx_card_lore_entries_card
                ON card_lore_entries(card_id, insertion_order);"
        ).map_err(|e| format!("Failed to create card_lore_entries: {}", e))?;
    }

    conn.execute_batch(&format!("PRAGMA user_version = {}", WORLD_DB_SCHEMA_VERSION))
        .map_err(|e| format!("Failed to set user_version: {}", e))?;
    Ok(())
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool, String> {
    let sql = format!("PRAGMA table_info({})", table);
    let mut stmt = conn.prepare(&sql).map_err(|e| format!("table_info prepare failed: {}", e))?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| format!("table_info query failed: {}", e))?;
    for r in rows {
        if r.map_err(|e| e.to_string())? == column { return Ok(true); }
    }
    Ok(false)
}

pub(crate) const WORLD_SCHEMA: &str = r#"
    CREATE TABLE IF NOT EXISTS seed (
        id INTEGER PRIMARY KEY DEFAULT 1,
        center_text TEXT NOT NULL,
        axis_above TEXT,
        axis_here TEXT,
        axis_below TEXT,
        sealed INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL DEFAULT (datetime('now')),
        updated_at TEXT NOT NULL DEFAULT (datetime('now'))
    );

    CREATE TABLE IF NOT EXISTS world_cards (
        id TEXT PRIMARY KEY,
        card_type TEXT NOT NULL,
        title TEXT NOT NULL,
        content TEXT NOT NULL,
        content_known TEXT,
        content_learned TEXT,
        content_secret TEXT,
        learned_visible INTEGER NOT NULL DEFAULT 0,
        axis_layer TEXT CHECK(axis_layer IN ('above', 'here', 'below')),
        seed_resonance REAL,
        seed_resonance_note TEXT,
        source TEXT NOT NULL DEFAULT 'seed_dialogue',
        status TEXT NOT NULL DEFAULT 'accepted',
        graph_x REAL,
        graph_y REAL,
        metadata_json TEXT,
        is_anchor INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL DEFAULT (datetime('now')),
        updated_at TEXT NOT NULL DEFAULT (datetime('now'))
    );
    -- NOTE (fix(db) 2026-10-06): the anchor index is created by
    -- apply_world_db_migrations, NOT here. On a legacy world.db whose
    -- world_cards predates is_anchor, CREATE TABLE IF NOT EXISTS is a no-op
    -- and CREATE INDEX would abort schema-on-open with a no-such-column
    -- error before the migration can add the column. (SQL line comment:
    -- must never contain double quotes; this block is a Rust string literal.)

    CREATE TABLE IF NOT EXISTS world_edges (
        id TEXT PRIMARY KEY,
        source_id TEXT NOT NULL REFERENCES world_cards(id) ON DELETE CASCADE,
        target_id TEXT NOT NULL REFERENCES world_cards(id) ON DELETE CASCADE,
        edge_type TEXT NOT NULL,
        label TEXT,
        weight REAL NOT NULL DEFAULT 1.0,
        bidirectional INTEGER NOT NULL DEFAULT 1,
        propagates INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    );

    CREATE TABLE IF NOT EXISTS exploration_exchanges (
        id TEXT PRIMARY KEY,
        phase TEXT NOT NULL,
        turn INTEGER NOT NULL,
        gm_text TEXT NOT NULL,
        llm_response TEXT NOT NULL,
        cpu_context_json TEXT,
        cards_extracted_json TEXT,
        model_used TEXT,
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    );

    -- Plot-seed flagging is campaign-scoped: same card can be a plot seed in one
    -- campaign and not another. No FK to campaigns (lives in index.db).
    CREATE TABLE IF NOT EXISTS campaign_plot_seeds (
        campaign_id TEXT NOT NULL,
        card_id TEXT NOT NULL REFERENCES world_cards(id) ON DELETE CASCADE,
        created_at TEXT NOT NULL DEFAULT (datetime('now')),
        PRIMARY KEY (campaign_id, card_id)
    );
    CREATE INDEX IF NOT EXISTS idx_campaign_plot_seeds_campaign
        ON campaign_plot_seeds(campaign_id);

    CREATE TABLE IF NOT EXISTS sessions (
        id TEXT PRIMARY KEY,
        campaign_id TEXT NOT NULL,
        title TEXT NOT NULL,
        session_number INTEGER NOT NULL,
        status TEXT NOT NULL DEFAULT 'active'
            CHECK(status IN ('active', 'reviewing', 'closed')),
        summary TEXT,
        summary_edited INTEGER NOT NULL DEFAULT 0,
        started_at TEXT NOT NULL DEFAULT (datetime('now')),
        ended_at TEXT,
        created_at TEXT NOT NULL DEFAULT (datetime('now')),
        updated_at TEXT NOT NULL DEFAULT (datetime('now'))
    );
    CREATE INDEX IF NOT EXISTS idx_sessions_campaign ON sessions(campaign_id);

    CREATE TABLE IF NOT EXISTS session_entries (
        id TEXT PRIMARY KEY,
        session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        content TEXT NOT NULL,
        tag TEXT CHECK(tag IN ('note', 'npc_introduced', 'location_discovered',
                               'decision_made', 'tension_escalated', 'item_acquired',
                               'combat', 'custom', 'transcription')),
        custom_tag TEXT,
        sort_order INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    );
    CREATE INDEX IF NOT EXISTS idx_session_entries_session
        ON session_entries(session_id, sort_order);

    CREATE TABLE IF NOT EXISTS session_flags (
        id TEXT PRIMARY KEY,
        session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        flag_type TEXT NOT NULL CHECK(flag_type IN (
            'missing_card', 'isolated_card', 'tension_shift',
            'unmentioned_location', 'new_entity', 'structural_gap'
        )),
        title TEXT NOT NULL,
        description TEXT NOT NULL,
        reference_entry_id TEXT REFERENCES session_entries(id),
        reference_card_id TEXT REFERENCES world_cards(id),
        resolution TEXT NOT NULL DEFAULT 'pending'
            CHECK(resolution IN ('pending', 'accepted', 'dismissed')),
        resolved_card_id TEXT REFERENCES world_cards(id),
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    );

    CREATE TABLE IF NOT EXISTS session_card_touches (
        id TEXT PRIMARY KEY,
        session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        card_id TEXT NOT NULL REFERENCES world_cards(id) ON DELETE CASCADE,
        touch_type TEXT NOT NULL CHECK(touch_type IN ('mentioned', 'created', 'updated')),
        entry_id TEXT REFERENCES session_entries(id),
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    );
    CREATE INDEX IF NOT EXISTS idx_session_card_touches_session
        ON session_card_touches(session_id);
    CREATE INDEX IF NOT EXISTS idx_session_card_touches_card
        ON session_card_touches(card_id);

    CREATE TABLE IF NOT EXISTS player_characters (
        id TEXT PRIMARY KEY,
        campaign_id TEXT NOT NULL,
        card_id TEXT REFERENCES world_cards(id) ON DELETE SET NULL,
        player_name TEXT NOT NULL,
        concept TEXT,
        status TEXT NOT NULL DEFAULT 'draft'
            CHECK(status IN ('draft', 'pending_review', 'approved', 'rejected')),
        metadata_json TEXT,
        created_at TEXT NOT NULL DEFAULT (datetime('now')),
        updated_at TEXT NOT NULL DEFAULT (datetime('now'))
    );
    CREATE INDEX IF NOT EXISTS idx_player_characters_campaign
        ON player_characters(campaign_id);

    CREATE TABLE IF NOT EXISTS character_exchanges (
        id TEXT PRIMARY KEY,
        character_id TEXT NOT NULL REFERENCES player_characters(id) ON DELETE CASCADE,
        phase TEXT NOT NULL CHECK(phase IN ('concept', 'background', 'connections', 'finalization')),
        turn INTEGER NOT NULL,
        player_text TEXT NOT NULL,
        llm_response TEXT NOT NULL,
        model_used TEXT,
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    );
    CREATE INDEX IF NOT EXISTS idx_character_exchanges_character
        ON character_exchanges(character_id, turn);

    CREATE TABLE IF NOT EXISTS card_changelog (
        id TEXT PRIMARY KEY,
        card_id TEXT NOT NULL REFERENCES world_cards(id) ON DELETE CASCADE,
        field_changed TEXT NOT NULL,
        old_value TEXT,
        new_value TEXT,
        change_source TEXT NOT NULL,
        propagation_id TEXT,
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    );
    CREATE INDEX IF NOT EXISTS idx_card_changelog_card
        ON card_changelog(card_id);
    CREATE INDEX IF NOT EXISTS idx_card_changelog_propagation
        ON card_changelog(propagation_id);

    CREATE TABLE IF NOT EXISTS card_known_visibility (
        card_id TEXT NOT NULL REFERENCES world_cards(id) ON DELETE CASCADE,
        character_id TEXT NOT NULL REFERENCES player_characters(id) ON DELETE CASCADE,
        created_at TEXT NOT NULL DEFAULT (datetime('now')),
        PRIMARY KEY (card_id, character_id)
    );

    CREATE TABLE IF NOT EXISTS creation_scenarios (
        id TEXT PRIMARY KEY,
        character_id TEXT NOT NULL REFERENCES player_characters(id) ON DELETE CASCADE,
        plot_seed_card_id TEXT REFERENCES world_cards(id) ON DELETE SET NULL,
        turn INTEGER NOT NULL,
        prompt TEXT NOT NULL,
        options_json TEXT NOT NULL,
        model_used TEXT,
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    );
    CREATE INDEX IF NOT EXISTS idx_creation_scenarios_character
        ON creation_scenarios(character_id, turn);

    CREATE TABLE IF NOT EXISTS creation_answers (
        id TEXT PRIMARY KEY,
        character_id TEXT NOT NULL REFERENCES player_characters(id) ON DELETE CASCADE,
        scenario_id TEXT NOT NULL REFERENCES creation_scenarios(id) ON DELETE CASCADE,
        choice_index INTEGER,
        free_text TEXT,
        resolved_deltas_json TEXT NOT NULL,
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    );
    CREATE INDEX IF NOT EXISTS idx_creation_answers_character
        ON creation_answers(character_id);

    -- Distributed Grounding: world primitives + per-card primitive decomposition.
    -- Primitives are decomposed concepts from the world seed; cards record which
    -- primitives grounded their content (compost invariant — decompose at entry).
    CREATE TABLE IF NOT EXISTS world_primitives (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        body TEXT NOT NULL,
        layer TEXT NOT NULL CHECK(layer IN ('tonal', 'axis', 'wheel')),
        source TEXT NOT NULL,
        source_seed_hash TEXT,
        status TEXT NOT NULL CHECK(status IN ('proposed', 'accepted', 'rejected')),
        embedding BLOB,
        created_at TEXT NOT NULL DEFAULT (datetime('now')),
        updated_at TEXT NOT NULL DEFAULT (datetime('now'))
    );
    CREATE INDEX IF NOT EXISTS idx_world_primitives_status
        ON world_primitives(status);
    CREATE INDEX IF NOT EXISTS idx_world_primitives_layer
        ON world_primitives(layer);

    CREATE TABLE IF NOT EXISTS card_primitive_decomposition (
        card_id TEXT NOT NULL REFERENCES world_cards(id) ON DELETE CASCADE,
        primitive_id TEXT NOT NULL REFERENCES world_primitives(id) ON DELETE CASCADE,
        weight REAL NOT NULL DEFAULT 1.0,
        created_at TEXT NOT NULL DEFAULT (datetime('now')),
        PRIMARY KEY (card_id, primitive_id)
    );
    CREATE INDEX IF NOT EXISTS idx_cpd_card
        ON card_primitive_decomposition(card_id);
    CREATE INDEX IF NOT EXISTS idx_cpd_prim
        ON card_primitive_decomposition(primitive_id);

    -- World-level archetype primitives for lore-grounding corroboration (cross-node-corroboration-v0).
    -- Distinct from world_primitives (distributed-grounding RAG layer) — different concept, same DB.
    -- GM-authored: the seed-assistance phase is conversational but the GM decides what to persist.
    -- kind: 'theme' | 'isomorphic_link'
    -- payload JSON schema:
    --   theme:          {"name": str, "description": str}
    --   isomorphic_link:{"domains": [str, ...], "shared_primitive": str, "manifestation_examples": [str]}
    CREATE TABLE IF NOT EXISTS world_archetype_primitives (
        id TEXT PRIMARY KEY,
        kind TEXT NOT NULL CHECK(kind IN ('theme', 'isomorphic_link')),
        payload TEXT NOT NULL,
        weight REAL NOT NULL DEFAULT 1.0,
        created_at TEXT NOT NULL DEFAULT (datetime('now'))
    );
"#;

// --- Query helpers: worlds (index.db) ---

const WORLD_COLS: &str = "id, name, seed_preview, deleted_at, created_at, updated_at";

fn world_from_row(row: &rusqlite::Row) -> rusqlite::Result<World> {
    Ok(World {
        id: row.get(0)?,
        name: row.get(1)?,
        seed_preview: row.get(2)?,
        deleted_at: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

pub fn list_worlds(conn: &Connection) -> Result<Vec<World>, String> {
    // polish:BE-F1 hide the playground backing world from the home listing (derived
// from the hidden backing campaign, additive-only, no schema change).
    let sql = format!("SELECT {} FROM worlds WHERE deleted_at IS NULL AND id NOT IN (SELECT world_id FROM campaigns WHERE is_playground = 1) ORDER BY updated_at DESC", WORLD_COLS);
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_worlds: {}", e))?;
    let rows = stmt.query_map([], world_from_row)
        .map_err(|e| format!("Failed to query worlds: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read world row: {}", e))
}

pub fn list_trashed_worlds(conn: &Connection) -> Result<Vec<World>, String> {
    let sql = format!("SELECT {} FROM worlds WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC", WORLD_COLS);
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_trashed_worlds: {}", e))?;
    let rows = stmt.query_map([], world_from_row)
        .map_err(|e| format!("Failed to query trashed worlds: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read trashed world row: {}", e))
}

pub fn get_world(conn: &Connection, world_id: &str) -> Result<Option<World>, String> {
    let sql = format!("SELECT {} FROM worlds WHERE id = ?1", WORLD_COLS);
    match conn.query_row(&sql, [world_id], world_from_row) {
        Ok(w) => Ok(Some(w)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get world: {}", e)),
    }
}

pub fn insert_world(conn: &Connection, world: &World) -> Result<(), String> {
    conn.execute(
        "INSERT INTO worlds (id, name, seed_preview, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![world.id, world.name, world.seed_preview, world.created_at, world.updated_at],
    )
    .map_err(|e| format!("Failed to insert world: {}", e))?;
    Ok(())
}

pub fn soft_delete_world(conn: &Connection, world_id: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE worlds SET deleted_at = datetime('now') WHERE id = ?1",
        [world_id],
    )
    .map_err(|e| format!("Failed to soft-delete world: {}", e))?;
    // Also soft-delete all campaigns in this world
    conn.execute(
        "UPDATE campaigns SET deleted_at = datetime('now') WHERE world_id = ?1 AND deleted_at IS NULL",
        [world_id],
    )
    .map_err(|e| format!("Failed to soft-delete campaigns in world: {}", e))?;
    Ok(())
}

pub fn restore_world(conn: &Connection, world_id: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE worlds SET deleted_at = NULL WHERE id = ?1",
        [world_id],
    )
    .map_err(|e| format!("Failed to restore world: {}", e))?;
    Ok(())
}

pub fn delete_world_index(conn: &Connection, world_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM worlds WHERE id = ?1", [world_id])
        .map_err(|e| format!("Failed to delete world from index: {}", e))?;
    Ok(())
}

pub fn rename_world(conn: &Connection, world_id: &str, name: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE worlds SET name = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![name, world_id],
    )
    .map_err(|e| format!("Failed to rename world: {}", e))?;
    Ok(())
}

pub fn update_world_seed_preview(conn: &Connection, world_id: &str, preview: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE worlds SET seed_preview = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![preview, world_id],
    )
    .map_err(|e| format!("Failed to update world seed preview: {}", e))?;
    Ok(())
}

pub fn purge_expired_worlds(conn: &Connection, worlds_dir: &PathBuf) -> Result<(), String> {
    let mut stmt = conn
        .prepare("SELECT id FROM worlds WHERE deleted_at IS NOT NULL AND deleted_at < datetime('now', '-14 days')")
        .map_err(|e| format!("Failed to prepare purge query: {}", e))?;
    let expired_ids: Vec<String> = stmt.query_map([], |row| row.get(0))
        .map_err(|e| format!("Failed to query expired worlds: {}", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read expired world id: {}", e))?;

    for id in &expired_ids {
        let dir = world_dir(worlds_dir, id);
        if dir.exists() {
            let _ = fs::remove_dir_all(&dir);
        }
        // DELETE cascades to campaigns via FK
        conn.execute("DELETE FROM worlds WHERE id = ?1", [id])
            .map_err(|e| format!("Failed to purge world {}: {}", id, e))?;
    }
    Ok(())
}

// --- Query helpers: campaigns (index.db) ---

const CAMPAIGN_COLS: &str = "id, world_id, name, game_system, campaign_seed, campaign_seed_preview, deleted_at, created_at, updated_at, is_playground";

fn campaign_from_row(row: &rusqlite::Row) -> rusqlite::Result<Campaign> {
    Ok(Campaign {
        id: row.get(0)?,
        world_id: row.get(1)?,
        name: row.get(2)?,
        game_system: row.get(3)?,
        campaign_seed: row.get(4)?,
        campaign_seed_preview: row.get(5)?,
        deleted_at: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
        // polish:UX-4db missing is_playground column surfaces as an explicit error,
        // not a silent false default (migration guarantees the column).
        is_playground: row.get::<_, i32>(9)? != 0,
    })
}

pub fn list_campaigns(conn: &Connection) -> Result<Vec<Campaign>, String> {
    let sql = format!("SELECT {} FROM campaigns WHERE deleted_at IS NULL AND is_playground = 0 ORDER BY updated_at DESC", CAMPAIGN_COLS);
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_campaigns: {}", e))?;
    let rows = stmt.query_map([], campaign_from_row)
        .map_err(|e| format!("Failed to query campaigns: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read campaign row: {}", e))
}

pub fn list_campaigns_in_world(conn: &Connection, world_id: &str) -> Result<Vec<Campaign>, String> {
    let sql = format!("SELECT {} FROM campaigns WHERE world_id = ?1 AND deleted_at IS NULL AND is_playground = 0 ORDER BY updated_at DESC", CAMPAIGN_COLS);
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_campaigns_in_world: {}", e))?;
    let rows = stmt.query_map([world_id], campaign_from_row)
        .map_err(|e| format!("Failed to query campaigns in world: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read campaign row: {}", e))
}

pub fn list_trashed_campaigns(conn: &Connection) -> Result<Vec<Campaign>, String> {
    let sql = format!("SELECT {} FROM campaigns WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC", CAMPAIGN_COLS);
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_trashed_campaigns: {}", e))?;
    let rows = stmt.query_map([], campaign_from_row)
        .map_err(|e| format!("Failed to query trashed campaigns: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read trashed campaign row: {}", e))
}

pub fn get_campaign(conn: &Connection, campaign_id: &str) -> Result<Option<Campaign>, String> {
    let sql = format!("SELECT {} FROM campaigns WHERE id = ?1", CAMPAIGN_COLS);
    match conn.query_row(&sql, [campaign_id], campaign_from_row) {
        Ok(c) => Ok(Some(c)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get campaign: {}", e)),
    }
}

pub fn soft_delete_campaign(conn: &Connection, campaign_id: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE campaigns SET deleted_at = datetime('now') WHERE id = ?1",
        [campaign_id],
    )
    .map_err(|e| format!("Failed to soft-delete campaign: {}", e))?;
    Ok(())
}

pub fn restore_campaign(conn: &Connection, campaign_id: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE campaigns SET deleted_at = NULL WHERE id = ?1",
        [campaign_id],
    )
    .map_err(|e| format!("Failed to restore campaign: {}", e))?;
    Ok(())
}

/// Purge campaigns that have been soft-deleted >14 days, also cleaning up their
/// campaign-scoped rows in the world.db (sessions, characters, plot-seed flags, etc.).
/// Returns the list of world_ids whose world.db may have had rows removed (caller
/// opens each to run the cleanup).
pub fn purge_expired_campaigns(conn: &Connection) -> Result<Vec<(String, String)>, String> {
    let mut stmt = conn
        .prepare("SELECT id, world_id FROM campaigns WHERE deleted_at IS NOT NULL AND deleted_at < datetime('now', '-14 days')")
        .map_err(|e| format!("Failed to prepare purge query: {}", e))?;
    let expired: Vec<(String, String)> = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(|e| format!("Failed to query expired campaigns: {}", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read expired campaign row: {}", e))?;

    for (id, _) in &expired {
        conn.execute("DELETE FROM campaigns WHERE id = ?1", [id])
            .map_err(|e| format!("Failed to purge campaign {}: {}", id, e))?;
    }
    Ok(expired)
}

pub fn insert_campaign(conn: &Connection, campaign: &Campaign) -> Result<(), String> {
    conn.execute(
        "INSERT INTO campaigns (id, world_id, name, game_system, campaign_seed, campaign_seed_preview, is_playground, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            campaign.id, campaign.world_id, campaign.name, campaign.game_system,
            campaign.campaign_seed, campaign.campaign_seed_preview,
            campaign.is_playground as i32,
            campaign.created_at, campaign.updated_at
        ],
    )
    .map_err(|e| format!("Failed to insert campaign: {}", e))?;
    Ok(())
}

pub fn delete_campaign_index(conn: &Connection, campaign_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM campaigns WHERE id = ?1", [campaign_id])
        .map_err(|e| format!("Failed to delete campaign from index: {}", e))?;
    Ok(())
}

pub fn rename_campaign(conn: &Connection, campaign_id: &str, name: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE campaigns SET name = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![name, campaign_id],
    )
    .map_err(|e| format!("Failed to rename campaign: {}", e))?;
    Ok(())
}

pub fn update_campaign_seed(conn: &Connection, campaign_id: &str, seed_text: &str) -> Result<(), String> {
    let preview: String = seed_text.chars().take(100).collect();
    conn.execute(
        "UPDATE campaigns SET campaign_seed = ?1, campaign_seed_preview = ?2, updated_at = datetime('now') WHERE id = ?3",
        rusqlite::params![seed_text, preview, campaign_id],
    )
    .map_err(|e| format!("Failed to update campaign seed: {}", e))?;
    Ok(())
}

// --- Seed queries ---

pub fn get_seed(conn: &Connection) -> Result<Option<Seed>, String> {
    match conn.query_row(
        "SELECT center_text, axis_above, axis_here, axis_below, sealed, created_at, updated_at FROM seed WHERE id = 1",
        [],
        |row| {
            Ok(Seed {
                center_text: row.get(0)?,
                axis_above: row.get(1)?,
                axis_here: row.get(2)?,
                axis_below: row.get(3)?,
                sealed: row.get::<_, i32>(4).map(|v| v != 0).unwrap_or(false),
                created_at: row.get(5)?,
                updated_at: row.get(6)?,
            })
        },
    ) {
        Ok(seed) => Ok(Some(seed)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get seed: {}", e)),
    }
}

pub fn seal_world(conn: &Connection) -> Result<Seed, String> {
    conn.execute(
        "UPDATE seed SET sealed = 1, updated_at = datetime('now') WHERE id = 1",
        [],
    )
    .map_err(|e| format!("Failed to seal world: {}", e))?;
    get_seed(conn)?.ok_or_else(|| "Seed should exist after sealing".to_string())
}

pub fn upsert_seed(conn: &Connection, center_text: &str) -> Result<Seed, String> {
    conn.execute(
        "INSERT INTO seed (id, center_text) VALUES (1, ?1)
         ON CONFLICT(id) DO UPDATE SET center_text = ?1, updated_at = datetime('now')",
        [center_text],
    )
    .map_err(|e| format!("Failed to upsert seed: {}", e))?;
    get_seed(conn)?.ok_or_else(|| "Seed should exist after upsert".to_string())
}

pub fn update_seed_axis(conn: &Connection, axis: &str, text: &str) -> Result<Seed, String> {
    let sql = match axis {
        "above" => "UPDATE seed SET axis_above = ?1, updated_at = datetime('now') WHERE id = 1",
        "here" => "UPDATE seed SET axis_here = ?1, updated_at = datetime('now') WHERE id = 1",
        "below" => "UPDATE seed SET axis_below = ?1, updated_at = datetime('now') WHERE id = 1",
        _ => return Err(format!("Invalid axis: {}", axis)),
    };
    conn.execute(sql, [text]).map_err(|e| format!("Failed to update seed axis: {}", e))?;
    get_seed(conn)?.ok_or_else(|| "Seed should exist after axis update".to_string())
}

// --- World card queries ---

pub fn insert_world_card(conn: &Connection, card: &WorldCard) -> Result<(), String> {
    conn.execute(
        "INSERT INTO world_cards (id, card_type, title, content, content_known, content_learned, content_secret, learned_visible, axis_layer, seed_resonance, seed_resonance_note, source, status, graph_x, graph_y, metadata_json, is_anchor, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
        rusqlite::params![
            card.id, card.card_type, card.title, card.content,
            card.content_known, card.content_learned, card.content_secret, card.learned_visible as i32,
            card.axis_layer, card.seed_resonance, card.seed_resonance_note,
            card.source, card.status, card.graph_x, card.graph_y,
            card.metadata_json, card.is_anchor as i32,
            card.created_at, card.updated_at
        ],
    )
    .map_err(|e| format!("Failed to insert world card: {}", e))?;
    Ok(())
}

/// Column list for world_cards SELECT queries.
const WORLD_CARD_COLUMNS: &str = "id, card_type, title, content, content_known, content_learned, content_secret, learned_visible, axis_layer, seed_resonance, seed_resonance_note, source, status, graph_x, graph_y, metadata_json, is_anchor, created_at, updated_at";

/// Read a WorldCard from a row matching WORLD_CARD_COLUMNS order.
fn world_card_from_row(row: &rusqlite::Row) -> rusqlite::Result<WorldCard> {
    Ok(WorldCard {
        id: row.get(0)?,
        card_type: row.get(1)?,
        title: row.get(2)?,
        content: row.get(3)?,
        content_known: row.get(4)?,
        content_learned: row.get(5)?,
        content_secret: row.get(6)?,
        learned_visible: row.get::<_, i32>(7).map(|v| v != 0).unwrap_or(false),
        axis_layer: row.get(8)?,
        seed_resonance: row.get(9)?,
        seed_resonance_note: row.get(10)?,
        source: row.get(11)?,
        status: row.get(12)?,
        graph_x: row.get(13)?,
        graph_y: row.get(14)?,
        metadata_json: row.get(15)?,
        is_anchor: row.get::<_, i32>(16).map(|v| v != 0).unwrap_or(false),
        created_at: row.get(17)?,
        updated_at: row.get(18)?,
    })
}

pub fn list_world_cards(conn: &Connection) -> Result<Vec<WorldCard>, String> {
    let sql = format!("SELECT {} FROM world_cards WHERE source != 'playground_guide' ORDER BY created_at", WORLD_CARD_COLUMNS);
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_world_cards: {}", e))?;
    let rows = stmt.query_map([], world_card_from_row)
        .map_err(|e| format!("Failed to query world cards: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read world card row: {}", e))
}

/// List world cards filtered for player view: no secrets, learned only where visible.
pub fn list_player_world_cards(conn: &Connection) -> Result<Vec<WorldCard>, String> {
    // polish:BE-F3-player explicit guide exclusion, not status-accident
    let sql = format!("SELECT {} FROM world_cards WHERE status = 'accepted' AND source != 'playground_guide' ORDER BY created_at", WORLD_CARD_COLUMNS);
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_player_world_cards: {}", e))?;
    let rows = stmt.query_map([], world_card_from_row)
        .map_err(|e| format!("Failed to query player world cards: {}", e))?;
    let cards: Vec<WorldCard> = rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read player world card row: {}", e))?;
    Ok(cards.into_iter().map(strip_for_player).collect())
}

/// Strip secret/known content, metadata, and conditionally strip learned content for player view.
fn strip_for_player(mut card: WorldCard) -> WorldCard {
    card.content_secret = None;
    card.content_known = None; // Known requires character-specific filtering via strip_for_character
    card.metadata_json = None;
    if !card.learned_visible {
        card.content_learned = None;
    }
    card
}

/// Strip for a specific character's view: keeps content_known if the character has visibility.
pub fn strip_for_character(mut card: WorldCard, known_visible_card_ids: &std::collections::HashSet<String>) -> WorldCard {
    card.content_secret = None;
    card.metadata_json = None;
    if !known_visible_card_ids.contains(&card.id) {
        card.content_known = None;
    }
    if !card.learned_visible {
        card.content_learned = None;
    }
    card
}

// --- Card Known Visibility ---

/// Set which characters can see a card's Known content (replace pattern: delete all, insert new set).
/// Wrapped in a transaction so a failed insert doesn't leave the card with no visibility.
pub fn set_card_known_visibility(conn: &Connection, card_id: &str, character_ids: &[&str]) -> Result<(), String> {
    conn.execute_batch("BEGIN TRANSACTION")
        .map_err(|e| format!("Failed to begin visibility transaction: {}", e))?;

    let result = (|| -> Result<(), String> {
        conn.execute("DELETE FROM card_known_visibility WHERE card_id = ?1", [card_id])
            .map_err(|e| format!("Failed to clear known visibility: {}", e))?;
        for cid in character_ids {
            conn.execute(
                "INSERT INTO card_known_visibility (card_id, character_id) VALUES (?1, ?2)",
                rusqlite::params![card_id, cid],
            ).map_err(|e| format!("Failed to insert known visibility: {}", e))?;
        }
        Ok(())
    })();

    match &result {
        Ok(()) => conn.execute_batch("COMMIT")
            .map_err(|e| format!("Failed to commit visibility transaction: {}", e))?,
        Err(_) => { let _ = conn.execute_batch("ROLLBACK"); }
    }

    result
}

/// Get character IDs that can see a card's Known content.
pub fn get_card_known_visibility(conn: &Connection, card_id: &str) -> Result<Vec<String>, String> {
    let mut stmt = conn.prepare("SELECT character_id FROM card_known_visibility WHERE card_id = ?1")
        .map_err(|e| format!("Failed to prepare known visibility query: {}", e))?;
    let rows = stmt.query_map([card_id], |row| row.get(0))
        .map_err(|e| format!("Failed to query known visibility: {}", e))?;
    rows.collect::<Result<Vec<String>, _>>()
        .map_err(|e| format!("Failed to read known visibility row: {}", e))
}

/// Get all card IDs where a character has Known visibility (for efficient batch filtering).
pub fn list_known_visible_cards_for_character(conn: &Connection, character_id: &str) -> Result<std::collections::HashSet<String>, String> {
    let mut stmt = conn.prepare("SELECT card_id FROM card_known_visibility WHERE character_id = ?1")
        .map_err(|e| format!("Failed to prepare character visibility query: {}", e))?;
    let rows = stmt.query_map([character_id], |row| row.get(0))
        .map_err(|e| format!("Failed to query character visibility: {}", e))?;
    rows.collect::<Result<std::collections::HashSet<String>, _>>()
        .map_err(|e| format!("Failed to read character visibility row: {}", e))
}

/// List world cards filtered for a specific character's view.
pub fn list_character_world_cards(conn: &Connection, character_id: &str) -> Result<Vec<WorldCard>, String> {
    let known_visible = list_known_visible_cards_for_character(conn, character_id)?;
    // polish:BE-F3-char explicit guide exclusion, not status-accident
    let sql = format!("SELECT {} FROM world_cards WHERE status = 'accepted' AND source != 'playground_guide' ORDER BY created_at", WORLD_CARD_COLUMNS);
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_character_world_cards: {}", e))?;
    let rows = stmt.query_map([], world_card_from_row)
        .map_err(|e| format!("Failed to query character world cards: {}", e))?;
    let cards: Vec<WorldCard> = rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read character world card row: {}", e))?;
    Ok(cards.into_iter().map(|c| strip_for_character(c, &known_visible)).collect())
}

/// Get a single world card filtered for a specific character's view.
pub fn get_character_world_card(conn: &Connection, character_id: &str, card_id: &str) -> Result<Option<WorldCard>, String> {
    let known_visible = list_known_visible_cards_for_character(conn, character_id)?;
    let sql = format!("SELECT {} FROM world_cards WHERE id = ?1 AND status = 'accepted'", WORLD_CARD_COLUMNS);
    match conn.query_row(&sql, [card_id], world_card_from_row) {
        Ok(card) => Ok(Some(strip_for_character(card, &known_visible))),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get character world card: {}", e)),
    }
}

pub fn update_world_card_status(conn: &Connection, card_id: &str, status: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE world_cards SET status = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![status, card_id],
    )
    .map_err(|e| format!("Failed to update card status: {}", e))?;
    Ok(())
}

// --- World edge queries ---

/// Edge types that propagate changes by default.
/// Single source of truth — used by both `default_propagates()` and the migration.
pub const PROPAGATING_EDGE_TYPES: &[&str] = &["contains", "guards", "threatens", "generates", "overcomes"];

/// Returns the default propagation flag for an edge type.
pub fn default_propagates(edge_type: &str) -> bool {
    PROPAGATING_EDGE_TYPES.contains(&edge_type)
}

pub fn insert_world_edge(conn: &Connection, edge: &WorldEdge) -> Result<(), String> {
    conn.execute(
        "INSERT INTO world_edges (id, source_id, target_id, edge_type, label, weight, bidirectional, propagates, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            edge.id, edge.source_id, edge.target_id, edge.edge_type,
            edge.label, edge.weight, edge.bidirectional as i32,
            edge.propagates as i32, edge.created_at
        ],
    )
    .map_err(|e| format!("Failed to insert world edge: {}", e))?;
    Ok(())
}

pub fn list_world_edges(conn: &Connection) -> Result<Vec<WorldEdge>, String> {
    let mut stmt = conn
        .prepare(&format!("SELECT {} FROM world_edges ORDER BY created_at", EDGE_COLS))
        .map_err(|e| format!("Failed to prepare list_world_edges: {}", e))?;
    let rows = stmt.query_map([], world_edge_from_row)
        .map_err(|e| format!("Failed to query world edges: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read world edge row: {}", e))
}

// --- Exploration exchange queries ---

pub fn insert_exchange(conn: &Connection, exchange: &ExplorationExchange) -> Result<(), String> {
    conn.execute(
        "INSERT INTO exploration_exchanges (id, phase, turn, gm_text, llm_response, cpu_context_json, cards_extracted_json, model_used, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            exchange.id, exchange.phase, exchange.turn, exchange.gm_text,
            exchange.llm_response, exchange.cpu_context_json, exchange.cards_extracted_json,
            exchange.model_used, exchange.created_at
        ],
    )
    .map_err(|e| format!("Failed to insert exploration exchange: {}", e))?;
    Ok(())
}

pub fn count_exchanges_in_phase(conn: &Connection, phase: &str) -> Result<i32, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM exploration_exchanges WHERE phase = ?1",
        [phase],
        |row| row.get(0),
    )
    .map_err(|e| format!("Failed to count exchanges: {}", e))
}

pub fn count_all_exchanges(conn: &Connection) -> Result<i32, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM exploration_exchanges",
        [],
        |row| row.get(0),
    )
    .map_err(|e| format!("Failed to count all exchanges: {}", e))
}

// --- Card CRUD ---

pub fn get_world_card(conn: &Connection, card_id: &str) -> Result<Option<WorldCard>, String> {
    let sql = format!("SELECT {} FROM world_cards WHERE id = ?1", WORLD_CARD_COLUMNS);
    match conn.query_row(&sql, [card_id], world_card_from_row) {
        Ok(card) => Ok(Some(card)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get world card: {}", e)),
    }
}

/// Get a single world card filtered for player view.
pub fn get_player_world_card(conn: &Connection, card_id: &str) -> Result<Option<WorldCard>, String> {
    let sql = format!("SELECT {} FROM world_cards WHERE id = ?1 AND status = 'accepted'", WORLD_CARD_COLUMNS);
    match conn.query_row(&sql, [card_id], world_card_from_row) {
        Ok(card) => Ok(Some(strip_for_player(card))),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get player world card: {}", e)),
    }
}

pub fn update_world_card(
    conn: &Connection,
    card_id: &str,
    title: &str,
    content: &str,
    content_known: Option<&str>,
    content_learned: Option<&str>,
    content_secret: Option<&str>,
    learned_visible: bool,
    card_type: &str,
    axis_layer: Option<&str>,
) -> Result<(), String> {
    conn.execute(
        "UPDATE world_cards SET title = ?1, content = ?2, content_known = ?3, content_learned = ?4, content_secret = ?5, learned_visible = ?6, card_type = ?7, axis_layer = ?8, updated_at = datetime('now') WHERE id = ?9",
        rusqlite::params![title, content, content_known, content_learned, content_secret, learned_visible as i32, card_type, axis_layer, card_id],
    ).map_err(|e| format!("Failed to update world card: {}", e))?;
    Ok(())
}

/// Set the anchor flag on a card (GM-flagged "load-bearing for the world").
pub fn set_card_anchor(conn: &Connection, card_id: &str, is_anchor: bool) -> Result<(), String> {
    conn.execute(
        "UPDATE world_cards SET is_anchor = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![is_anchor as i32, card_id],
    ).map_err(|e| format!("Failed to set card anchor: {}", e))?;
    Ok(())
}

/// List all accepted cards the GM has flagged as world anchors.
pub fn list_anchor_cards(conn: &Connection) -> Result<Vec<WorldCard>, String> {
    let sql = format!(
        // polish:BE-F3-anchor explicit guide exclusion
        "SELECT {} FROM world_cards WHERE is_anchor = 1 AND status = 'accepted' AND source != 'playground_guide' ORDER BY created_at",
        WORLD_CARD_COLUMNS
    );
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_anchor_cards: {}", e))?;
    let rows = stmt.query_map([], world_card_from_row)
        .map_err(|e| format!("Failed to query anchor cards: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read anchor card row: {}", e))
}

/// Toggle the learned_visible flag on a card.
pub fn toggle_learned_visible(conn: &Connection, card_id: &str, visible: bool) -> Result<(), String> {
    conn.execute(
        "UPDATE world_cards SET learned_visible = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![visible as i32, card_id],
    ).map_err(|e| format!("Failed to toggle learned visibility: {}", e))?;
    Ok(())
}

/// Update only the metadata_json field on a world card.
pub fn update_card_metadata(conn: &Connection, card_id: &str, metadata_json: Option<&str>) -> Result<(), String> {
    conn.execute(
        "UPDATE world_cards SET metadata_json = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![metadata_json, card_id],
    ).map_err(|e| format!("Failed to update card metadata: {}", e))?;
    Ok(())
}

/// Update the game_system for a campaign in the index DB.
pub fn update_campaign_game_system(conn: &Connection, campaign_id: &str, game_system: Option<&str>) -> Result<(), String> {
    conn.execute(
        "UPDATE campaigns SET game_system = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![game_system, campaign_id],
    )
    .map_err(|e| format!("Failed to update campaign game_system: {}", e))?;
    Ok(())
}

pub fn delete_world_card(conn: &Connection, card_id: &str) -> Result<(), String> {
    // Delete edges referencing this card first (belt-and-suspenders with CASCADE)
    conn.execute(
        "DELETE FROM world_edges WHERE source_id = ?1 OR target_id = ?1",
        [card_id],
    ).map_err(|e| format!("Failed to delete edges for card: {}", e))?;
    conn.execute("DELETE FROM world_cards WHERE id = ?1", [card_id])
        .map_err(|e| format!("Failed to delete world card: {}", e))?;
    Ok(())
}

// --- Edge CRUD ---

const EDGE_COLS: &str = "id, source_id, target_id, edge_type, label, weight, bidirectional, propagates, created_at";

fn world_edge_from_row(row: &rusqlite::Row) -> rusqlite::Result<WorldEdge> {
    Ok(WorldEdge {
        id: row.get(0)?, source_id: row.get(1)?, target_id: row.get(2)?,
        edge_type: row.get(3)?, label: row.get(4)?, weight: row.get(5)?,
        bidirectional: row.get::<_, i32>(6)? != 0,
        propagates: row.get::<_, i32>(7)? != 0,
        created_at: row.get(8)?,
    })
}

#[allow(dead_code)] // Future use: edge detail view
pub fn get_world_edge(conn: &Connection, edge_id: &str) -> Result<Option<WorldEdge>, String> {
    match conn.query_row(
        &format!("SELECT {} FROM world_edges WHERE id = ?1", EDGE_COLS),
        [edge_id],
        world_edge_from_row,
    ) {
        Ok(edge) => Ok(Some(edge)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get world edge: {}", e)),
    }
}

pub fn update_world_edge(conn: &Connection, edge_id: &str, edge_type: &str, label: Option<&str>) -> Result<(), String> {
    conn.execute(
        "UPDATE world_edges SET edge_type = ?1, label = ?2 WHERE id = ?3",
        rusqlite::params![edge_type, label, edge_id],
    ).map_err(|e| format!("Failed to update world edge: {}", e))?;
    Ok(())
}

pub fn delete_world_edge(conn: &Connection, edge_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM world_edges WHERE id = ?1", [edge_id])
        .map_err(|e| format!("Failed to delete world edge: {}", e))?;
    Ok(())
}

pub fn list_edges_for_card(conn: &Connection, card_id: &str) -> Result<Vec<WorldEdge>, String> {
    let mut stmt = conn
        .prepare(&format!("SELECT {} FROM world_edges WHERE source_id = ?1 OR target_id = ?1 ORDER BY created_at", EDGE_COLS))
        .map_err(|e| format!("Failed to prepare list_edges_for_card: {}", e))?;
    let rows = stmt.query_map([card_id], world_edge_from_row)
        .map_err(|e| format!("Failed to query edges for card: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read edge row: {}", e))
}

// --- Exploration exchange queries ---

pub fn list_exchanges(conn: &Connection) -> Result<Vec<ExplorationExchange>, String> {
    let mut stmt = conn
        .prepare("SELECT id, phase, turn, gm_text, llm_response, cpu_context_json, cards_extracted_json, model_used, created_at FROM exploration_exchanges ORDER BY created_at")
        .map_err(|e| format!("Failed to prepare list_exchanges: {}", e))?;
    let rows = stmt.query_map([], |row| {
        Ok(ExplorationExchange {
            id: row.get(0)?, phase: row.get(1)?, turn: row.get(2)?,
            gm_text: row.get(3)?, llm_response: row.get(4)?,
            cpu_context_json: row.get(5)?, cards_extracted_json: row.get(6)?,
            model_used: row.get(7)?,
            created_at: row.get(8)?,
        })
    })
    .map_err(|e| format!("Failed to query exchanges: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read exchange row: {}", e))
}

// --- Session queries ---

fn row_to_session(row: &rusqlite::Row) -> rusqlite::Result<Session> {
    Ok(Session {
        id: row.get(0)?,
        campaign_id: row.get(1)?,
        title: row.get(2)?,
        session_number: row.get(3)?,
        status: row.get(4)?,
        summary: row.get(5)?,
        summary_edited: row.get::<_, i32>(6)? != 0,
        started_at: row.get(7)?,
        ended_at: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

const SESSION_COLS: &str = "id, campaign_id, title, session_number, status, summary, summary_edited, started_at, ended_at, created_at, updated_at";

pub fn insert_session(conn: &Connection, session: &Session) -> Result<(), String> {
    conn.execute(
        &format!("INSERT INTO sessions ({}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)", SESSION_COLS),
        rusqlite::params![
            session.id, session.campaign_id, session.title, session.session_number, session.status,
            session.summary, session.summary_edited as i32, session.started_at,
            session.ended_at, session.created_at, session.updated_at
        ],
    )
    .map_err(|e| format!("Failed to insert session: {}", e))?;
    Ok(())
}

pub fn list_sessions(conn: &Connection, campaign_id: &str) -> Result<Vec<Session>, String> {
    let mut stmt = conn
        .prepare(&format!("SELECT {} FROM sessions WHERE campaign_id = ?1 ORDER BY session_number DESC", SESSION_COLS))
        .map_err(|e| format!("Failed to prepare list_sessions: {}", e))?;
    let rows = stmt.query_map([campaign_id], |row| row_to_session(row))
        .map_err(|e| format!("Failed to query sessions: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read session row: {}", e))
}

pub fn get_session(conn: &Connection, session_id: &str) -> Result<Option<Session>, String> {
    match conn.query_row(
        &format!("SELECT {} FROM sessions WHERE id = ?1", SESSION_COLS),
        [session_id],
        |row| row_to_session(row),
    ) {
        Ok(s) => Ok(Some(s)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get session: {}", e)),
    }
}

pub fn get_active_session(conn: &Connection, campaign_id: &str) -> Result<Option<Session>, String> {
    match conn.query_row(
        &format!("SELECT {} FROM sessions WHERE campaign_id = ?1 AND status = 'active' LIMIT 1", SESSION_COLS),
        [campaign_id],
        |row| row_to_session(row),
    ) {
        Ok(s) => Ok(Some(s)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get active session: {}", e)),
    }
}

pub fn count_sessions(conn: &Connection, campaign_id: &str) -> Result<i32, String> {
    conn.query_row("SELECT COUNT(*) FROM sessions WHERE campaign_id = ?1", [campaign_id], |row| row.get(0))
        .map_err(|e| format!("Failed to count sessions: {}", e))
}

pub fn update_session_status(conn: &Connection, session_id: &str, status: &str, ended_at: Option<&str>) -> Result<(), String> {
    if let Some(end) = ended_at {
        conn.execute(
            "UPDATE sessions SET status = ?1, ended_at = ?2, updated_at = datetime('now') WHERE id = ?3",
            rusqlite::params![status, end, session_id],
        )
    } else {
        conn.execute(
            "UPDATE sessions SET status = ?1, updated_at = datetime('now') WHERE id = ?2",
            rusqlite::params![status, session_id],
        )
    }
    .map_err(|e| format!("Failed to update session status: {}", e))?;
    Ok(())
}

pub fn update_session_summary(conn: &Connection, session_id: &str, summary: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE sessions SET summary = ?1, summary_edited = 1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![summary, session_id],
    )
    .map_err(|e| format!("Failed to update session summary: {}", e))?;
    Ok(())
}

// --- Session entry queries ---

pub fn insert_session_entry(conn: &Connection, entry: &SessionEntry) -> Result<(), String> {
    conn.execute(
        "INSERT INTO session_entries (id, session_id, content, tag, custom_tag, sort_order, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![
            entry.id, entry.session_id, entry.content, entry.tag,
            entry.custom_tag, entry.sort_order, entry.created_at
        ],
    )
    .map_err(|e| format!("Failed to insert session entry: {}", e))?;
    Ok(())
}

pub fn list_session_entries(conn: &Connection, session_id: &str) -> Result<Vec<SessionEntry>, String> {
    let mut stmt = conn
        .prepare("SELECT id, session_id, content, tag, custom_tag, sort_order, created_at FROM session_entries WHERE session_id = ?1 ORDER BY sort_order, created_at")
        .map_err(|e| format!("Failed to prepare list_session_entries: {}", e))?;
    let rows = stmt.query_map([session_id], |row| {
        Ok(SessionEntry {
            id: row.get(0)?, session_id: row.get(1)?, content: row.get(2)?,
            tag: row.get(3)?, custom_tag: row.get(4)?, sort_order: row.get(5)?,
            created_at: row.get(6)?,
        })
    })
    .map_err(|e| format!("Failed to query session entries: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read session entry row: {}", e))
}

pub fn get_session_entry(conn: &Connection, entry_id: &str) -> Result<Option<SessionEntry>, String> {
    match conn.query_row(
        "SELECT id, session_id, content, tag, custom_tag, sort_order, created_at FROM session_entries WHERE id = ?1",
        [entry_id],
        |row| {
            Ok(SessionEntry {
                id: row.get(0)?, session_id: row.get(1)?, content: row.get(2)?,
                tag: row.get(3)?, custom_tag: row.get(4)?, sort_order: row.get(5)?,
                created_at: row.get(6)?,
            })
        },
    ) {
        Ok(e) => Ok(Some(e)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get session entry: {}", e)),
    }
}

pub fn update_session_entry(conn: &Connection, entry_id: &str, content: &str, tag: &str) -> Result<(), String> {
    conn.execute(
        "UPDATE session_entries SET content = ?1, tag = ?2 WHERE id = ?3",
        rusqlite::params![content, tag, entry_id],
    )
    .map_err(|e| format!("Failed to update session entry: {}", e))?;
    Ok(())
}

pub fn delete_session_entry(conn: &Connection, entry_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM session_entries WHERE id = ?1", [entry_id])
        .map_err(|e| format!("Failed to delete session entry: {}", e))?;
    Ok(())
}

pub fn get_max_sort_order(conn: &Connection, session_id: &str) -> Result<i32, String> {
    conn.query_row(
        "SELECT COALESCE(MAX(sort_order), -1) FROM session_entries WHERE session_id = ?1",
        [session_id],
        |row| row.get(0),
    )
    .map_err(|e| format!("Failed to get max sort_order: {}", e))
}

// --- Session flag queries ---

pub fn insert_session_flag(conn: &Connection, flag: &SessionFlag) -> Result<(), String> {
    conn.execute(
        "INSERT INTO session_flags (id, session_id, flag_type, title, description, reference_entry_id, reference_card_id, resolution, resolved_card_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        rusqlite::params![
            flag.id, flag.session_id, flag.flag_type, flag.title,
            flag.description, flag.reference_entry_id, flag.reference_card_id,
            flag.resolution, flag.resolved_card_id, flag.created_at
        ],
    )
    .map_err(|e| format!("Failed to insert session flag: {}", e))?;
    Ok(())
}

pub fn list_session_flags(conn: &Connection, session_id: &str) -> Result<Vec<SessionFlag>, String> {
    let mut stmt = conn
        .prepare("SELECT id, session_id, flag_type, title, description, reference_entry_id, reference_card_id, resolution, resolved_card_id, created_at FROM session_flags WHERE session_id = ?1 ORDER BY created_at")
        .map_err(|e| format!("Failed to prepare list_session_flags: {}", e))?;
    let rows = stmt.query_map([session_id], |row| {
        Ok(SessionFlag {
            id: row.get(0)?, session_id: row.get(1)?, flag_type: row.get(2)?,
            title: row.get(3)?, description: row.get(4)?,
            reference_entry_id: row.get(5)?, reference_card_id: row.get(6)?,
            resolution: row.get(7)?, resolved_card_id: row.get(8)?,
            created_at: row.get(9)?,
        })
    })
    .map_err(|e| format!("Failed to query session flags: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read session flag row: {}", e))
}

pub fn update_flag_resolution(conn: &Connection, flag_id: &str, resolution: &str, resolved_card_id: Option<&str>) -> Result<(), String> {
    conn.execute(
        "UPDATE session_flags SET resolution = ?1, resolved_card_id = ?2 WHERE id = ?3",
        rusqlite::params![resolution, resolved_card_id, flag_id],
    )
    .map_err(|e| format!("Failed to update flag resolution: {}", e))?;
    Ok(())
}

pub fn delete_session_flags(conn: &Connection, session_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM session_flags WHERE session_id = ?1", [session_id])
        .map_err(|e| format!("Failed to delete session flags: {}", e))?;
    Ok(())
}

pub fn get_session_flag(conn: &Connection, flag_id: &str) -> Result<Option<SessionFlag>, String> {
    match conn.query_row(
        "SELECT id, session_id, flag_type, title, description, reference_entry_id, reference_card_id, resolution, resolved_card_id, created_at FROM session_flags WHERE id = ?1",
        [flag_id],
        |row| {
            Ok(SessionFlag {
                id: row.get(0)?, session_id: row.get(1)?, flag_type: row.get(2)?,
                title: row.get(3)?, description: row.get(4)?,
                reference_entry_id: row.get(5)?, reference_card_id: row.get(6)?,
                resolution: row.get(7)?, resolved_card_id: row.get(8)?,
                created_at: row.get(9)?,
            })
        },
    ) {
        Ok(f) => Ok(Some(f)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get session flag: {}", e)),
    }
}

// --- Session card touch queries ---

pub fn insert_card_touch(conn: &Connection, touch: &SessionCardTouch) -> Result<(), String> {
    conn.execute(
        "INSERT INTO session_card_touches (id, session_id, card_id, touch_type, entry_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        rusqlite::params![
            touch.id, touch.session_id, touch.card_id, touch.touch_type,
            touch.entry_id, touch.created_at
        ],
    )
    .map_err(|e| format!("Failed to insert card touch: {}", e))?;
    Ok(())
}

pub fn list_card_touches_for_session(conn: &Connection, session_id: &str) -> Result<Vec<SessionCardTouch>, String> {
    let mut stmt = conn
        .prepare("SELECT id, session_id, card_id, touch_type, entry_id, created_at FROM session_card_touches WHERE session_id = ?1 ORDER BY created_at")
        .map_err(|e| format!("Failed to prepare list_card_touches: {}", e))?;
    let rows = stmt.query_map([session_id], |row| {
        Ok(SessionCardTouch {
            id: row.get(0)?, session_id: row.get(1)?, card_id: row.get(2)?,
            touch_type: row.get(3)?, entry_id: row.get(4)?, created_at: row.get(5)?,
        })
    })
    .map_err(|e| format!("Failed to query card touches: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read card touch row: {}", e))
}

pub fn delete_session_card_touches(conn: &Connection, session_id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM session_card_touches WHERE session_id = ?1", [session_id])
        .map_err(|e| format!("Failed to delete session card touches: {}", e))?;
    Ok(())
}

// --- Player character queries ---

const PC_COLS: &str = "id, campaign_id, card_id, player_name, concept, status, metadata_json, created_at, updated_at";

fn row_to_player_character(row: &rusqlite::Row) -> rusqlite::Result<PlayerCharacter> {
    Ok(PlayerCharacter {
        id: row.get(0)?,
        campaign_id: row.get(1)?,
        card_id: row.get(2)?,
        player_name: row.get(3)?,
        concept: row.get(4)?,
        status: row.get(5)?,
        metadata_json: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

pub fn insert_player_character(conn: &Connection, pc: &PlayerCharacter) -> Result<(), String> {
    conn.execute(
        &format!("INSERT INTO player_characters ({}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)", PC_COLS),
        rusqlite::params![pc.id, pc.campaign_id, pc.card_id, pc.player_name, pc.concept, pc.status, pc.metadata_json, pc.created_at, pc.updated_at],
    )
    .map_err(|e| format!("Failed to insert player character: {}", e))?;
    Ok(())
}

pub fn get_player_character(conn: &Connection, id: &str) -> Result<Option<PlayerCharacter>, String> {
    match conn.query_row(
        &format!("SELECT {} FROM player_characters WHERE id = ?1", PC_COLS),
        [id],
        row_to_player_character,
    ) {
        Ok(pc) => Ok(Some(pc)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get player character: {}", e)),
    }
}

pub fn list_player_characters(conn: &Connection, campaign_id: &str) -> Result<Vec<PlayerCharacter>, String> {
    let mut stmt = conn
        .prepare(&format!("SELECT {} FROM player_characters WHERE campaign_id = ?1 ORDER BY created_at DESC", PC_COLS))
        .map_err(|e| format!("Failed to prepare list_player_characters: {}", e))?;
    let rows = stmt.query_map([campaign_id], row_to_player_character)
        .map_err(|e| format!("Failed to query player characters: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read player character row: {}", e))
}

pub fn update_player_character_status(conn: &Connection, id: &str, status: &str) -> Result<PlayerCharacter, String> {
    conn.execute(
        "UPDATE player_characters SET status = ?1, updated_at = datetime('now') WHERE id = ?2",
        rusqlite::params![status, id],
    )
    .map_err(|e| format!("Failed to update player character status: {}", e))?;
    get_player_character(conn, id)?.ok_or_else(|| format!("Player character {} not found after update", id))
}

pub fn link_player_character_card(conn: &Connection, id: &str, card_id: &str, concept: &str) -> Result<PlayerCharacter, String> {
    conn.execute(
        "UPDATE player_characters SET card_id = ?1, concept = ?2, status = 'pending_review', updated_at = datetime('now') WHERE id = ?3",
        rusqlite::params![card_id, concept, id],
    )
    .map_err(|e| format!("Failed to link player character card: {}", e))?;
    get_player_character(conn, id)?.ok_or_else(|| format!("Player character {} not found after link", id))
}

// --- Character exchange queries ---

fn row_to_character_exchange(row: &rusqlite::Row) -> rusqlite::Result<CharacterExchange> {
    Ok(CharacterExchange {
        id: row.get(0)?,
        character_id: row.get(1)?,
        phase: row.get(2)?,
        turn: row.get(3)?,
        player_text: row.get(4)?,
        llm_response: row.get(5)?,
        model_used: row.get(6)?,
        created_at: row.get(7)?,
    })
}

pub fn insert_character_exchange(conn: &Connection, ex: &CharacterExchange) -> Result<(), String> {
    conn.execute(
        "INSERT INTO character_exchanges (id, character_id, phase, turn, player_text, llm_response, model_used, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![ex.id, ex.character_id, ex.phase, ex.turn, ex.player_text, ex.llm_response, ex.model_used, ex.created_at],
    )
    .map_err(|e| format!("Failed to insert character exchange: {}", e))?;
    Ok(())
}

pub fn list_character_exchanges(conn: &Connection, character_id: &str) -> Result<Vec<CharacterExchange>, String> {
    let mut stmt = conn
        .prepare("SELECT id, character_id, phase, turn, player_text, llm_response, model_used, created_at FROM character_exchanges WHERE character_id = ?1 ORDER BY turn")
        .map_err(|e| format!("Failed to prepare list_character_exchanges: {}", e))?;
    let rows = stmt.query_map([character_id], row_to_character_exchange)
        .map_err(|e| format!("Failed to query character exchanges: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read character exchange row: {}", e))
}

pub fn count_character_exchanges_in_phase(conn: &Connection, character_id: &str, phase: &str) -> Result<i32, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM character_exchanges WHERE character_id = ?1 AND phase = ?2",
        rusqlite::params![character_id, phase],
        |row| row.get(0),
    )
    .map_err(|e| format!("Failed to count character exchanges in phase: {}", e))
}

pub fn cards_never_touched(conn: &Connection, card_type: Option<&str>) -> Result<Vec<String>, String> {
    let base = "SELECT wc.id FROM world_cards wc WHERE wc.status = 'accepted' AND wc.id NOT IN (SELECT DISTINCT card_id FROM session_card_touches)";
    if let Some(ct) = card_type {
        let sql = format!("{} AND wc.card_type = ?1", base);
        let mut stmt = conn.prepare(&sql).map_err(|e| format!("Failed to prepare cards_never_touched: {}", e))?;
        let rows = stmt.query_map([ct], |row| row.get(0))
            .map_err(|e| format!("Failed to query untouched cards: {}", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Failed to read untouched card id: {}", e))
    } else {
        let mut stmt = conn.prepare(base).map_err(|e| format!("Failed to prepare cards_never_touched: {}", e))?;
        let rows = stmt.query_map([], |row| row.get(0))
            .map_err(|e| format!("Failed to query untouched cards: {}", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Failed to read untouched card id: {}", e))
    }
}

// --- Card changelog queries ---

pub fn insert_changelog_entry(conn: &Connection, entry: &CardChangelog) -> Result<(), String> {
    conn.execute(
        "INSERT INTO card_changelog (id, card_id, field_changed, old_value, new_value, change_source, propagation_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![
            entry.id, entry.card_id, entry.field_changed,
            entry.old_value, entry.new_value, entry.change_source,
            entry.propagation_id, entry.created_at
        ],
    )
    .map_err(|e| format!("Failed to insert changelog entry: {}", e))?;
    Ok(())
}

#[allow(dead_code)]
pub fn list_changelog_for_card(conn: &Connection, card_id: &str) -> Result<Vec<CardChangelog>, String> {
    let mut stmt = conn
        .prepare("SELECT id, card_id, field_changed, old_value, new_value, change_source, propagation_id, created_at FROM card_changelog WHERE card_id = ?1 ORDER BY created_at DESC")
        .map_err(|e| format!("Failed to prepare list_changelog: {}", e))?;
    let rows = stmt.query_map([card_id], |row| {
        Ok(CardChangelog {
            id: row.get(0)?, card_id: row.get(1)?, field_changed: row.get(2)?,
            old_value: row.get(3)?, new_value: row.get(4)?,
            change_source: row.get(5)?, propagation_id: row.get(6)?, created_at: row.get(7)?,
        })
    })
    .map_err(|e| format!("Failed to query changelog: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read changelog row: {}", e))
}

pub fn list_changelog_for_propagation(conn: &Connection, propagation_id: &str) -> Result<Vec<CardChangelog>, String> {
    let mut stmt = conn
        .prepare("SELECT id, card_id, field_changed, old_value, new_value, change_source, propagation_id, created_at FROM card_changelog WHERE propagation_id = ?1 ORDER BY created_at")
        .map_err(|e| format!("Failed to prepare list_changelog_for_propagation: {}", e))?;
    let rows = stmt.query_map([propagation_id], |row| {
        Ok(CardChangelog {
            id: row.get(0)?, card_id: row.get(1)?, field_changed: row.get(2)?,
            old_value: row.get(3)?, new_value: row.get(4)?,
            change_source: row.get(5)?, propagation_id: row.get(6)?, created_at: row.get(7)?,
        })
    })
    .map_err(|e| format!("Failed to query changelog for propagation: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read changelog row: {}", e))
}

/// Update a world card and record changelog entries for any content fields that changed.
pub fn update_world_card_with_changelog(
    conn: &Connection,
    card_id: &str,
    title: &str,
    content: &str,
    content_known: Option<&str>,
    content_learned: Option<&str>,
    content_secret: Option<&str>,
    learned_visible: bool,
    card_type: &str,
    axis_layer: Option<&str>,
    change_source: &str,
    propagation_id: Option<&str>,
) -> Result<(), String> {
    // Read current content fields
    let (old_content, old_known, old_learned, old_secret): (String, Option<String>, Option<String>, Option<String>) = conn.query_row(
        "SELECT content, content_known, content_learned, content_secret FROM world_cards WHERE id = ?1",
        [card_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    ).map_err(|e| format!("Failed to read card for changelog: {}", e))?;

    // Record changelog for each changed content field
    let old_content_opt = Some(old_content);
    let fields: Vec<(&str, &Option<String>, Option<&str>)> = vec![
        ("content", &old_content_opt, Some(content)),
        ("content_known", &old_known, content_known),
        ("content_learned", &old_learned, content_learned),
        ("content_secret", &old_secret, content_secret),
    ];
    for (field_name, old_val, new_val) in fields {
        let old_str = old_val.as_deref();
        if old_str != new_val {
            let entry = CardChangelog {
                id: uuid::Uuid::new_v4().to_string(),
                card_id: card_id.to_string(),
                field_changed: field_name.to_string(),
                old_value: old_str.map(|s| s.to_string()),
                new_value: new_val.map(|s| s.to_string()),
                change_source: change_source.to_string(),
                propagation_id: propagation_id.map(|s| s.to_string()),
                created_at: chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            };
            insert_changelog_entry(conn, &entry)?;
        }
    }

    update_world_card(conn, card_id, title, content, content_known, content_learned, content_secret, learned_visible, card_type, axis_layer)
}

/// Whitelist check for content field names (prevents SQL injection in revert_propagation).
fn validate_content_field(field: &str) -> Result<&str, String> {
    match field {
        "content" | "content_known" | "content_learned" | "content_secret" => Ok(field),
        _ => Err(format!("Invalid content field name in changelog: {}", field)),
    }
}

/// Revert all changes from a propagation batch using changelog old_values.
pub fn revert_propagation(conn: &Connection, propagation_id: &str) -> Result<Vec<String>, String> {
    let entries = list_changelog_for_propagation(conn, propagation_id)?;
    let mut reverted_card_ids = Vec::new();
    for entry in &entries {
        let field = validate_content_field(&entry.field_changed)?;
        let sql = format!("UPDATE world_cards SET {} = ?1, updated_at = datetime('now') WHERE id = ?2", field);
        conn.execute(&sql, rusqlite::params![entry.old_value, entry.card_id])
            .map_err(|e| format!("Failed to revert card {}: {}", entry.card_id, e))?;
        if !reverted_card_ids.contains(&entry.card_id) {
            reverted_card_ids.push(entry.card_id.clone());
        }
    }
    // Remove the changelog entries for this propagation
    conn.execute("DELETE FROM card_changelog WHERE propagation_id = ?1", [propagation_id])
        .map_err(|e| format!("Failed to delete changelog for propagation: {}", e))?;
    Ok(reverted_card_ids)
}

/// List all card touches across all sessions for a given set of card IDs.
pub fn list_card_touches_for_cards(conn: &Connection, card_ids: &[String]) -> Result<Vec<SessionCardTouch>, String> {
    if card_ids.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders: Vec<String> = (1..=card_ids.len()).map(|i| format!("?{}", i)).collect();
    let sql = format!(
        "SELECT id, session_id, card_id, touch_type, entry_id, created_at FROM session_card_touches WHERE card_id IN ({}) ORDER BY created_at",
        placeholders.join(", ")
    );
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_card_touches_for_cards: {}", e))?;
    let params: Vec<&dyn rusqlite::types::ToSql> = card_ids.iter().map(|id| id as &dyn rusqlite::types::ToSql).collect();
    let rows = stmt.query_map(params.as_slice(), |row| {
        Ok(SessionCardTouch {
            id: row.get(0)?, session_id: row.get(1)?, card_id: row.get(2)?,
            touch_type: row.get(3)?, entry_id: row.get(4)?, created_at: row.get(5)?,
        })
    })
    .map_err(|e| format!("Failed to query card touches: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read card touch row: {}", e))
}

// --- Plot seed flagging (Phase B: campaign-scoped junction) ---

pub fn set_campaign_plot_seed(conn: &Connection, campaign_id: &str, card_id: &str, is_plot_seed: bool) -> Result<(), String> {
    if is_plot_seed {
        conn.execute(
            "INSERT OR IGNORE INTO campaign_plot_seeds (campaign_id, card_id) VALUES (?1, ?2)",
            rusqlite::params![campaign_id, card_id],
        ).map_err(|e| format!("Failed to insert plot seed flag: {}", e))?;
    } else {
        conn.execute(
            "DELETE FROM campaign_plot_seeds WHERE campaign_id = ?1 AND card_id = ?2",
            rusqlite::params![campaign_id, card_id],
        ).map_err(|e| format!("Failed to remove plot seed flag: {}", e))?;
    }
    Ok(())
}

#[allow(dead_code)]
pub fn is_campaign_plot_seed(conn: &Connection, campaign_id: &str, card_id: &str) -> Result<bool, String> {
    let count: i32 = conn.query_row(
        "SELECT COUNT(*) FROM campaign_plot_seeds WHERE campaign_id = ?1 AND card_id = ?2",
        rusqlite::params![campaign_id, card_id],
        |row| row.get(0),
    ).map_err(|e| format!("Failed to check plot seed flag: {}", e))?;
    Ok(count > 0)
}

pub fn list_campaign_plot_seed_cards(conn: &Connection, campaign_id: &str) -> Result<Vec<WorldCard>, String> {
    let sql = format!(
        "SELECT {} FROM world_cards wc
         INNER JOIN campaign_plot_seeds cps ON cps.card_id = wc.id
         WHERE cps.campaign_id = ?1 AND wc.status = 'accepted'
         ORDER BY wc.created_at",
        WORLD_CARD_COLUMNS.split(',').map(|c| format!("wc.{}", c.trim())).collect::<Vec<_>>().join(", ")
    );
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_campaign_plot_seed_cards: {}", e))?;
    let rows = stmt.query_map([campaign_id], world_card_from_row)
        .map_err(|e| format!("Failed to query plot seed cards: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read plot seed card row: {}", e))
}

#[allow(dead_code)]
pub fn list_campaign_plot_seed_card_ids(conn: &Connection, campaign_id: &str) -> Result<std::collections::HashSet<String>, String> {
    let mut stmt = conn.prepare(
        "SELECT card_id FROM campaign_plot_seeds WHERE campaign_id = ?1"
    ).map_err(|e| format!("Failed to prepare plot seed id query: {}", e))?;
    let rows = stmt.query_map([campaign_id], |row| row.get(0))
        .map_err(|e| format!("Failed to query plot seed ids: {}", e))?;
    rows.collect::<Result<std::collections::HashSet<String>, _>>()
        .map_err(|e| format!("Failed to read plot seed id row: {}", e))
}

/// Clean up all campaign-scoped rows for a purged campaign.
/// Called after hard-delete of the campaign from index.db.
pub fn purge_campaign_scoped_rows(conn: &Connection, campaign_id: &str) -> Result<(), String> {
    // session_entries / session_flags / session_card_touches cascade via sessions FK
    conn.execute("DELETE FROM sessions WHERE campaign_id = ?1", [campaign_id])
        .map_err(|e| format!("Failed to purge sessions: {}", e))?;
    // character_exchanges / creation_scenarios / creation_answers / card_known_visibility cascade via player_characters FK
    conn.execute("DELETE FROM player_characters WHERE campaign_id = ?1", [campaign_id])
        .map_err(|e| format!("Failed to purge characters: {}", e))?;
    conn.execute("DELETE FROM campaign_plot_seeds WHERE campaign_id = ?1", [campaign_id])
        .map_err(|e| format!("Failed to purge plot seed flags: {}", e))?;
    Ok(())
}

// --- Seed QA: creation_scenarios + creation_answers (Phase 5) ---

const SCENARIO_COLS: &str = "id, character_id, plot_seed_card_id, turn, prompt, options_json, model_used, created_at";

fn scenario_from_row(row: &rusqlite::Row) -> rusqlite::Result<CreationScenario> {
    Ok(CreationScenario {
        id: row.get(0)?,
        character_id: row.get(1)?,
        plot_seed_card_id: row.get(2)?,
        turn: row.get(3)?,
        prompt: row.get(4)?,
        options_json: row.get(5)?,
        model_used: row.get(6)?,
        created_at: row.get(7)?,
    })
}

pub fn insert_creation_scenario(conn: &Connection, s: &CreationScenario) -> Result<(), String> {
    conn.execute(
        "INSERT INTO creation_scenarios (id, character_id, plot_seed_card_id, turn, prompt, options_json, model_used, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![s.id, s.character_id, s.plot_seed_card_id, s.turn, s.prompt, s.options_json, s.model_used, s.created_at],
    ).map_err(|e| format!("Failed to insert creation scenario: {}", e))?;
    Ok(())
}

pub fn get_creation_scenario(conn: &Connection, id: &str) -> Result<Option<CreationScenario>, String> {
    let sql = format!("SELECT {} FROM creation_scenarios WHERE id = ?1", SCENARIO_COLS);
    match conn.query_row(&sql, [id], scenario_from_row) {
        Ok(s) => Ok(Some(s)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get creation scenario: {}", e)),
    }
}

pub fn list_creation_scenarios(conn: &Connection, character_id: &str) -> Result<Vec<CreationScenario>, String> {
    let sql = format!("SELECT {} FROM creation_scenarios WHERE character_id = ?1 ORDER BY turn", SCENARIO_COLS);
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_creation_scenarios: {}", e))?;
    let rows = stmt.query_map([character_id], scenario_from_row)
        .map_err(|e| format!("Failed to query creation scenarios: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read creation scenario row: {}", e))
}

#[allow(dead_code)]
pub fn count_creation_scenarios(conn: &Connection, character_id: &str) -> Result<i32, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM creation_scenarios WHERE character_id = ?1",
        [character_id],
        |row| row.get(0),
    ).map_err(|e| format!("Failed to count creation scenarios: {}", e))
}

const ANSWER_COLS: &str = "id, character_id, scenario_id, choice_index, free_text, resolved_deltas_json, created_at";

fn answer_from_row(row: &rusqlite::Row) -> rusqlite::Result<CreationAnswer> {
    Ok(CreationAnswer {
        id: row.get(0)?,
        character_id: row.get(1)?,
        scenario_id: row.get(2)?,
        choice_index: row.get(3)?,
        free_text: row.get(4)?,
        resolved_deltas_json: row.get(5)?,
        created_at: row.get(6)?,
    })
}

pub fn insert_creation_answer(conn: &Connection, a: &CreationAnswer) -> Result<(), String> {
    conn.execute(
        "INSERT INTO creation_answers (id, character_id, scenario_id, choice_index, free_text, resolved_deltas_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![a.id, a.character_id, a.scenario_id, a.choice_index, a.free_text, a.resolved_deltas_json, a.created_at],
    ).map_err(|e| format!("Failed to insert creation answer: {}", e))?;
    Ok(())
}

pub fn list_creation_answers(conn: &Connection, character_id: &str) -> Result<Vec<CreationAnswer>, String> {
    let sql = format!("SELECT {} FROM creation_answers WHERE character_id = ?1 ORDER BY created_at", ANSWER_COLS);
    let mut stmt = conn.prepare(&sql)
        .map_err(|e| format!("Failed to prepare list_creation_answers: {}", e))?;
    let rows = stmt.query_map([character_id], answer_from_row)
        .map_err(|e| format!("Failed to query creation answers: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read creation answer row: {}", e))
}

/// Answer count per scenario — used to prevent double-submission.
pub fn count_answers_for_scenario(conn: &Connection, scenario_id: &str) -> Result<i32, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM creation_answers WHERE scenario_id = ?1",
        [scenario_id],
        |row| row.get(0),
    ).map_err(|e| format!("Failed to count answers for scenario: {}", e))
}

// --- World primitives (Distributed Grounding) ---

const PRIMITIVE_COLS: &str = "id, name, body, layer, source, source_seed_hash, status, embedding, created_at, updated_at";

fn world_primitive_from_row(row: &rusqlite::Row) -> rusqlite::Result<WorldPrimitive> {
    let embedding_blob: Option<Vec<u8>> = row.get(7)?;
    let embedding = embedding_blob.and_then(|b| bincode::deserialize::<Vec<f32>>(&b).ok());
    Ok(WorldPrimitive {
        id: row.get(0)?,
        name: row.get(1)?,
        body: row.get(2)?,
        layer: row.get(3)?,
        source: row.get(4)?,
        source_seed_hash: row.get(5)?,
        status: row.get(6)?,
        embedding,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

pub fn insert_proposed_primitive(
    conn: &Connection,
    primitive: &WorldPrimitive,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO world_primitives (id, name, body, layer, source, source_seed_hash, status, embedding, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8, ?9)",
        rusqlite::params![
            primitive.id, primitive.name, primitive.body, primitive.layer,
            primitive.source, primitive.source_seed_hash, primitive.status,
            primitive.created_at, primitive.updated_at,
        ],
    ).map_err(|e| format!("Failed to insert proposed primitive: {}", e))?;
    Ok(())
}

pub fn list_world_primitives(
    conn: &Connection,
    status_filter: Option<&str>,
) -> Result<Vec<WorldPrimitive>, String> {
    let sql = format!(
        "SELECT {} FROM world_primitives {} ORDER BY layer, created_at",
        PRIMITIVE_COLS,
        if status_filter.is_some() { "WHERE status = ?1" } else { "" }
    );
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = if let Some(s) = status_filter {
        stmt.query_map([s], world_primitive_from_row)
    } else {
        stmt.query_map([], world_primitive_from_row)
    }.map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
}

pub fn get_world_primitive(conn: &Connection, id: &str) -> Result<Option<WorldPrimitive>, String> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM world_primitives WHERE id = ?1", PRIMITIVE_COLS
    )).map_err(|e| e.to_string())?;
    let mut rows = stmt.query([id]).map_err(|e| e.to_string())?;
    if let Some(row) = rows.next().map_err(|e| e.to_string())? {
        Ok(Some(world_primitive_from_row(row).map_err(|e| e.to_string())?))
    } else {
        Ok(None)
    }
}

pub fn accept_world_primitive_with_embedding(
    conn: &Connection,
    id: &str,
    new_body: Option<&str>,
    embedding: &[f32],
) -> Result<(), String> {
    let blob = bincode::serialize(&embedding.to_vec())
        .map_err(|e| format!("Failed to serialize embedding: {}", e))?;
    let now = chrono::Utc::now().to_rfc3339();
    if let Some(body) = new_body {
        conn.execute(
            "UPDATE world_primitives SET status = 'accepted', body = ?1, embedding = ?2, updated_at = ?3 WHERE id = ?4",
            rusqlite::params![body, blob, now, id],
        ).map_err(|e| format!("Failed to accept primitive: {}", e))?;
    } else {
        conn.execute(
            "UPDATE world_primitives SET status = 'accepted', embedding = ?1, updated_at = ?2 WHERE id = ?3",
            rusqlite::params![blob, now, id],
        ).map_err(|e| format!("Failed to accept primitive: {}", e))?;
    }
    Ok(())
}

pub fn reject_world_primitive(conn: &Connection, id: &str) -> Result<(), String> {
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE world_primitives SET status = 'rejected', updated_at = ?1 WHERE id = ?2",
        rusqlite::params![now, id],
    ).map_err(|e| format!("Failed to reject primitive: {}", e))?;
    Ok(())
}

pub fn update_accepted_world_primitive(
    conn: &Connection,
    old_id: &str,
    new_id: &str,
    name: &str,
    body: &str,
    layer: &str,
    embedding: &[f32],
) -> Result<(), String> {
    let blob = bincode::serialize(&embedding.to_vec())
        .map_err(|e| format!("Failed to serialize embedding: {}", e))?;
    let now = chrono::Utc::now().to_rfc3339();
    if old_id == new_id {
        conn.execute(
            "UPDATE world_primitives SET name = ?1, body = ?2, layer = ?3, source = 'edited', embedding = ?4, updated_at = ?5 WHERE id = ?6",
            rusqlite::params![name, body, layer, blob, now, old_id],
        ).map_err(|e| format!("Failed to update primitive: {}", e))?;
    } else {
        // Body changed → content-addressed id changes. Migrate junction rows to the new id
        // so cards that cited this primitive retain their decomposition links.
        let tx = conn.unchecked_transaction()
            .map_err(|e| format!("Failed to begin transaction: {}", e))?;
        tx.execute(
            "INSERT INTO world_primitives (id, name, body, layer, source, source_seed_hash, status, embedding, created_at, updated_at)
             SELECT ?1, ?2, ?3, ?4, 'edited', source_seed_hash, 'accepted', ?5, ?6, ?6
             FROM world_primitives WHERE id = ?7",
            rusqlite::params![new_id, name, body, layer, blob, now, old_id],
        ).map_err(|e| format!("Failed to insert edited primitive: {}", e))?;
        // Re-point any existing citations from old_id → new_id. INSERT OR REPLACE handles
        // the rare case where a card already has a row keyed on new_id (PK is (card_id, primitive_id)).
        tx.execute(
            "INSERT OR REPLACE INTO card_primitive_decomposition (card_id, primitive_id, weight, created_at)
             SELECT card_id, ?1, weight, created_at
             FROM card_primitive_decomposition WHERE primitive_id = ?2",
            rusqlite::params![new_id, old_id],
        ).map_err(|e| format!("Failed to migrate decomposition links: {}", e))?;
        tx.execute(
            "DELETE FROM card_primitive_decomposition WHERE primitive_id = ?1",
            [old_id],
        ).map_err(|e| format!("Failed to clear old decomposition links: {}", e))?;
        tx.execute(
            "DELETE FROM world_primitives WHERE id = ?1",
            [old_id],
        ).map_err(|e| format!("Failed to delete old primitive: {}", e))?;
        tx.commit().map_err(|e| format!("Failed to commit primitive edit: {}", e))?;
    }
    Ok(())
}

pub fn delete_world_primitive(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM world_primitives WHERE id = ?1", [id])
        .map_err(|e| format!("Failed to delete primitive: {}", e))?;
    Ok(())
}

pub fn set_card_primitive_decomposition(
    conn: &Connection,
    card_id: &str,
    entries: &[PrimitiveDecompositionEntry],
) -> Result<(), String> {
    conn.execute(
        "DELETE FROM card_primitive_decomposition WHERE card_id = ?1",
        [card_id],
    ).map_err(|e| format!("Failed to clear decomposition: {}", e))?;
    let now = chrono::Utc::now().to_rfc3339();
    for entry in entries {
        // Skip silently if the primitive id is not known (e.g. LLM hallucinated id).
        let exists = conn.query_row(
            "SELECT 1 FROM world_primitives WHERE id = ?1 AND status = 'accepted'",
            [&entry.primitive_id],
            |_| Ok(()),
        ).is_ok();
        if !exists { continue; }
        conn.execute(
            "INSERT OR REPLACE INTO card_primitive_decomposition (card_id, primitive_id, weight, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![card_id, entry.primitive_id, entry.weight, now],
        ).map_err(|e| format!("Failed to insert decomposition row: {}", e))?;
    }
    Ok(())
}

pub fn get_card_primitive_decomposition(
    conn: &Connection,
    card_id: &str,
) -> Result<Vec<PrimitiveDecompositionEntry>, String> {
    let mut stmt = conn.prepare(
        "SELECT primitive_id, weight FROM card_primitive_decomposition WHERE card_id = ?1"
    ).map_err(|e| e.to_string())?;
    let rows = stmt.query_map([card_id], |row| {
        Ok(PrimitiveDecompositionEntry {
            primitive_id: row.get(0)?,
            weight: row.get(1)?,
        })
    }).map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(|e| e.to_string())
}

// --- World archetype primitives (corroboration substrate) ---

pub fn insert_world_archetype_primitive(conn: &Connection, p: &WorldArchetypePrimitive) -> Result<(), String> {
    conn.execute(
        "INSERT INTO world_archetype_primitives (id, kind, payload, weight, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![p.id, p.kind, p.payload, p.weight, p.created_at],
    )
    .map_err(|e| format!("Failed to insert world archetype primitive: {}", e))?;
    Ok(())
}

pub fn update_world_archetype_primitive(conn: &Connection, id: &str, payload: &str, weight: f64) -> Result<(), String> {
    conn.execute(
        "UPDATE world_archetype_primitives SET payload = ?1, weight = ?2 WHERE id = ?3",
        rusqlite::params![payload, weight, id],
    )
    .map_err(|e| format!("Failed to update world archetype primitive: {}", e))?;
    Ok(())
}

fn world_archetype_primitive_from_row(row: &rusqlite::Row) -> rusqlite::Result<WorldArchetypePrimitive> {
    Ok(WorldArchetypePrimitive {
        id: row.get(0)?,
        kind: row.get(1)?,
        payload: row.get(2)?,
        weight: row.get(3)?,
        created_at: row.get(4)?,
    })
}

pub fn list_world_archetype_primitives(conn: &Connection) -> Result<Vec<WorldArchetypePrimitive>, String> {
    let mut stmt = conn
        .prepare("SELECT id, kind, payload, weight, created_at FROM world_archetype_primitives ORDER BY weight DESC, created_at ASC")
        .map_err(|e| format!("Failed to prepare list_world_archetype_primitives: {}", e))?;
    let rows = stmt
        .query_map([], world_archetype_primitive_from_row)
        .map_err(|e| format!("Failed to query world_archetype_primitives: {}", e))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("Failed to read world archetype primitive row: {}", e))
}

pub fn get_world_archetype_primitive(conn: &Connection, id: &str) -> Result<Option<WorldArchetypePrimitive>, String> {
    match conn.query_row(
        "SELECT id, kind, payload, weight, created_at FROM world_archetype_primitives WHERE id = ?1",
        [id],
        world_archetype_primitive_from_row,
    ) {
        Ok(p) => Ok(Some(p)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(format!("Failed to get world archetype primitive: {}", e)),
    }
}

pub fn delete_world_archetype_primitive(conn: &Connection, id: &str) -> Result<(), String> {
    conn.execute("DELETE FROM world_archetype_primitives WHERE id = ?1", [id])
        .map_err(|e| format!("Failed to delete world archetype primitive: {}", e))?;
    Ok(())
}
// --- Phase B tests: world/campaign semantics ---

#[cfg(test)]
mod phase_b_tests {
    use super::*;

    fn make_test_card(id: &str, title: &str) -> WorldCard {
        WorldCard {
            id: id.into(),
            card_type: "faction".into(),
            title: title.into(),
            content: "x".into(),
            content_known: None,
            content_learned: None,
            content_secret: None,
            learned_visible: false,
            axis_layer: None,
            seed_resonance: None,
            seed_resonance_note: None,
            source: "manual".into(),
            status: "accepted".into(),
            graph_x: None,
            graph_y: None,
            metadata_json: None,
            is_anchor: false,
            created_at: "2026-01-01".into(),
            updated_at: "2026-01-01".into(),
        }
    }

    fn in_memory_world() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        conn.execute_batch(WORLD_SCHEMA).unwrap();
        conn
    }

    fn in_memory_index() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(INDEX_SCHEMA).unwrap();
        conn
    }

    #[test]
    fn world_create_and_list() {
        let conn = in_memory_index();
        let w = World {
            id: "w1".into(),
            name: "Grief Road".into(),
            seed_preview: None,
            deleted_at: None,
            created_at: "2026-01-01".into(),
            updated_at: "2026-01-01".into(),
        };
        insert_world(&conn, &w).unwrap();
        let worlds = list_worlds(&conn).unwrap();
        assert_eq!(worlds.len(), 1);
        assert_eq!(worlds[0].name, "Grief Road");
    }

    #[test]
    fn campaign_requires_world_fk() {
        let conn = in_memory_index();
        // Insert campaign without parent world should fail FK
        let c = Campaign {
            is_playground: false,
            id: "c1".into(),
            world_id: "missing".into(),
            name: "x".into(),
            game_system: None,
            campaign_seed: None,
            campaign_seed_preview: None,
            deleted_at: None,
            created_at: "x".into(),
            updated_at: "x".into(),
        };
        // FK enforcement requires pragma on
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        assert!(insert_campaign(&conn, &c).is_err());
    }

    #[test]
    fn plot_seed_isolation_between_campaigns() {
        let conn = in_memory_world();
        insert_world_card(&conn, &make_test_card("card1", "Dead Lighthouse")).unwrap();

        // Flag in campaign A, check B doesn't see it
        set_campaign_plot_seed(&conn, "camp_a", "card1", true).unwrap();
        assert!(is_campaign_plot_seed(&conn, "camp_a", "card1").unwrap());
        assert!(!is_campaign_plot_seed(&conn, "camp_b", "card1").unwrap());

        let a_seeds = list_campaign_plot_seed_cards(&conn, "camp_a").unwrap();
        let b_seeds = list_campaign_plot_seed_cards(&conn, "camp_b").unwrap();
        assert_eq!(a_seeds.len(), 1);
        assert_eq!(b_seeds.len(), 0);
    }

    #[test]
    fn plot_seed_toggle_off() {
        let conn = in_memory_world();
        insert_world_card(&conn, &make_test_card("card1", "x")).unwrap();
        set_campaign_plot_seed(&conn, "camp_a", "card1", true).unwrap();
        assert!(is_campaign_plot_seed(&conn, "camp_a", "card1").unwrap());
        set_campaign_plot_seed(&conn, "camp_a", "card1", false).unwrap();
        assert!(!is_campaign_plot_seed(&conn, "camp_a", "card1").unwrap());
    }

    #[test]
    fn purge_campaign_cleans_scoped_rows() {
        let conn = in_memory_world();
        insert_world_card(&conn, &make_test_card("card1", "x")).unwrap();
        set_campaign_plot_seed(&conn, "camp_a", "card1", true).unwrap();

        // Seed a session + character belonging to camp_a
        let s = Session {
            id: "s1".into(), campaign_id: "camp_a".into(),
            title: "Session 1".into(), session_number: 1,
            status: "active".into(), summary: None, summary_edited: false,
            started_at: "x".into(), ended_at: None,
            created_at: "x".into(), updated_at: "x".into(),
        };
        insert_session(&conn, &s).unwrap();
        let pc = PlayerCharacter {
            id: "pc1".into(), campaign_id: "camp_a".into(),
            card_id: None, player_name: "P".into(),
            concept: None, status: "draft".into(),
            metadata_json: None,
            created_at: "x".into(), updated_at: "x".into(),
        };
        insert_player_character(&conn, &pc).unwrap();

        purge_campaign_scoped_rows(&conn, "camp_a").unwrap();

        assert_eq!(list_sessions(&conn, "camp_a").unwrap().len(), 0);
        assert_eq!(list_player_characters(&conn, "camp_a").unwrap().len(), 0);
        assert_eq!(list_campaign_plot_seed_cards(&conn, "camp_a").unwrap().len(), 0);
        // World card remains (campaigns don't own it)
        assert!(get_world_card(&conn, "card1").unwrap().is_some());
    }

    #[test]
    fn soft_delete_world_cascades_to_campaigns() {
        let conn = in_memory_index();
        insert_world(&conn, &World {
            id: "w1".into(), name: "w".into(), seed_preview: None, deleted_at: None,
            created_at: "x".into(), updated_at: "x".into(),
        }).unwrap();
        insert_campaign(&conn, &Campaign {
            is_playground: false,
            id: "c1".into(), world_id: "w1".into(), name: "x".into(),
            game_system: None, campaign_seed: None, campaign_seed_preview: None,
            deleted_at: None, created_at: "x".into(), updated_at: "x".into(),
        }).unwrap();
        soft_delete_world(&conn, "w1").unwrap();
        assert!(list_worlds(&conn).unwrap().is_empty());
        assert!(list_campaigns(&conn).unwrap().is_empty());
        assert_eq!(list_trashed_worlds(&conn).unwrap().len(), 1);
        assert_eq!(list_trashed_campaigns(&conn).unwrap().len(), 1);
    }

    #[test]
    fn list_campaigns_in_world_filters() {
        let conn = in_memory_index();
        for wid in ["w1", "w2"] {
            insert_world(&conn, &World {
                id: wid.into(), name: wid.into(), seed_preview: None, deleted_at: None,
                created_at: "x".into(), updated_at: "x".into(),
            }).unwrap();
        }
        insert_campaign(&conn, &Campaign {
            is_playground: false,
            id: "c1".into(), world_id: "w1".into(), name: "A".into(),
            game_system: None, campaign_seed: None, campaign_seed_preview: None,
            deleted_at: None, created_at: "x".into(), updated_at: "x".into(),
        }).unwrap();
        insert_campaign(&conn, &Campaign {
            is_playground: false,
            id: "c2".into(), world_id: "w2".into(), name: "B".into(),
            game_system: None, campaign_seed: None, campaign_seed_preview: None,
            deleted_at: None, created_at: "x".into(), updated_at: "x".into(),
        }).unwrap();

        let w1_c = list_campaigns_in_world(&conn, "w1").unwrap();
        assert_eq!(w1_c.len(), 1);
        assert_eq!(w1_c[0].name, "A");
    }
}

// --- Anchor card tests ---

#[cfg(test)]
mod anchor_tests {
    use super::*;

    fn make_card(id: &str, title: &str) -> WorldCard {
        WorldCard {
            id: id.into(),
            card_type: "faction".into(),
            title: title.into(),
            content: "x".into(),
            content_known: None, content_learned: None, content_secret: None,
            learned_visible: false, axis_layer: None,
            seed_resonance: None, seed_resonance_note: None,
            source: "manual".into(), status: "accepted".into(),
            graph_x: None, graph_y: None, metadata_json: None,
            is_anchor: false,
            created_at: "2026-04-30T00:00:00Z".into(),
            updated_at: "2026-04-30T00:00:00Z".into(),
        }
    }

    fn fresh_world_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        conn.execute_batch(WORLD_SCHEMA).unwrap();
        apply_world_db_migrations(&conn).unwrap();
        conn
    }

    #[test]
    fn set_and_list_anchor_cards() {
        let conn = fresh_world_db();
        insert_world_card(&conn, &make_card("a", "Anchor A")).unwrap();
        insert_world_card(&conn, &make_card("b", "Plain B")).unwrap();
        insert_world_card(&conn, &make_card("c", "Anchor C")).unwrap();

        // Initially no anchors
        assert!(list_anchor_cards(&conn).unwrap().is_empty());

        // Flag two; round-trip via list_anchor_cards
        set_card_anchor(&conn, "a", true).unwrap();
        set_card_anchor(&conn, "c", true).unwrap();
        let anchors = list_anchor_cards(&conn).unwrap();
        assert_eq!(anchors.len(), 2);
        let titles: std::collections::HashSet<_> = anchors.iter().map(|c| c.title.clone()).collect();
        assert!(titles.contains("Anchor A"));
        assert!(titles.contains("Anchor C"));
        assert!(anchors.iter().all(|c| c.is_anchor));

        // Unflag and verify removal
        set_card_anchor(&conn, "a", false).unwrap();
        let anchors = list_anchor_cards(&conn).unwrap();
        assert_eq!(anchors.len(), 1);
        assert_eq!(anchors[0].id, "c");

        // get_world_card reflects the flag
        assert!(get_world_card(&conn, "c").unwrap().unwrap().is_anchor);
        assert!(!get_world_card(&conn, "a").unwrap().unwrap().is_anchor);
    }

    #[test]
    fn list_anchor_cards_excludes_proposed() {
        let conn = fresh_world_db();
        let mut proposed = make_card("p", "Proposed Anchor");
        proposed.status = "proposed".into();
        proposed.is_anchor = true;
        insert_world_card(&conn, &proposed).unwrap();

        // Even though is_anchor=1, status='proposed' excludes it
        assert!(list_anchor_cards(&conn).unwrap().is_empty());
    }

    /// Migration must add is_anchor to a legacy world.db that predates this column.
    /// Build a schema_v0 world_cards table by hand, insert a row, then run migrations
    /// and confirm the column appears with the correct default.
    #[test]
    fn migration_adds_is_anchor_to_legacy_db() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        // Schema as it existed before this PR — no is_anchor column, user_version = 0.
        conn.execute_batch("
            CREATE TABLE world_cards (
                id TEXT PRIMARY KEY,
                card_type TEXT NOT NULL,
                title TEXT NOT NULL,
                content TEXT NOT NULL,
                content_known TEXT, content_learned TEXT, content_secret TEXT,
                learned_visible INTEGER NOT NULL DEFAULT 0,
                axis_layer TEXT,
                seed_resonance REAL, seed_resonance_note TEXT,
                source TEXT NOT NULL DEFAULT 'seed_dialogue',
                status TEXT NOT NULL DEFAULT 'accepted',
                graph_x REAL, graph_y REAL,
                metadata_json TEXT,
                created_at TEXT NOT NULL DEFAULT (datetime('now')),
                updated_at TEXT NOT NULL DEFAULT (datetime('now'))
            );
            INSERT INTO world_cards (id, card_type, title, content)
                VALUES ('legacy', 'faction', 'Legacy Card', 'pre-migration');
        ").unwrap();

        assert!(!column_exists(&conn, "world_cards", "is_anchor").unwrap());

        apply_world_db_migrations(&conn).unwrap();

        assert!(column_exists(&conn, "world_cards", "is_anchor").unwrap());
        let v: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, WORLD_DB_SCHEMA_VERSION);
        let is_anchor: i32 = conn.query_row(
            "SELECT is_anchor FROM world_cards WHERE id = 'legacy'", [], |r| r.get(0)
        ).unwrap();
        assert_eq!(is_anchor, 0, "default value for legacy rows must be 0");
    }

    /// Regression (Erah's Midgard, 2026-10-06): a legacy world.db whose
    /// world_cards predates is_anchor must OPEN cleanly. The bug: WORLD_SCHEMA
    /// created idx_world_cards_anchor before apply_world_db_migrations could
    /// ALTER, so schema-on-open failed with "no such column: is_anchor".
    /// Goes through the real open_world_db, twice (reopen must be clean too).
    #[test]
    fn open_world_db_legacy_is_anchor_opens_clean_and_reopens() {
        let base = std::env::temp_dir().join(format!(
            "kyma-ws1-legacy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&base).unwrap();
        let wid = "legacy-world";
        let dir = base.join(wid);
        std::fs::create_dir_all(&dir).unwrap();

        // Old-shape world_cards (no is_anchor, user_version = 0), one row.
        {
            let conn = Connection::open(dir.join("world.db")).unwrap();
            conn.execute_batch("
                CREATE TABLE world_cards (
                    id TEXT PRIMARY KEY,
                    card_type TEXT NOT NULL,
                    title TEXT NOT NULL,
                    content TEXT NOT NULL,
                    content_known TEXT, content_learned TEXT, content_secret TEXT,
                    learned_visible INTEGER NOT NULL DEFAULT 0,
                    axis_layer TEXT,
                    seed_resonance REAL, seed_resonance_note TEXT,
                    source TEXT NOT NULL DEFAULT 'seed_dialogue',
                    status TEXT NOT NULL DEFAULT 'accepted',
                    graph_x REAL, graph_y REAL,
                    metadata_json TEXT,
                    created_at TEXT NOT NULL DEFAULT (datetime('now')),
                    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
                );
                INSERT INTO world_cards (id, card_type, title, content)
                    VALUES ('midgard', 'faction', 'Old Card', 'pre-is_anchor');
            ").unwrap();
        }

        // First open: used to abort with "no such column: is_anchor".
        let conn = open_world_db(&base, wid).unwrap().expect("db exists");
        assert!(column_exists(&conn, "world_cards", "is_anchor").unwrap());
        let has_index: i32 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_world_cards_anchor'",
            [], |r| r.get(0)).unwrap();
        assert_eq!(has_index, 1, "anchor index must exist after open+migration");
        let legacy: i32 = conn.query_row(
            "SELECT is_anchor FROM world_cards WHERE id='midgard'", [], |r| r.get(0)).unwrap();
        assert_eq!(legacy, 0, "legacy row keeps default 0");
        assert!(get_world_card(&conn, "midgard").unwrap().is_some());
        drop(conn);

        // Reopen: clean, idempotent, version stamped.
        let conn = open_world_db(&base, wid).unwrap().expect("db exists");
        let v: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, WORLD_DB_SCHEMA_VERSION);
        drop(conn);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Migration is idempotent: running it twice doesn't error and leaves
    /// user_version at the target. Required because open_world_db calls it
    /// on every open.
    #[test]
    fn migration_is_idempotent() {
        let conn = fresh_world_db();
        // Already at WORLD_DB_SCHEMA_VERSION via fresh_world_db.
        apply_world_db_migrations(&conn).unwrap();
        apply_world_db_migrations(&conn).unwrap();
        let v: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, WORLD_DB_SCHEMA_VERSION);
    }
}

// --- Intent 3: SillyTavern character-card import (design §1.3) ---
//
// Data-plane persistence for the `import_st_card` command: an ST card lands
// as a `world_cards` row (card_type="character", source="st_import",
// status="proposed") plus a `player_characters` wrapper (status="draft").
// No new columns or tables: every ST field without a native home lives in
// the existing metadata_json columns (mapping in crate::stcard), so
// WORLD_DB_SCHEMA_VERSION / PRAGMA user_version are untouched by this
// module — no migration arm, and the DROP precedent is not exercised.
//
// Idempotency contract for (ST name, character_version):
//   * identical content hash    -> "skipped-unchanged" (no writes at all)
//   * different hash, proposed  -> "updated" in place; Kyma-side layers
//                                  (known/learned/secret), status, anchor
//                                  flag and non-ST metadata keys preserved
//   * different hash, accepted  -> "skipped-protected" — a card a human
//                                  accepted is never clobbered
//   * new name or new version   -> "created"

/// Metadata keys owned by the ST importer (refreshed wholesale on update;
/// every other metadata key is Kyma-side state and survives an update).
const ST_IMPORT_OWNED_KEYS: [&str; 13] = [
    "personality", "scenario", "first_mes", "mes_example", "creator_notes",
    "alternate_greetings", "tags", "creator", "character_version",
    "extensions", "character_book", "st_prompt_import", "st_import",
];

fn st_meta_str(meta: &serde_json::Value, key: &str) -> String {
    meta.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string()
}

pub fn upsert_st_character(
    conn: &Connection,
    card: &WorldCard,
    pc: &PlayerCharacter,
) -> Result<crate::stcard::StImportOutcome, String> {
    let incoming: serde_json::Value = match card.metadata_json.as_deref() {
        Some(s) => serde_json::from_str(s).unwrap_or_else(|_| serde_json::json!({})),
        None => serde_json::json!({}),
    };
    let incoming_sha = incoming
        .get("st_import")
        .and_then(|v| v.get("source_sha256"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let incoming_version = st_meta_str(&incoming, "character_version");

    let candidates: Vec<(String, String, Option<String>)> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, status, metadata_json FROM world_cards \
                 WHERE card_type = 'character' AND source = 'st_import' AND title = ?1",
            )
            .map_err(|e| format!("st_import lookup prepare failed: {e}"))?;
        let rows = stmt
            .query_map(rusqlite::params![&card.title], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(|e| format!("st_import lookup failed: {e}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("st_import lookup row failed: {e}"))?;
        rows
    };
    let existing = candidates.into_iter().find(|(_, _, meta)| {
        let m: serde_json::Value = match meta.as_deref() {
            Some(s) => serde_json::from_str(s).unwrap_or_else(|_| serde_json::json!(null)),
            None => serde_json::json!(null),
        };
        st_meta_str(&m, "character_version") == incoming_version
    });

    let (outcome, card_id, character_id, detail) = match existing {
        Some((card_id, status, existing_meta)) => {
            let existing_sha = existing_meta
                .as_deref()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                .map(|m| {
                    m.get("st_import")
                        .and_then(|v| v.get("source_sha256"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                })
                .unwrap_or_default();
            let linked_pcs: Vec<String> = {
                let mut stmt = conn
                    .prepare(
                        "SELECT id FROM player_characters WHERE card_id = ?1 \
                         ORDER BY created_at, id",
                    )
                    .map_err(|e| format!("st_import pc lookup failed: {e}"))?;
                let ids = stmt
                    .query_map(rusqlite::params![&card_id], |r| r.get::<_, String>(0))
                    .map_err(|e| format!("st_import pc lookup failed: {e}"))?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| format!("st_import pc row failed: {e}"))?;
                drop(stmt);
                ids
            };
            let missing_wrapper = || {
                if linked_pcs.is_empty() {
                    Some("no player_characters wrapper row for this card".to_string())
                } else {
                    None
                }
            };
            if !incoming_sha.is_empty() && existing_sha == incoming_sha {
                ("skipped-unchanged".to_string(), card_id, linked_pcs.first().cloned(), missing_wrapper())
            } else if status == "accepted" {
                ("skipped-protected".to_string(), card_id, linked_pcs.first().cloned(), missing_wrapper())
            } else {
                // Update in place: refresh ST-owned keys only; Kyma-side
                // layers, status, anchor and non-ST metadata keys untouched.
                let mut merged: serde_json::Map<String, serde_json::Value> = existing_meta
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                    .and_then(|v| v.as_object().cloned())
                    .unwrap_or_default();
                if let Some(obj) = incoming.as_object() {
                    for key in ST_IMPORT_OWNED_KEYS {
                        if let Some(v) = obj.get(key) {
                            merged.insert(key.to_string(), v.clone());
                        }
                    }
                }
                let merged_json = serde_json::Value::Object(merged).to_string();
                conn.execute(
                    "UPDATE world_cards SET content = ?1, metadata_json = ?2, updated_at = ?3 WHERE id = ?4",
                    rusqlite::params![&card.content, &merged_json, &card.updated_at, &card_id],
                )
                .map_err(|e| format!("st_import card update failed: {e}"))?;
                let pc_id = if linked_pcs.is_empty() {
                    // No wrapper rows (manual deletion): revive one honestly.
                    let revived = PlayerCharacter {
                        card_id: Some(card_id.clone()),
                        ..pc.clone()
                    };
                    insert_player_character(conn, &revived)?;
                    Some(revived.id.clone())
                } else {
                    // Reviewer-A N1: refresh EVERY wrapper row for this card.
                    conn.execute(
                        "UPDATE player_characters SET player_name = ?1, updated_at = ?2 WHERE card_id = ?3",
                        rusqlite::params![&pc.player_name, &pc.updated_at, &card_id],
                    )
                    .map_err(|e| format!("st_import pc update failed: {e}"))?;
                    linked_pcs.first().cloned()
                };
                ("updated".to_string(), card_id, pc_id, None)
            }
        }
        None => {
            conn.execute(
                "INSERT INTO world_cards (id, card_type, title, content, content_known, content_learned, content_secret, learned_visible, axis_layer, seed_resonance, seed_resonance_note, source, status, graph_x, graph_y, metadata_json, is_anchor, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
                rusqlite::params![
                    &card.id, &card.card_type, &card.title, &card.content, &card.content_known,
                    &card.content_learned, &card.content_secret, card.learned_visible,
                    &card.axis_layer, &card.seed_resonance, &card.seed_resonance_note,
                    &card.source, &card.status, &card.graph_x, &card.graph_y,
                    &card.metadata_json, card.is_anchor, &card.created_at, &card.updated_at
                ],
            )
            .map_err(|e| format!("st_import card insert failed: {e}"))?;
            insert_player_character(conn, pc)?;
            ("created".to_string(), card.id.clone(), Some(pc.id.clone()), None)
        }
    };

    Ok(crate::stcard::StImportOutcome {
        outcome,
        card_id,
        character_id,
        detail,
        name: card.title.clone(),
        character_version: incoming_version,
        source_sha256: incoming_sha,
    })
}

#[cfg(test)]
mod st_import_tests {
    use super::*;
    use crate::stcard;

    fn in_memory_world_v1() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        conn.execute_batch(WORLD_SCHEMA).unwrap();
        apply_world_db_migrations(&conn).unwrap();
        conn
    }

    fn import_one(conn: &Connection, version: &str, description: &str, tag: &str) -> stcard::StImportOutcome {
        let text = stcard::fixture_card_json(version, description);
        let card = stcard::parse_st_card_json(&text).unwrap();
        let mapping = stcard::map_st_card(&card);
        let now = "2026-10-06T00:00:00Z".to_string();
        let (wc, pc) = stcard::build_rows(
            &card,
            &mapping,
            "campaign-1",
            &format!("card-{tag}"),
            &format!("pc-{tag}"),
            &now,
        );
        upsert_st_character(conn, &wc, &pc).unwrap()
    }

    #[test]
    fn st_import_creates_rows_and_round_trips_every_field() {
        let conn = in_memory_world_v1();
        let out = import_one(&conn, "1.0", "DESC-MAIN", "rt");
        assert_eq!(out.outcome, "created");

        let card = get_world_card(&conn, &out.card_id).unwrap().expect("card row");
        assert_eq!(card.card_type, "character");
        assert_eq!(card.title, "Testera the Keeper");
        assert_eq!(card.source, "st_import");
        assert_eq!(card.status, "proposed");
        assert_eq!(card.content, "DESC-MAIN\n\n## Personality\n\nPERS-MAIN");
        assert!(card.content_known.is_none() && card.content_learned.is_none() && card.content_secret.is_none());
        assert!(!card.is_anchor);

        let src: serde_json::Value =
            serde_json::from_str(&stcard::fixture_card_json("1.0", "DESC-MAIN")).unwrap();
        let meta: serde_json::Value =
            serde_json::from_str(card.metadata_json.as_deref().unwrap()).unwrap();
        // Field-by-field equality against the fixture, per the §1.3 table.
        for (key, want) in [
            ("personality", &src["data"]["personality"]),
            ("scenario", &src["data"]["scenario"]),
            ("first_mes", &src["data"]["first_mes"]),
            ("mes_example", &src["data"]["mes_example"]),
            ("creator_notes", &src["data"]["creator_notes"]),
            ("alternate_greetings", &src["data"]["alternate_greetings"]),
            ("tags", &src["data"]["tags"]),
            ("creator", &src["data"]["creator"]),
            ("character_version", &src["data"]["character_version"]),
            ("extensions", &src["data"]["extensions"]),
            ("character_book", &src["data"]["character_book"]),
        ] {
            assert_eq!(meta[key], *want, "metadata_json.{key} must equal the ST fixture");
        }
        assert_eq!(meta["st_prompt_import"]["system_prompt"], src["data"]["system_prompt"]);
        assert_eq!(meta["st_prompt_import"]["post_history_instructions"], src["data"]["post_history_instructions"]);
        assert_eq!(meta["st_prompt_import"]["enabled"], serde_json::json!(false));
        assert_eq!(meta["st_import"]["source_sha256"], serde_json::json!(out.source_sha256));

        let pc = get_player_character(&conn, &out.character_id.unwrap()).unwrap().expect("pc row");
        assert_eq!(pc.campaign_id, "campaign-1");
        assert_eq!(pc.player_name, "Testera the Keeper");
        assert_eq!(pc.status, "draft");
        assert_eq!(pc.card_id.as_deref(), Some(out.card_id.as_str()));

        // No migration: user_version is exactly what the pre-import schema sets.
        let v: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, WORLD_DB_SCHEMA_VERSION);
    }

    #[test]
    fn identical_reimport_skips_without_writes() {
        let conn = in_memory_world_v1();
        let first = import_one(&conn, "1.0", "DESC-MAIN", "a");
        let second = import_one(&conn, "1.0", "DESC-MAIN", "b");
        assert_eq!(second.outcome, "skipped-unchanged");
        assert_eq!(second.card_id, first.card_id);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM world_cards WHERE source = 'st_import'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn same_version_changed_content_updates_and_preserves_kyma_fields() {
        let conn = in_memory_world_v1();
        let first = import_one(&conn, "1.0", "DESC-MAIN", "u1");
        // Kyma-side enrichment that a re-import must not erase.
        let meta_str: String = conn
            .query_row("SELECT metadata_json FROM world_cards WHERE id = ?1", rusqlite::params![&first.card_id], |r| r.get(0))
            .unwrap();
        let mut meta: serde_json::Value = serde_json::from_str(&meta_str).unwrap();
        meta.as_object_mut().unwrap().insert("kyma_custom".into(), serde_json::json!("survives"));
        conn.execute(
            "UPDATE world_cards SET content_learned = 'KEEP-ME', is_anchor = 1, metadata_json = ?2 WHERE id = ?1",
            rusqlite::params![&first.card_id, meta.to_string()],
        )
        .unwrap();

        let second = import_one(&conn, "1.0", "DESC-CHANGED", "u2");
        assert_eq!(second.outcome, "updated");
        assert_eq!(second.card_id, first.card_id);
        let card = get_world_card(&conn, &first.card_id).unwrap().unwrap();
        assert_eq!(card.content, "DESC-CHANGED\n\n## Personality\n\nPERS-MAIN");
        assert_eq!(card.content_learned.as_deref(), Some("KEEP-ME"));
        assert!(card.is_anchor);
        assert_eq!(card.status, "proposed");
        let meta: serde_json::Value = serde_json::from_str(card.metadata_json.as_deref().unwrap()).unwrap();
        assert_eq!(meta["kyma_custom"], serde_json::json!("survives"));
        assert_eq!(meta["first_mes"], serde_json::json!("FIRST-MES"));
        assert_eq!(meta["st_import"]["source_sha256"], serde_json::json!(second.source_sha256));
    }

    #[test]
    fn accepted_card_is_never_clobbered() {
        let conn = in_memory_world_v1();
        let first = import_one(&conn, "1.0", "DESC-MAIN", "p1");
        conn.execute("UPDATE world_cards SET status = 'accepted' WHERE id = ?1", rusqlite::params![&first.card_id]).unwrap();
        let second = import_one(&conn, "1.0", "DESC-EVIL", "p2");
        assert_eq!(second.outcome, "skipped-protected");
        let card = get_world_card(&conn, &first.card_id).unwrap().unwrap();
        assert!(card.content.starts_with("DESC-MAIN"));
        assert_eq!(card.status, "accepted");
    }

    #[test]
    fn different_version_creates_a_separate_row() {
        let conn = in_memory_world_v1();
        let first = import_one(&conn, "1.0", "DESC-MAIN", "v1");
        let second = import_one(&conn, "2.0", "DESC-MAIN", "v2");
        assert_eq!(second.outcome, "created");
        assert_ne!(second.card_id, first.card_id);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM world_cards WHERE source = 'st_import'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2);
    }

    #[test]
    fn st_import_skip_branches_report_missing_wrapper_detail() {
        let conn = in_memory_world_v1();
        let out = import_one(&conn, "1.0", "DESC-DET", "det");
        assert_eq!(out.outcome, "created");
        assert!(out.detail.is_none(), "created must not carry detail");
        let again = import_one(&conn, "1.0", "DESC-DET", "det2");
        assert_eq!(again.outcome, "skipped-unchanged");
        assert!(again.detail.is_none(), "wrapper present -> no detail");
        conn.execute(
            "DELETE FROM player_characters WHERE card_id = ?1",
            rusqlite::params![&out.card_id],
        )
        .unwrap();
        let skip = import_one(&conn, "1.0", "DESC-DET", "det3");
        assert_eq!(skip.outcome, "skipped-unchanged");
        assert_eq!(skip.character_id, None);
        assert_eq!(
            skip.detail.as_deref(),
            Some("no player_characters wrapper row for this card")
        );
        // Accepted + changed bytes: protected branch carries the same honest line.
        conn.execute(
            "UPDATE world_cards SET status = 'accepted' WHERE id = ?1",
            rusqlite::params![&out.card_id],
        )
        .unwrap();
        let prot = import_one(&conn, "1.0", "DESC-DET-CLOBBER", "det4");
        assert_eq!(prot.outcome, "skipped-protected");
        assert_eq!(
            prot.detail.as_deref(),
            Some("no player_characters wrapper row for this card")
        );
    }

    #[test]
    fn st_import_update_refreshes_every_wrapper_row() {
        let conn = in_memory_world_v1();
        let out = import_one(&conn, "1.0", "DESC-MULTI", "multi");
        assert_eq!(out.outcome, "created");
        let expected: String = conn
            .query_row(
                "SELECT player_name FROM player_characters WHERE id = ?1",
                rusqlite::params![&out.character_id],
                |r| r.get(0),
            )
            .unwrap();
        // A second wrapper row on the same card (clone of the first).
        let mut twin = get_player_character(&conn, out.character_id.as_ref().unwrap())
            .unwrap()
            .unwrap();
        twin.id = "pc-twin".to_string();
        insert_player_character(&conn, &twin).unwrap();
        // Stale both wrappers so a single-row fix would be visible.
        conn.execute(
            "UPDATE player_characters SET player_name = 'STALE-A' WHERE id = ?1",
            rusqlite::params![&out.character_id],
        )
        .unwrap();
        conn.execute(
            "UPDATE player_characters SET player_name = 'STALE-B' WHERE id = 'pc-twin'",
            rusqlite::params![],
        )
        .unwrap();
        // ST-side edit: same name+version, changed bytes -> new sha.
        let text = stcard::fixture_card_json("1.0", "DESC-MULTI-EDITED");
        let card = stcard::parse_st_card_json(&text).unwrap();
        let mapping = stcard::map_st_card(&card);
        let now = "2026-10-06T01:00:00Z".to_string();
        let (wc, pc) = stcard::build_rows(
            &card,
            &mapping,
            "campaign-1",
            "card-multi-u",
            "pc-multi-u",
            &now,
        );
        let up = upsert_st_character(&conn, &wc, &pc).unwrap();
        assert_eq!(up.outcome, "updated");
        assert_eq!(up.detail, None);
        assert_eq!(up.character_id, out.character_id, "reports the oldest wrapper");
        let names: Vec<String> = conn
            .prepare("SELECT player_name FROM player_characters WHERE card_id = ?1 ORDER BY id")
            .unwrap()
            .query_map(rusqlite::params![&out.card_id], |r| r.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(names.len(), 2, "both wrapper rows still present");
        assert!(
            names.iter().all(|n| *n == expected),
            "ALL wrappers renamed to {expected:?}, got {names:?}"
        );
    }
}
