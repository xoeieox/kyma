//! Saved model setups: named model endpoints the user keeps inside Kyma, and
//! the lane bindings that point Chat and Utility at one of them.
//!
//! Rules (CONNECT-AND-SAVED-SETUPS-SPEC, ruling 13 Oct):
//! - Base URLs and model ids are the user's data. They live in library.db in
//!   the app-support folder, never in source, tests or the shipped catalog.
//! - Keys never go in SQLite, never reach a log line and never reach the UI.
//!   They live in the OS credential store behind [`KeyStore`]. Reads carry
//!   only `key_hint` (the last four characters).
//! - No deletion. "Hide" stamps `hidden_at`. A hidden setup leaves every list,
//!   and a lane bound to it resolves as "From .env".
//!
//! Pure functions over a `Connection` and a `KeyStore`. Tauri commands live in
//! `commands/setups.rs`.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::play::MAX_TOKENS_RANGE;
use crate::library::LibraryState;
use crate::llm::config::{self, AuthScheme, Header, Lane, RESERVED_HEADER_NAMES, WireKind};
use crate::llm::{self, LlmConfig, LlmState, Provider};

/// library.db migration v5.
pub const SETUPS_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS model_setup (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    wire TEXT NOT NULL,
    base_url TEXT NOT NULL,
    model TEXT NOT NULL,
    max_tokens INTEGER,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    hidden_at TEXT,
    key_hint TEXT
);
CREATE TABLE IF NOT EXISTS lane_binding (
    lane TEXT PRIMARY KEY,
    setup_id TEXT
);
"#;

/// library.db migration v33 (provider-lanes d1 §4): auth generalization for
/// saved setups. `auth` is `'bearer'` | `'raw'`, and the column default makes
/// every pre-existing row behave exactly as before (§6). `headers` holds the
/// JSON array `[{name,value,secret}]` for non-secret headers; a secret header
/// stores `{"name":…,"value":null,"secret":true,"hint":"••••1a2b"}` - the
/// value lives only in the credential store, the hint rides the row so the
/// list view never reads the store (mirrors `key_hint`).
///
/// The v-number continues the old single history (its maximum was v32); since
/// split S8 new steps ride the same ladder as `legacy: 0` steps that only
/// move the owner's own `schema_version` count - `user_version` stays stamped
/// at 32 (`engine::schema`), so this step carries no `PRAGMA` line, exactly
/// like every other post-split step. Registered in `app::schema::SCHEMA`.
/// A step that can run again: each column is added only when
/// `PRAGMA table_info('model_setup')` says it is missing, so a library that
/// already carries the columns (an old cut replayed up, a re-run ladder)
/// passes without a duplicate-column error.
pub fn setups_schema_v33(conn: &Connection) -> Result<(), String> {
    for (col, def) in [("auth", "TEXT NOT NULL DEFAULT 'bearer'"), ("headers", "TEXT")] {
        let have: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_table_info('model_setup') WHERE name = ?1", params![col], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if have == 0 {
            conn.execute(&format!("ALTER TABLE model_setup ADD COLUMN {col} {def}"), [])
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// library.db migration v34 (G2, kyma-engine-borrowings-v0): the saved setup's
/// context window. `context_window INTEGER` is what the prompt budget is
/// measured against when the lane runs on this setup; `NULL` means "nothing
/// said", exactly as an empty env field does - the budget then assumes
/// [`config::DEFAULT_CONTEXT_WINDOW`] and labels it as assumed with its fix
/// path (owner ruling 3: labels and a hint, no alarms, no refusing to run).
///
/// The v-number continues the old single history (v33 was the maximum); since
/// split S8 the step rides the same ladder as `legacy: 0` steps that only move
/// the owner's own `schema_version` count - `user_version` stays stamped at 32
/// (`engine::schema`), so this step carries no `PRAGMA` line, exactly like
/// every other post-split step. Registered in `app::schema::SCHEMA`. A step
/// that can run again: the column is added only when
/// `PRAGMA table_info('model_setup')` says it is missing, so a library that
/// already carries the column (an old cut replayed up, a re-run ladder) passes
/// without a duplicate-column error - the v33 idempotent pattern, applied to
/// one column.
pub fn setups_schema_v34(conn: &Connection) -> Result<(), String> {
    let have: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('model_setup') WHERE name = ?1",
            params!["context_window"],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if have == 0 {
        conn.execute("ALTER TABLE model_setup ADD COLUMN context_window INTEGER", [])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Keychain service name. The account is `setup:<id>` (see [`key_account`]).
pub const KEYCHAIN_SERVICE: &str = "com.erhei.kyma";

pub fn key_account(setup_id: &str) -> String {
    format!("setup:{setup_id}")
}

/// A saved setup's secret header values live beside the API key under their
/// own account scheme (§4.3): `setup:<id>#hdr#<index>`, the index being the
/// header's position in the persisted `headers` array. The API-key account
/// `setup:<id>` is unchanged.
pub fn key_account_header(setup_id: &str, index: usize) -> String {
    format!("setup:{setup_id}#hdr#{index}")
}

// ───────────────────────── key store ─────────────────────────

/// Where a setup's API key lives. Implementations must never log or return a
/// key anywhere except to the caller that asked for it.
pub trait KeyStore: Send + Sync {
    /// `Ok(None)` when no key is saved for the setup.
    fn get(&self, setup_id: &str) -> Result<Option<String>, String>;
    fn set(&self, setup_id: &str, key: &str) -> Result<(), String>;
    /// Removing a key that is not there is not an error.
    fn clear(&self, setup_id: &str) -> Result<(), String>;

    /// Secret header values (§4.3) ride beside the key under the
    /// `setup:<id>#hdr#<index>` account scheme. The defaults delegate to the
    /// per-setup methods with the composed account, so a store that treats
    /// accounts opaquely (the in-memory test store) behaves as documented.
    fn get_header(&self, setup_id: &str, index: usize) -> Result<Option<String>, String> {
        self.get(&key_account_header(setup_id, index))
    }
    fn set_header(&self, setup_id: &str, index: usize, value: &str) -> Result<(), String> {
        self.set(&key_account_header(setup_id, index), value)
    }
    /// Clearing a header value that is not there is not an error.
    fn clear_header(&self, setup_id: &str, index: usize) -> Result<(), String> {
        self.clear(&key_account_header(setup_id, index))
    }
}

/// Managed Tauri state holding the store in use.
pub struct SetupKeys(pub Box<dyn KeyStore>);

/// The OS credential store: the macOS Keychain (keyring's default `v1`
/// feature, which includes the native Keychain store), or the Secret Service
/// on Linux. Errors from the store carry no key material.
pub struct Keychain;

fn keychain_entry(setup_id: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYCHAIN_SERVICE, &key_account(setup_id))
        .map_err(|e| format!("The credential store is not available: {e}"))
}

fn keychain_header_entry(setup_id: &str, index: usize) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYCHAIN_SERVICE, &key_account_header(setup_id, index))
        .map_err(|e| format!("The credential store is not available: {e}"))
}

impl KeyStore for Keychain {
    fn get(&self, setup_id: &str) -> Result<Option<String>, String> {
        match keychain_entry(setup_id)?.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("Could not read the saved key from the Keychain: {e}")),
        }
    }

    fn set(&self, setup_id: &str, key: &str) -> Result<(), String> {
        keychain_entry(setup_id)?
            .set_password(key)
            .map_err(|e| format!("Could not save the key to the Keychain: {e}"))
    }

    fn clear(&self, setup_id: &str) -> Result<(), String> {
        match keychain_entry(setup_id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Could not remove the key from the Keychain: {e}")),
        }
    }

    // The account scheme composes here, not through `get/set/clear`, so a
    // header value never gets double-prefixed into `setup:setup:…`.
    fn get_header(&self, setup_id: &str, index: usize) -> Result<Option<String>, String> {
        match keychain_header_entry(setup_id, index)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("Could not read a saved header value from the Keychain: {e}")),
        }
    }

    fn set_header(&self, setup_id: &str, index: usize, value: &str) -> Result<(), String> {
        keychain_header_entry(setup_id, index)
            .and_then(|e| e.set_password(value).map_err(|e| e.to_string()))
            .map_err(|e| format!("Could not save a header value to the Keychain: {e}"))
    }

    fn clear_header(&self, setup_id: &str, index: usize) -> Result<(), String> {
        match keychain_header_entry(setup_id, index)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Could not remove a header value from the Keychain: {e}")),
        }
    }
}

/// The last four characters, behind a mask: `••••1a2b`. A key of eight
/// characters or fewer shows only the mask, so a short key is never revealed
/// whole. `None` when no key is saved.
pub fn key_hint(key: Option<&str>) -> Option<String> {
    let key = key?.trim();
    if key.is_empty() {
        return None;
    }
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 8 {
        return Some("••••".to_string());
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    Some(format!("••••{tail}"))
}

// ───────────────────────── types ─────────────────────────

/// A saved setup as stored and as the UI reads it. It never carries the key.
/// `key_hint` is kept in the row, written whenever a key is set or cleared, so
/// listing never reads the credential store. The same holds for secret header
/// values (§4.3): the list carries their hint, never the value.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ModelSetup {
    pub id: String,
    pub name: String,
    pub wire: WireKind,
    pub base_url: String,
    pub model: String,
    /// Optional reply budget. Overrides the lane's own budget when set.
    pub max_tokens: Option<u32>,
    /// The served model's context window (G2, kyma-engine-borrowings-v0):
    /// what the prompt budget is measured against. `None` when the setup says
    /// nothing - the budget then assumes the default and labels it assumed.
    /// An allocation input only: nothing about a call's wire changes.
    pub context_window: Option<u32>,
    pub created_at: String,
    pub updated_at: String,
    pub hidden_at: Option<String>,
    /// "••••" plus the last four key characters, or null when no key is saved.
    pub key_hint: Option<String>,
    /// Advanced, per setup (`model_setup.options`, library.db v25).
    pub options: SetupOptions,
    /// How the OpenAI wire sends the key (provider-lanes d1 §4). Anthropic
    /// setups store bearer and ignore the field anyway (§6.1).
    pub auth: AuthScheme,
    /// Extra headers for the OpenAI wire, in order. Secret headers carry
    /// their hint in `value`, never the value itself (§4.4).
    pub headers: Vec<Header>,
}

/// A setup's advanced options, stored as JSON so later rounds add fields
/// without a migration (REASONING-LIFECYCLE r1 D2). Unknown fields are kept
/// out of the struct, not rejected.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetupOptions {
    /// Keep the model's reasoning with each reply. Off by default (D-124).
    pub keep_reasoning: bool,
}

/// What the UI writes. `api_key` is write-only: empty or absent on update
/// keeps the saved key. A `secret` header's `value` is write-only for exactly
/// the same reason (§4.4): blank on update keeps the stored value. Debug is
/// hand-written so the key and every secret value can never be printed.
#[derive(Clone, Deserialize)]
pub struct SetupInput {
    pub name: String,
    pub wire: WireKind,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// The context window the form writes (G2). Absent on an old payload,
    /// which means "nothing said" exactly as an empty field does.
    #[serde(default)]
    pub context_window: Option<u32>,
    #[serde(default)]
    pub api_key: Option<String>,
    /// Defaulted, so an old form payload stays byte-compatible: no `auth`
    /// means bearer, no `headers` means none (§6.2/§6.3).
    #[serde(default)]
    pub auth: AuthScheme,
    #[serde(default)]
    pub headers: Vec<HeaderInput>,
}

/// One header row as the form sends it.
#[derive(Clone, Deserialize)]
pub struct HeaderInput {
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub secret: bool,
}

impl std::fmt::Debug for HeaderInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let value = if self.secret { "<redacted>".to_string() } else { self.value.clone() };
        f.debug_struct("HeaderInput")
            .field("name", &self.name)
            .field("value", &value)
            .field("secret", &self.secret)
            .finish()
    }
}

impl std::fmt::Debug for SetupInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetupInput")
            .field("name", &self.name)
            .field("wire", &self.wire)
            .field("max_tokens", &self.max_tokens)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("auth", &self.auth)
            // HeaderInput's Debug redacts every secret:true value (§4.4).
            .field("headers", &self.headers)
            .finish()
    }
}

/// A header as the `model_setup.headers` JSON stores it (§4.2). Non-secret
/// rows keep the value; a secret row's `value` is null and its `hint`
/// ("••••"+last-4, via [`key_hint`]) rides the row so the list view never
/// reads the credential store (§4.3).
#[derive(Clone, Serialize, Deserialize)]
struct StoredHeader {
    name: String,
    value: Option<String>,
    #[serde(default)]
    secret: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
}

fn parse_stored_headers(json: Option<&str>) -> Vec<StoredHeader> {
    json.and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default()
}

/// The row's stored headers as the list/ModelSetup shape: a secret header
/// carries its hint in place of the value (§4.4).
fn display_headers(stored: &[StoredHeader]) -> Vec<Header> {
    stored
        .iter()
        .map(|h| Header {
            name: h.name.clone(),
            value: if h.secret { h.hint.clone().unwrap_or_default() } else { h.value.clone().unwrap_or_default() },
            secret: h.secret,
        })
        .collect()
}

fn stored_json(stored: &[StoredHeader]) -> Option<String> {
    if stored.is_empty() {
        return None;
    }
    serde_json::to_string(stored).ok()
}

// ───────────────────────── validation ─────────────────────────

struct Checked {
    name: String,
    wire: WireKind,
    base_url: String,
    model: String,
    max_tokens: Option<u32>,
    context_window: Option<u32>,
    auth: AuthScheme,
    headers: Vec<HeaderInput>,
}

/// Abuse clamp for the headers editor (§4.6): a setup carries at most this
/// many headers.
const MAX_HEADERS: usize = 16;

fn check(input: &SetupInput) -> Result<Checked, String> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err("Give the setup a name.".into());
    }
    let base_url = input.base_url.trim().trim_end_matches('/');
    let host_part = base_url
        .strip_prefix("https://")
        .or_else(|| base_url.strip_prefix("http://"))
        .unwrap_or("");
    if host_part.is_empty() {
        return Err("The base URL must start with http:// or https://.".into());
    }
    let model = input.model.trim();
    if model.is_empty() {
        return Err("Enter the model id.".into());
    }
    if let Some(n) = input.max_tokens {
        if !MAX_TOKENS_RANGE.contains(&n) {
            return Err(format!(
                "The reply budget must be between {} and {} tokens.",
                MAX_TOKENS_RANGE.start(),
                MAX_TOKENS_RANGE.end()
            ));
        }
    }
    // The context window (G2) passes through with no range check - it is an
    // allocation input, not a wire field - but zero or a negative value from a
    // hand-built payload would store as-is and later fail the u32::try_from in
    // row_setup silently back to None. The lenient env posture (typo-is-
    // nothing, config.rs) says a window that names no real window is the same
    // as nothing said: drop it to None instead of storing a value that reads
    // back as nothing.
    let context_window = input.context_window.filter(|n| *n > 0);
    // §6.1: the Anthropic wire never consults auth/headers and the form hides
    // them for that wire - normalize the row so it can never carry either.
    let (auth, headers) = match input.wire {
        WireKind::Anthropic => (AuthScheme::Bearer, Vec::new()),
        WireKind::Openai => (input.auth, input.headers.clone()),
    };
    if headers.len() > MAX_HEADERS {
        return Err(format!("A setup can carry at most {MAX_HEADERS} headers."));
    }
    for h in &headers {
        let name = h.name.trim();
        if name.is_empty() {
            return Err("Every header needs a name.".into());
        }
        let lower = name.to_ascii_lowercase();
        if RESERVED_HEADER_NAMES.contains(&lower.as_str()) {
            return Err(format!(
                "The {lower:?} header is set by Kyma itself and cannot be added as an extra header. \
                 Auth is chosen with the auth scheme, not a header."
            ));
        }
        reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| format!("{name:?} is not a valid header name."))?;
        if h.value.contains(['\n', '\r']) {
            return Err(format!("Header values cannot contain line breaks (header {name:?})."));
        }
    }
    // Keep the trimmed name on the way through, so the row stores what was checked.
    let headers = headers
        .into_iter()
        .map(|h| HeaderInput { name: h.name.trim().to_string(), value: h.value, secret: h.secret })
        .collect();
    Ok(Checked {
        name: name.to_string(),
        wire: input.wire,
        base_url: base_url.to_string(),
        model: model.to_string(),
        max_tokens: input.max_tokens,
        context_window,
        auth,
        headers,
    })
}

/// The key the input carries, if it is not blank.
fn new_key(input: &SetupInput) -> Option<String> {
    input.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()).map(str::to_string)
}

// ───────────────────────── rows ─────────────────────────

const COLS: &str = "id, name, wire, base_url, model, max_tokens, created_at, updated_at, hidden_at, key_hint, options, auth, headers, context_window";

fn db_err(e: rusqlite::Error) -> String {
    e.to_string()
}

fn wire_text(w: WireKind) -> &'static str {
    match w {
        WireKind::Openai => "openai",
        WireKind::Anthropic => "anthropic",
    }
}

fn auth_text(a: AuthScheme) -> &'static str {
    match a {
        AuthScheme::Bearer => "bearer",
        AuthScheme::Raw => "raw",
    }
}

/// Anything but `'raw'` reads back as bearer - the same lenient posture the
/// env lane keeps for a typo (§3.1).
fn auth_from_text(s: &str) -> AuthScheme {
    match s {
        "raw" => AuthScheme::Raw,
        _ => AuthScheme::Bearer,
    }
}

fn row_setup(row: &rusqlite::Row) -> rusqlite::Result<ModelSetup> {
    let wire_s: String = row.get(2)?;
    let wire = match wire_s.as_str() {
        "openai" => WireKind::Openai,
        "anthropic" => WireKind::Anthropic,
        other => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                2,
                rusqlite::types::Type::Text,
                format!("unknown wire {other:?}").into(),
            ))
        }
    };
    let max: Option<i64> = row.get(5)?;
    let auth_s: String = row.get(11)?;
    let headers_json: Option<String> = row.get(12)?;
    let window: Option<i64> = row.get(13)?;
    let stored = parse_stored_headers(headers_json.as_deref());
    Ok(ModelSetup {
        id: row.get(0)?,
        name: row.get(1)?,
        wire,
        base_url: row.get(3)?,
        model: row.get(4)?,
        max_tokens: max.and_then(|n| u32::try_from(n).ok()),
        context_window: window.and_then(|n| u32::try_from(n).ok()),
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
        hidden_at: row.get(8)?,
        key_hint: row.get(9)?,
        options: serde_json::from_str(&row.get::<_, String>(10)?).unwrap_or_default(),
        auth: auth_from_text(&auth_s),
        headers: display_headers(&stored),
    })
}

fn fetch_one(conn: &Connection, id: &str) -> Result<Option<ModelSetup>, String> {
    conn.query_row(&format!("SELECT {COLS} FROM model_setup WHERE id = ?1"), params![id], row_setup)
        .optional()
        .map_err(db_err)
}

/// The setup, if it exists and is not hidden.
pub fn visible(conn: &Connection, id: &str) -> Result<ModelSetup, String> {
    match fetch_one(conn, id)? {
        Some(s) if s.hidden_at.is_none() => Ok(s),
        Some(_) => Err("That setup has been hidden.".into()),
        None => Err("No such setup.".into()),
    }
}

// ───────────────────────── setups ─────────────────────────

/// Visible setups only, oldest first.
pub fn list(conn: &Connection) -> Result<Vec<ModelSetup>, String> {
    let mut stmt = conn
        .prepare(&format!("SELECT {COLS} FROM model_setup WHERE hidden_at IS NULL ORDER BY created_at, id"))
        .map_err(db_err)?;
    let rows = stmt.query_map([], row_setup).map_err(db_err)?;
    rows.collect::<rusqlite::Result<Vec<_>>>().map_err(db_err)
}

/// One setup by id, hidden or not (a hidden one says so in `hidden_at`).
#[cfg(test)]
pub fn get(conn: &Connection, id: &str) -> Result<Option<ModelSetup>, String> {
    fetch_one(conn, id)
}

/// Save a new setup. The key, if given, goes to the key store; only its hint
/// goes in the row. Secret header values follow the same order (§4.5): store
/// first, row after.
pub fn create(conn: &Connection, keys: &dyn KeyStore, input: &SetupInput) -> Result<ModelSetup, String> {
    let c = check(input)?;
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let new = new_key(input);
    let hint = key_hint(new.as_deref());
    if let Some(key) = &new {
        keys.set(&id, key)?;
    }
    let stored = store_headers(keys, &id, &c.headers, &[])?;
    let headers_json = stored_json(&stored);
    conn.execute(
        "INSERT INTO model_setup (id, name, wire, base_url, model, max_tokens, created_at, updated_at, hidden_at, key_hint, auth, headers, context_window)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, NULL, ?8, ?9, ?10, ?11)",
        params![
            id,
            c.name,
            wire_text(c.wire),
            c.base_url,
            c.model,
            c.max_tokens.map(i64::from),
            now,
            hint,
            auth_text(c.auth),
            headers_json,
            c.context_window.map(i64::from)
        ],
    )
    .map_err(db_err)?;
    log::info!("[setups] created {id}");
    fetch_one(conn, &id)?.ok_or_else(|| "The setup was not found after saving.".to_string())
}

/// Rewrite a setup's header rows and their credential-store accounts in one
/// pass (§4.3). A secret header whose form value is blank keeps the stored
/// value when the same slot held a secret header of the same name before -
/// the exact `COALESCE` semantics of the API key, with the old hint carried
/// over and the account left alone. Accounts for indices beyond the new
/// length are cleared, so a removed or edited-away header leaves no ghosts.
fn store_headers(
    keys: &dyn KeyStore,
    id: &str,
    headers: &[HeaderInput],
    old: &[StoredHeader],
) -> Result<Vec<StoredHeader>, String> {
    let mut stored = Vec::with_capacity(headers.len());
    for (i, h) in headers.iter().enumerate() {
        if h.secret {
            let value = h.value.trim();
            if value.is_empty() {
                // Blank keeps the saved value: hint inherited from the old row
                // of the same name at this index, account untouched.
                let keep = old.get(i).filter(|o| o.secret && o.name.eq_ignore_ascii_case(&h.name));
                stored.push(StoredHeader {
                    name: h.name.clone(),
                    value: None,
                    secret: true,
                    hint: keep.and_then(|o| o.hint.clone()),
                });
            } else {
                keys.set_header(id, i, value)?;
                stored.push(StoredHeader { name: h.name.clone(), value: None, secret: true, hint: key_hint(Some(value)) });
            }
        } else {
            stored.push(StoredHeader { name: h.name.clone(), value: Some(h.value.clone()), secret: false, hint: None });
        }
    }
    for j in headers.len()..old.len() {
        keys.clear_header(id, j)?;
    }
    Ok(stored)
}

/// The row's current stored headers, read before an update rewrites them.
fn old_stored(conn: &Connection, id: &str) -> Result<Vec<StoredHeader>, String> {
    conn.query_row("SELECT headers FROM model_setup WHERE id = ?1", params![id], |r| r.get::<_, Option<String>>(0))
        .optional()
        .map_err(db_err)
        // query_row already yields Option<String> (NULL ⇒ None); .optional() adds
        // the no-rows layer, so flatten collapses the two before as_deref.
        .map(|r| parse_stored_headers(r.flatten().as_deref()))
}

/// Change a visible setup. An empty or absent `api_key` keeps the saved key
/// and its hint; a new key replaces both. Secret headers keep the same
/// blank-means-unchanged semantics (§4.3); the header accounts are rewritten
/// in one pass, store first, row after.
pub fn update(conn: &Connection, keys: &dyn KeyStore, id: &str, input: &SetupInput) -> Result<ModelSetup, String> {
    visible(conn, id)?;
    let c = check(input)?;
    let now = chrono::Utc::now().to_rfc3339();
    let new = new_key(input);
    let hint = key_hint(new.as_deref());
    if let Some(key) = &new {
        keys.set(id, key)?;
    }
    let old = old_stored(conn, id)?;
    let stored = store_headers(keys, id, &c.headers, &old)?;
    let headers_json = stored_json(&stored);
    conn.execute(
        "UPDATE model_setup
         SET name = ?2, wire = ?3, base_url = ?4, model = ?5, max_tokens = ?6, updated_at = ?7,
             key_hint = COALESCE(?8, key_hint),
             auth = ?9, headers = ?10, context_window = ?11
         WHERE id = ?1 AND hidden_at IS NULL",
        params![id, c.name, wire_text(c.wire), c.base_url, c.model, c.max_tokens.map(i64::from), now, hint, auth_text(c.auth), headers_json, c.context_window.map(i64::from)],
    )
    .map_err(db_err)?;
    log::info!("[setups] updated {id}");
    fetch_one(conn, id)?.ok_or_else(|| "The setup was not found after saving.".to_string())
}

/// Hide a setup. The row and its key stay; only `hidden_at` is set.
/// Hiding twice keeps the first time.
pub fn hide(conn: &Connection, id: &str) -> Result<(), String> {
    let now = chrono::Utc::now().to_rfc3339();
    let n = conn
        .execute("UPDATE model_setup SET hidden_at = COALESCE(hidden_at, ?2) WHERE id = ?1", params![id, now])
        .map_err(db_err)?;
    if n == 0 {
        return Err("No such setup.".into());
    }
    log::info!("[setups] hidden {id}");
    Ok(())
}

/// Remove a setup's saved key. The setup itself stays; its row is never deleted.
pub fn clear_key(conn: &Connection, keys: &dyn KeyStore, id: &str) -> Result<(), String> {
    visible(conn, id)?;
    keys.clear(id)?;
    conn.execute("UPDATE model_setup SET key_hint = NULL WHERE id = ?1", params![id]).map_err(db_err)?;
    log::info!("[setups] key cleared {id}");
    Ok(())
}

// ───────────────────────── lane bindings ─────────────────────────

/// Point a lane at a visible setup, or back at .env (`None`).
pub fn bind_lane(conn: &Connection, lane: Lane, setup_id: Option<&str>) -> Result<(), String> {
    if let Some(id) = setup_id {
        visible(conn, id)?;
    }
    conn.execute(
        "INSERT INTO lane_binding (lane, setup_id) VALUES (?1, ?2)
         ON CONFLICT(lane) DO UPDATE SET setup_id = excluded.setup_id",
        params![lane.key(), setup_id],
    )
    .map_err(db_err)?;
    log::info!("[setups] lane {} bound to {}", lane.key(), setup_id.unwrap_or("env"));
    Ok(())
}

/// The setup a lane is bound to. `None` when the lane is on .env, or when the
/// setup it names has been hidden (the lane then falls back to .env).
pub fn binding(conn: &Connection, lane: Lane) -> Result<Option<ModelSetup>, String> {
    conn.query_row(
        "SELECT m.id, m.name, m.wire, m.base_url, m.model, m.max_tokens, m.created_at, m.updated_at, m.hidden_at, m.key_hint, m.options, m.auth, m.headers, m.context_window
         FROM lane_binding b JOIN model_setup m ON m.id = b.setup_id
         WHERE b.lane = ?1 AND m.hidden_at IS NULL",
        params![lane.key()],
        row_setup,
    )
    .optional()
    .map_err(db_err)
}

// ───────────────────────── lane resolution ─────────────────────────

/// A lane's config from a saved setup. Timeouts still come from env, as for
/// every lane. Anthropic setups force bearer and ignore headers (§6.1); on
/// the OpenAI wire, secret header values are materialized from the credential
/// store here and only here - one store read per secret header that has a
/// hint, following the [`stored_key`] guard philosophy (no hint ⇒ no read).
/// A failing store read is an error, never a silently-empty header (the same
/// "no silent keyless lane" doctrine as [`stored_key`]).
pub fn config_for_setup(
    env: &dyn Fn(&str) -> Option<String>,
    keys: &dyn KeyStore,
    setup: &ModelSetup,
    api_key: String,
) -> Result<LlmConfig, String> {
    let (connect_timeout_secs, request_timeout_secs) = llm::timeouts_from_env(env);
    let anthropic = setup.wire == WireKind::Anthropic;
    let mut extra_headers = Vec::new();
    if !anthropic {
        for (i, h) in setup.headers.iter().enumerate() {
            if h.secret {
                // The row carries the hint in `value`; no hint ⇒ never read
                // the store (§4.7), exactly as a keyless setup never reads it.
                let value = if h.value.is_empty() {
                    String::new()
                } else {
                    keys.get_header(&setup.id, i)?.unwrap_or_default()
                };
                extra_headers.push(Header { name: h.name.clone(), value, secret: true });
            } else {
                extra_headers.push(h.clone());
            }
        }
    }
    Ok(LlmConfig {
        api_key,
        model: setup.model.clone(),
        max_tokens: setup.max_tokens.unwrap_or(config::DEFAULT_MAX_TOKENS),
        // The saved setup's own window (G2), if it names one: the prompt
        // budget measures against it and calls it `config`, not `assumed`.
        context_window: setup.context_window,
        provider: match setup.wire {
            WireKind::Openai => Provider::OpenaiCompatible,
            WireKind::Anthropic => Provider::Anthropic,
        },
        base_url: setup.base_url.trim_end_matches('/').to_string(),
        connect_timeout_secs,
        request_timeout_secs,
        setup_id: Some(setup.id.clone()),
        setup_name: Some(setup.name.clone()),
        keep_reasoning: setup.options.keep_reasoning,
        thinking_off: false,
        // check() normalizes Anthropic rows to bearer-with-no-headers; this
        // is the second belt (§6.1: the Anthropic wire never consults them).
        auth: if anthropic { AuthScheme::Bearer } else { setup.auth },
        extra_headers,
    })
}

/// The config a Test of the form's contents runs on. Nothing is written: no row,
/// no key. The key is the form's own key when it has one. Otherwise, with an
/// `id`, it is that setup's saved key, the only credential-store read this
/// makes (besides the blank-secret header reads that mirror it, §4.7). The
/// input is validated the same way create and update validate it.
pub fn config_for_try(
    env: &dyn Fn(&str) -> Option<String>,
    keys: &dyn KeyStore,
    input: &SetupInput,
    id: Option<&str>,
) -> Result<LlmConfig, String> {
    let c = check(input)?;
    let key = match new_key(input) {
        Some(k) => k,
        None => match id {
            Some(id) => keys.get(id)?.unwrap_or_default(),
            None => String::new(),
        },
    };
    // Shaped as a saved setup so the config matches what a saved test gets.
    // The id is empty for a setup that is not saved yet. Headers are built
    // from the form's in-memory values: a blank secret takes the saved value,
    // exactly as the key does today.
    let setup = ModelSetup {
        id: id.unwrap_or_default().to_string(),
        name: c.name,
        wire: c.wire,
        base_url: c.base_url,
        model: c.model,
        max_tokens: c.max_tokens,
        context_window: c.context_window,
        created_at: String::new(),
        updated_at: String::new(),
        hidden_at: None,
        key_hint: None,
        options: SetupOptions::default(),
        auth: c.auth,
        headers: Vec::new(),
    };
    let mut cfg = config_for_setup(env, keys, &setup, key)?;
    if setup.wire == WireKind::Openai {
        let mut extra_headers = Vec::with_capacity(c.headers.len());
        for (i, h) in c.headers.iter().enumerate() {
            let value = if h.secret && h.value.trim().is_empty() {
                match id {
                    Some(id) => keys.get_header(id, i)?.unwrap_or_default(),
                    None => String::new(),
                }
            } else {
                h.value.clone()
            };
            extra_headers.push(Header { name: h.name.clone(), value, secret: h.secret });
        }
        cfg.extra_headers = extra_headers;
        cfg.auth = c.auth;
    }
    cfg.setup_id = id.map(str::to_string);
    Ok(cfg)
}

/// A setup's key from the store. A setup with no key saved (no hint) never
/// touches the store, so keyless local servers work even where no credential
/// store is available, and macOS isn't asked for a Keychain read it doesn't need.
pub fn stored_key(keys: &dyn KeyStore, s: &ModelSetup) -> Result<String, String> {
    if s.key_hint.is_none() {
        return Ok(String::new());
    }
    Ok(keys.get(&s.id)?.unwrap_or_default())
}

/// The (chat, utility) configs the lanes should run on now. A lane bound to
/// a visible setup uses that setup and its key. Otherwise it resolves from
/// env exactly as before. Utility with no binding and no env config borrows
/// Chat's setup, if Chat has one.
pub fn resolve_lanes(
    conn: &Connection,
    keys: &dyn KeyStore,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<(Option<LlmConfig>, Option<LlmConfig>), String> {
    let chat_setup = binding(conn, Lane::Chat)?;
    let utility_setup = binding(conn, Lane::Utility)?;
    let from_setup = |s: &ModelSetup| -> Result<LlmConfig, String> {
        config_for_setup(env, keys, s, stored_key(keys, s)?)
    };
    let chat = match &chat_setup {
        Some(s) => Some(from_setup(s)?),
        None => llm::lane_config(env, Lane::Chat),
    };
    let utility = match (&utility_setup, llm::lane_config(env, Lane::Utility)) {
        (Some(s), _) => Some(from_setup(s)?),
        (None, None) => match &chat_setup {
            Some(s) => Some(from_setup(s)?),
            None => None,
        },
        (None, env_cfg) => env_cfg,
    };
    Ok((chat, utility))
}

/// Rebuild `LlmState.config` and `LlmState.utility` from the bindings (or env).
/// Called at startup and after every bind, update, hide or key change, so the
/// lanes follow without a restart. Nothing is written if resolution fails.
pub fn apply_lanes(lib: &LibraryState, llm: &LlmState, keys: &dyn KeyStore) -> Result<(), String> {
    let env = |k: &str| std::env::var(k).ok();
    let (chat, utility) = {
        let conn = lib.db.lock().map_err(|e| e.to_string())?;
        resolve_lanes(&conn, keys, &env)?
    };
    *llm.config.lock().map_err(|e| e.to_string())? = chat;
    *llm.utility.lock().map_err(|e| e.to_string())? = utility;
    Ok(())
}

// ───────────────────────── tests ─────────────────────────

/// In-memory key store for tests. Nothing here touches the OS.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryKeys(pub std::sync::Mutex<std::collections::HashMap<String, String>>);

#[cfg(test)]
impl KeyStore for MemoryKeys {
    fn get(&self, setup_id: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().map_err(|e| e.to_string())?.get(setup_id).cloned())
    }
    fn set(&self, setup_id: &str, key: &str) -> Result<(), String> {
        self.0.lock().map_err(|e| e.to_string())?.insert(setup_id.to_string(), key.to_string());
        Ok(())
    }
    fn clear(&self, setup_id: &str) -> Result<(), String> {
        self.0.lock().map_err(|e| e.to_string())?.remove(setup_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const KEY: &str = "sk-fixture-key-do-not-store-9876";

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        conn
    }

    fn input(name: &str) -> SetupInput {
        SetupInput {
            name: name.into(),
            wire: WireKind::Openai,
            base_url: "http://lane.test/v1".into(),
            model: "persona-model".into(),
            max_tokens: None,
            context_window: None,
            api_key: None,
            auth: AuthScheme::Bearer,
            headers: Vec::new(),
        }
    }

    fn with_key(name: &str, key: &str) -> SetupInput {
        SetupInput { api_key: Some(key.into()), ..input(name) }
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |k: &str| map.get(k).cloned()
    }

    /// Every cell of every table, as text. Used to prove a secret is absent.
    fn dump_all(conn: &Connection) -> String {
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let mut out = String::new();
        for t in tables {
            let mut stmt = conn.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
            let n = stmt.column_count();
            let rows = stmt
                .query_map([], |row| {
                    let mut cells = Vec::new();
                    for i in 0..n {
                        let v: rusqlite::types::Value = row.get(i)?;
                        cells.push(format!("{v:?}"));
                    }
                    Ok(cells.join("|"))
                })
                .unwrap();
            for r in rows {
                out.push_str(&r.unwrap());
                out.push('\n');
            }
        }
        out
    }

    fn row_count(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM model_setup", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn migration_v5_creates_both_tables() {
        let conn = db();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert!(v >= 5, "v5 or later (Create's v6 sits on top)");
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM lane_binding", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM model_setup WHERE hidden_at IS NULL", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn create_list_get_update_roundtrip() {
        let conn = db();
        let keys = MemoryKeys::default();
        let a = create(&conn, &keys, &input("First")).unwrap();
        let b = create(&conn, &keys, &SetupInput { max_tokens: Some(2048), ..input("Second") }).unwrap();
        let names: Vec<String> = list(&conn).unwrap().into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["First", "Second"]);
        assert_eq!(get(&conn, &b.id).unwrap().unwrap().max_tokens, Some(2048));
        assert_eq!(get(&conn, "missing").unwrap(), None);

        let u = update(&conn, &keys, &a.id, &SetupInput { name: " Renamed ".into(), model: "other-model".into(), ..input("x") }).unwrap();
        assert_eq!(u.name, "Renamed");
        assert_eq!(u.model, "other-model");
        assert_eq!(u.created_at, a.created_at);
        assert_eq!(get(&conn, &a.id).unwrap().unwrap().name, "Renamed");
    }

    #[test]
    fn validation_rejects_bad_fields() {
        let conn = db();
        let keys = MemoryKeys::default();
        let bad = [
            SetupInput { name: "   ".into(), ..input("x") },
            SetupInput { base_url: "lane.test/v1".into(), ..input("x") },
            SetupInput { base_url: "ftp://lane.test".into(), ..input("x") },
            SetupInput { base_url: "https://".into(), ..input("x") },
            SetupInput { model: " ".into(), ..input("x") },
            SetupInput { max_tokens: Some(127), ..input("x") },
            SetupInput { max_tokens: Some(32_769), ..input("x") },
        ];
        for b in &bad {
            assert!(create(&conn, &keys, b).is_err(), "should reject {b:?}");
        }
        assert_eq!(row_count(&conn), 0, "rejected input writes nothing");
        assert!(create(&conn, &keys, &SetupInput { max_tokens: Some(128), ..input("lo") }).is_ok());
        assert!(create(&conn, &keys, &SetupInput { max_tokens: Some(32_768), ..input("hi") }).is_ok());
    }

    #[test]
    fn wire_accepts_only_openai_and_anthropic() {
        assert!(serde_json::from_str::<SetupInput>(
            r#"{"name":"a","wire":"openai","base_url":"http://lane.test/v1","model":"m"}"#
        )
        .is_ok());
        assert!(serde_json::from_str::<SetupInput>(
            r#"{"name":"a","wire":"anthropic","base_url":"http://lane.test/v1","model":"m"}"#
        )
        .is_ok());
        assert!(serde_json::from_str::<SetupInput>(
            r#"{"name":"a","wire":"gemini","base_url":"http://lane.test/v1","model":"m"}"#
        )
        .is_err());
    }

    #[test]
    fn hide_never_deletes_rows() {
        let conn = db();
        let keys = MemoryKeys::default();
        let a = create(&conn, &keys, &input("Keep")).unwrap();
        let b = create(&conn, &keys, &input("Hide me")).unwrap();
        assert_eq!(row_count(&conn), 2);

        hide(&conn, &b.id).unwrap();
        assert_eq!(row_count(&conn), 2, "hide must not remove the row");
        let hidden = get(&conn, &b.id).unwrap().unwrap();
        assert!(hidden.hidden_at.is_some());
        let names: Vec<String> = list(&conn).unwrap().into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["Keep"]);

        let first_hidden_at = hidden.hidden_at.clone();
        hide(&conn, &b.id).unwrap();
        assert_eq!(get(&conn, &b.id).unwrap().unwrap().hidden_at, first_hidden_at);
        assert_eq!(row_count(&conn), 2);

        assert!(update(&conn, &keys, &b.id, &input("nope")).is_err(), "hidden setups cannot be edited");
        assert!(bind_lane(&conn, Lane::Chat, Some(&b.id)).is_err(), "hidden setups cannot be bound");
        assert!(hide(&conn, "missing").is_err());
        assert_eq!(get(&conn, &a.id).unwrap().unwrap().hidden_at, None);
    }

    #[test]
    fn options_default_off_and_turn_into_the_config() {
        let conn = db();
        let keys = MemoryKeys::default();
        let s = create(&conn, &keys, &input("Box")).unwrap();
        assert!(!s.options.keep_reasoning);
        conn.execute("UPDATE model_setup SET options = '{\"keep_reasoning\":true,\"later\":1}' WHERE id = ?1", params![s.id]).unwrap();
        let s = visible(&conn, &s.id).unwrap();
        assert!(s.options.keep_reasoning);
        assert!(config_for_setup(&|_| None, &keys, &s, String::new()).unwrap().keep_reasoning);
    }

    #[test]
    fn binding_follows_the_setup_and_hiding_falls_back() {
        let conn = db();
        let keys = MemoryKeys::default();
        let s = create(&conn, &keys, &input("Bound")).unwrap();
        assert!(binding(&conn, Lane::Chat).unwrap().is_none());

        bind_lane(&conn, Lane::Chat, Some(&s.id)).unwrap();
        assert_eq!(binding(&conn, Lane::Chat).unwrap().unwrap().id, s.id);
        assert!(binding(&conn, Lane::Utility).unwrap().is_none(), "lanes bind independently");

        bind_lane(&conn, Lane::Chat, None).unwrap();
        assert!(binding(&conn, Lane::Chat).unwrap().is_none());

        bind_lane(&conn, Lane::Chat, Some(&s.id)).unwrap();
        hide(&conn, &s.id).unwrap();
        assert!(binding(&conn, Lane::Chat).unwrap().is_none(), "a hidden setup no longer binds");
        assert!(bind_lane(&conn, Lane::Chat, Some("missing")).is_err());
    }

    #[test]
    fn hidden_bound_lane_falls_back_to_env() {
        let conn = db();
        let keys = MemoryKeys::default();
        let e = env(&[("KYMA_LLM_CHAT_BASE_URL", "http://env.test/v1"), ("KYMA_LLM_CHAT_MODEL", "env-model")]);
        let s = create(&conn, &keys, &with_key("Saved", KEY)).unwrap();
        bind_lane(&conn, Lane::Chat, Some(&s.id)).unwrap();

        let (chat, _) = resolve_lanes(&conn, &keys, &e).unwrap();
        let chat = chat.unwrap();
        assert_eq!(chat.base_url, "http://lane.test/v1");
        assert_eq!(chat.setup_name.as_deref(), Some("Saved"));

        hide(&conn, &s.id).unwrap();
        let (chat, _) = resolve_lanes(&conn, &keys, &e).unwrap();
        let chat = chat.unwrap();
        assert_eq!(chat.base_url, "http://env.test/v1");
        assert_eq!(chat.model, "env-model");
        assert_eq!(chat.api_key, "");
        assert_eq!(chat.setup_id, None);
    }

    #[test]
    fn bound_lane_takes_setup_url_model_and_key() {
        let conn = db();
        let keys = MemoryKeys::default();
        let s = create(
            &conn,
            &keys,
            &SetupInput { wire: WireKind::Anthropic, max_tokens: Some(1500), ..with_key("Claude-ish", KEY) },
        )
        .unwrap();
        bind_lane(&conn, Lane::Utility, Some(&s.id)).unwrap();
        let (chat, utility) = resolve_lanes(&conn, &keys, &env(&[("KYMA_LLM_CHAT_BASE_URL", "http://env.test/v1")])).unwrap();
        assert_eq!(chat.unwrap().base_url, "http://env.test/v1", "Chat stays on env");
        let u = utility.unwrap();
        assert_eq!(u.provider, Provider::Anthropic);
        assert_eq!(u.api_key, KEY);
        assert_eq!(u.max_tokens, 1500);
        assert_eq!(u.setup_id.as_deref(), Some(s.id.as_str()));
    }

    #[test]
    fn unbound_lanes_resolve_from_env_as_before() {
        let conn = db();
        let keys = MemoryKeys::default();
        let e = env(&[
            ("KYMA_LLM_CHAT_BASE_URL", "http://env.test/v1"),
            ("KYMA_LLM_CHAT_MODEL", "env-model"),
            ("KYMA_LLM_UTILITY_BASE_URL", "http://util.test/v1"),
        ]);
        let (chat, utility) = resolve_lanes(&conn, &keys, &e).unwrap();
        let chat_env = llm::lane_config(&e, Lane::Chat).unwrap();
        let chat = chat.unwrap();
        assert_eq!((chat.base_url.as_str(), chat.model.as_str()), (chat_env.base_url.as_str(), "env-model"));
        assert_eq!(utility.unwrap().base_url, "http://util.test/v1");
        let (none_chat, none_util) = resolve_lanes(&conn, &keys, &no_env).unwrap();
        assert!(none_chat.is_none() && none_util.is_none());
    }

    #[test]
    fn utility_borrows_chat_setup_only_when_it_has_nothing_else() {
        let conn = db();
        let keys = MemoryKeys::default();
        let s = create(&conn, &keys, &with_key("Only one", KEY)).unwrap();
        bind_lane(&conn, Lane::Chat, Some(&s.id)).unwrap();

        let (_, utility) = resolve_lanes(&conn, &keys, &no_env).unwrap();
        let u = utility.unwrap();
        assert_eq!(u.setup_id.as_deref(), Some(s.id.as_str()));
        assert_eq!(u.api_key, KEY);

        let e = env(&[("KYMA_LLM_UTILITY_BASE_URL", "http://util.test/v1")]);
        let (_, utility) = resolve_lanes(&conn, &keys, &e).unwrap();
        assert_eq!(utility.unwrap().base_url, "http://util.test/v1", "env utility beats the borrow");
    }

    #[test]
    fn key_never_reaches_the_database() {
        let conn = db();
        let keys = MemoryKeys::default();
        let s = create(&conn, &keys, &with_key("Secret", KEY)).unwrap();
        bind_lane(&conn, Lane::Chat, Some(&s.id)).unwrap();
        update(&conn, &keys, &s.id, &with_key("Secret", "sk-second-fixture-key-5555")).unwrap();
        assert!(!dump_all(&conn).contains("fixture-key"), "no key text in any table");
        assert!(dump_all(&conn).contains("Secret"), "the dump itself does contain data");
        assert_eq!(keys.get(&s.id).unwrap().as_deref(), Some("sk-second-fixture-key-5555"));
    }

    #[test]
    fn key_hint_masks_all_but_four_characters() {
        assert_eq!(key_hint(None), None);
        assert_eq!(key_hint(Some("   ")), None);
        assert_eq!(key_hint(Some("abc")), Some("••••".to_string()));
        assert_eq!(key_hint(Some("12345678")), Some("••••".to_string()));
        assert_eq!(key_hint(Some("sk-fixture-key-9876")), Some("••••9876".to_string()));
        assert_eq!(key_hint(Some("  sk-fixture-key-1a2b  ")), Some("••••1a2b".to_string()));
    }

    #[test]
    fn listing_reads_the_hint_from_the_row_and_never_the_key() {
        let conn = db();
        let keys = MemoryKeys::default();
        create(&conn, &keys, &with_key("Viewed", KEY)).unwrap();
        create(&conn, &keys, &input("No key")).unwrap();
        let rows = list(&conn).unwrap();
        assert_eq!(rows[0].key_hint.as_deref(), Some("••••9876"));
        assert_eq!(rows[1].key_hint, None);
        let json = serde_json::to_string(&rows).unwrap();
        assert!(!json.contains("fixture-key"));
        assert!(!json.contains("api_key"));
        assert!(json.contains("key_hint"));
    }

    /// Stands in for a credential store that must not be read while listing:
    /// `get` panics, so any read during a list fails the test. Writes succeed.
    struct ExplodingReads;
    impl KeyStore for ExplodingReads {
        fn get(&self, _: &str) -> Result<Option<String>, String> {
            panic!("listing must not read the credential store")
        }
        fn set(&self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn clear(&self, _: &str) -> Result<(), String> {
            Err("clear is not used in this test".into())
        }
    }

    #[test]
    fn a_keyless_bound_setup_never_reads_the_store() {
        let conn = db();
        let keys = ExplodingReads;
        let s = create(&conn, &keys, &input("Local")).unwrap();
        bind_lane(&conn, Lane::Chat, Some(&s.id)).unwrap();
        let (chat, _) = resolve_lanes(&conn, &keys, &env(&[])).unwrap();
        let chat = chat.unwrap();
        assert_eq!(chat.setup_name.as_deref(), Some("Local"));
        assert_eq!(chat.api_key, "");
    }

    #[test]
    fn listing_works_when_the_key_store_cannot_be_read() {
        let conn = db();
        let keys = ExplodingReads;
        let keyed = create(&conn, &keys, &with_key("Keyed", KEY)).unwrap();
        create(&conn, &keys, &input("Keyless")).unwrap();
        update(&conn, &keys, &keyed.id, &input("Keyed renamed")).unwrap();
        let rows = list(&conn).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Keyed renamed");
        assert_eq!(rows[0].key_hint.as_deref(), Some("••••9876"), "update without a key keeps the hint");
        assert_eq!(rows[1].key_hint, None);
        assert_eq!(get(&conn, &keyed.id).unwrap().unwrap().key_hint.as_deref(), Some("••••9876"));
    }

    #[test]
    fn update_without_key_keeps_the_saved_key() {
        let conn = db();
        let keys = MemoryKeys::default();
        let s = create(&conn, &keys, &with_key("Keep key", KEY)).unwrap();
        update(&conn, &keys, &s.id, &input("Keep key")).unwrap();
        assert_eq!(keys.get(&s.id).unwrap().as_deref(), Some(KEY));
        update(&conn, &keys, &s.id, &with_key("Keep key", "   ")).unwrap();
        assert_eq!(keys.get(&s.id).unwrap().as_deref(), Some(KEY), "a blank key field is not a new key");
        update(&conn, &keys, &s.id, &with_key("Keep key", "sk-replacement-7777")).unwrap();
        assert_eq!(keys.get(&s.id).unwrap().as_deref(), Some("sk-replacement-7777"));
    }

    #[test]
    fn clear_key_keeps_the_row() {
        let conn = db();
        let keys = MemoryKeys::default();
        let s = create(&conn, &keys, &with_key("Clear me", KEY)).unwrap();
        clear_key(&conn, &keys, &s.id).unwrap();
        assert_eq!(keys.get(&s.id).unwrap(), None);
        assert_eq!(row_count(&conn), 1);
        assert_eq!(list(&conn).unwrap()[0].key_hint, None, "clearing the key clears the hint");
        assert!(clear_key(&conn, &keys, "missing").is_err());
    }

    #[test]
    fn failing_key_store_surfaces_as_an_error() {
        struct Locked;
        impl KeyStore for Locked {
            fn get(&self, _: &str) -> Result<Option<String>, String> {
                Err("locked".into())
            }
            fn set(&self, _: &str, _: &str) -> Result<(), String> {
                Err("locked".into())
            }
            fn clear(&self, _: &str) -> Result<(), String> {
                Err("locked".into())
            }
        }
        let conn = db();
        // A setup with a saved key, so the lane has to read it.
        let s = create(&conn, &MemoryKeys::default(), &with_key("Locked", KEY)).unwrap();
        bind_lane(&conn, Lane::Chat, Some(&s.id)).unwrap();
        assert!(resolve_lanes(&conn, &Locked, &no_env).is_err(), "no silent keyless lane");
        assert!(list(&conn).is_ok(), "listing does not need the key store");
    }

    #[test]
    fn try_config_writes_no_rows_and_no_keys() {
        let conn = db();
        let keys = MemoryKeys::default();
        let saved = create(&conn, &keys, &with_key("Saved", KEY)).unwrap();
        let rows_before = row_count(&conn);
        let dump_before = dump_all(&conn);
        let keys_before = keys.0.lock().unwrap().clone();

        // A key typed on the form is used as is, and the store is not read.
        let typed = config_for_try(&no_env, &ExplodingReads, &with_key("Draft", "sk-typed-fixture-4444"), Some("any")).unwrap();
        assert_eq!(typed.api_key, "sk-typed-fixture-4444");
        assert_eq!(typed.setup_id.as_deref(), Some("any"));
        // A blank key on an edited setup takes the saved key.
        let edit = config_for_try(&no_env, &keys, &input("Saved"), Some(&saved.id)).unwrap();
        assert_eq!(edit.api_key, KEY);
        assert_eq!(edit.setup_id.as_deref(), Some(saved.id.as_str()));
        // A new setup with no key has none to take.
        let fresh = config_for_try(&no_env, &keys, &input("Fresh"), None).unwrap();
        assert_eq!(fresh.api_key, "");
        assert_eq!(fresh.setup_id, None);
        // A typed key replaces the saved one for this test only.
        let over = config_for_try(&no_env, &keys, &with_key("Saved", "sk-override-fixture-3333"), Some(&saved.id)).unwrap();
        assert_eq!(over.api_key, "sk-override-fixture-3333");
        // Invalid input is refused the same way create and update refuse it.
        let blank_name = SetupInput { name: "  ".into(), ..input("x") };
        assert!(config_for_try(&no_env, &keys, &blank_name, None).is_err());

        assert_eq!(row_count(&conn), rows_before, "no row written");
        assert_eq!(dump_all(&conn), dump_before, "no table changed");
        assert_eq!(keys.0.lock().unwrap().clone(), keys_before, "no key written or replaced");
    }

    // ───────────────── provider-lanes d1 (§8.4) ─────────────────

    const SECRET_HDR: &str = "sesn-fixture-secret-do-not-store-4321";

    fn hdr(name: &str, value: &str, secret: bool) -> HeaderInput {
        HeaderInput { name: name.into(), value: value.into(), secret }
    }

    /// Sibling of `migration_v5_creates_both_tables`: the v33 step lands the
    /// two columns with the drop-in-identity defaults (§4.1/§6.3).
    #[test]
    fn migration_v33_adds_auth_and_headers() {
        let conn = db();
        let cols: Vec<(String, String, i64, Option<String>)> = conn
            .prepare("PRAGMA table_info(model_setup)")
            .unwrap()
            .query_map([], |r| Ok((r.get(1)?, r.get(2)?, r.get::<_, i64>(3)?, r.get(4)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let auth = cols.iter().find(|(n, ..)| n == "auth").expect("auth column");
        assert_eq!(
            (auth.1.as_str(), auth.2, auth.3.as_deref()),
            ("TEXT", 1, Some("'bearer'")),
            "auth TEXT NOT NULL DEFAULT 'bearer'"
        );
        let headers = cols.iter().find(|(n, ..)| n == "headers").expect("headers column");
        assert_eq!((headers.1.as_str(), headers.2), ("TEXT", 0), "headers is nullable TEXT");
        // The ladder still stamps user_version at 32 as before (post-split
        // steps ride the owner count and stamp nothing - engine::schema).
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert!(v >= 32, "the full ladder still stamps v32, got {v}");
        // A row shaped like the pre-migration table reads back as bearer with
        // no headers - every pre-existing row is untouched behavior (§6.3).
        conn.execute(
            "INSERT INTO model_setup (id, name, wire, base_url, model, created_at, updated_at)
             VALUES ('pre', 'Pre', 'openai', 'http://lane.test/v1', 'm', 'x', 'x')",
            [],
        )
        .unwrap();
        let s = visible(&conn, "pre").unwrap();
        assert_eq!(s.auth, AuthScheme::Bearer, "old rows behave exactly as before");
        assert!(s.headers.is_empty());
    }

    /// Sibling of `migration_v33_adds_auth_and_headers`: the v34 step lands
    /// `context_window` (G2, kyma-engine-borrowings-v0) as a nullable INTEGER,
    /// idempotently, and stamps no user_version of its own.
    #[test]
    fn migration_v34_adds_context_window_idempotently() {
        let conn = db();
        let cols: Vec<(String, String, i64)> = conn
            .prepare("PRAGMA table_info(model_setup)")
            .unwrap()
            .query_map([], |r| Ok((r.get(1)?, r.get(2)?, r.get::<_, i64>(3)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let cw = cols.iter().find(|(n, ..)| n == "context_window").expect("context_window column");
        assert_eq!((cw.1.as_str(), cw.2), ("INTEGER", 0), "context_window is nullable INTEGER");
        // The step can run again on a library that already carries the column
        // (the v33 idempotent pattern): a second run is a no-op, not an error.
        setups_schema_v34(&conn).unwrap();
        setups_schema_v34(&conn).unwrap();
        // A row shaped like the pre-migration table reads back with no window -
        // "nothing said", exactly as an empty env field does.
        conn.execute(
            "INSERT INTO model_setup (id, name, wire, base_url, model, created_at, updated_at)
             VALUES ('pre', 'Pre', 'openai', 'http://lane.test/v1', 'm', 'x', 'x')",
            [],
        )
        .unwrap();
        let s = visible(&conn, "pre").unwrap();
        assert_eq!(s.context_window, None, "old rows carry no window");
    }

    /// G2 round-trip: a setup that names a context window stores it, reads it
    /// back through create/update/binding, and carries it into the lane config
    /// as `config` (not `assumed`). A setup that names none stays `None`.
    #[test]
    fn context_window_roundtrips_through_create_update_binding_and_config() {
        let conn = db();
        let keys = MemoryKeys::default();
        let s = create(&conn, &keys, &SetupInput { context_window: Some(65_536), ..input("Wide") }).unwrap();
        assert_eq!(s.context_window, Some(65_536));
        let u = update(&conn, &keys, &s.id, &SetupInput { context_window: Some(8_192), ..input("Wide") }).unwrap();
        assert_eq!(u.context_window, Some(8_192));
        bind_lane(&conn, Lane::Chat, Some(&s.id)).unwrap();
        let b = binding(&conn, Lane::Chat).unwrap().expect("binding mirrors COLS including context_window");
        assert_eq!(b.context_window, Some(8_192));
        let cfg = config_for_setup(&no_env, &keys, &b, String::new()).unwrap();
        assert_eq!(cfg.context_window, Some(8_192), "the setup's window rides the lane config");
        // A setup that says nothing stays None: the budget assumes and labels.
        let n = create(&conn, &keys, &input("Quiet")).unwrap();
        assert_eq!(n.context_window, None);
        let cfg = config_for_setup(&no_env, &keys, &n, String::new()).unwrap();
        assert_eq!(cfg.context_window, None);
    }

    /// A zero or negative window from a hand-built payload never stores: the
    /// lenient env posture (typo-is-nothing, config.rs) treats a window that
    /// names no real window as nothing said, so check() drops it to None
    /// instead of storing a value row_setup's u32::try_from would silently
    /// read back as None anyway.
    #[test]
    fn zero_or_negative_context_window_stores_as_nothing() {
        let conn = db();
        let keys = MemoryKeys::default();
        let zero = create(&conn, &keys, &SetupInput { context_window: Some(0), ..input("Zero") }).unwrap();
        assert_eq!(zero.context_window, None, "a zero window is nothing said, not a stored 0");
        let neg = create(&conn, &keys, &SetupInput { context_window: Some(u32::MAX), ..input("Neg") }).unwrap();
        // u32::MAX is a valid positive window and must survive the filter.
        assert_eq!(neg.context_window, Some(u32::MAX));
        let u = update(&conn, &keys, &zero.id, &SetupInput { context_window: Some(4_096), ..input("Zero") }).unwrap();
        assert_eq!(u.context_window, Some(4_096), "a real window still updates through");
        let cleared = update(&conn, &keys, &zero.id, &SetupInput { context_window: Some(0), ..input("Zero") }).unwrap();
        assert_eq!(cleared.context_window, None, "a zero window clears a stored one to nothing said");
    }

    #[test]
    fn auth_and_nonsecret_headers_roundtrip_through_create_update_binding() {
        let conn = db();
        let keys = MemoryKeys::default();
        let s = create(
            &conn,
            &keys,
            &SetupInput {
                auth: AuthScheme::Raw,
                headers: vec![hdr("user-agent", "Kyma/1.0 (Chat)", false)],
                ..with_key("Raw lane", KEY)
            },
        )
        .unwrap();
        assert_eq!(s.auth, AuthScheme::Raw);
        assert_eq!(
            (s.headers[0].name.as_str(), s.headers[0].value.as_str(), s.headers[0].secret),
            ("user-agent", "Kyma/1.0 (Chat)", false)
        );
        // The row stores the non-secret value as the spec's JSON shape.
        let json: String = conn
            .query_row("SELECT headers FROM model_setup WHERE id = ?1", params![s.id], |r| r.get(0))
            .unwrap();
        assert!(json.contains("\"name\":\"user-agent\"") && json.contains("\"secret\":false"), "{json}");

        bind_lane(&conn, Lane::Chat, Some(&s.id)).unwrap();
        let b = binding(&conn, Lane::Chat).unwrap().unwrap();
        assert_eq!(b.auth, AuthScheme::Raw, "binding() mirrors COLS including auth");
        assert_eq!(b.headers, s.headers, "binding() mirrors headers too");

        let u = update(
            &conn,
            &keys,
            &s.id,
            &SetupInput {
                auth: AuthScheme::Bearer,
                headers: vec![hdr("x-a", "1", false)],
                ..input("Raw lane")
            },
        )
        .unwrap();
        assert_eq!(u.auth, AuthScheme::Bearer);
        assert_eq!(u.headers.len(), 1);
        assert_eq!((u.headers[0].name.as_str(), u.headers[0].value.as_str()), ("x-a", "1"));

        // No headers at all ⇒ NULL column, not an empty-array string (§4.2).
        let plain = create(&conn, &keys, &input("Plain")).unwrap();
        let json: Option<String> = conn
            .query_row("SELECT headers FROM model_setup WHERE id = ?1", params![plain.id], |r| r.get(0))
            .unwrap();
        assert_eq!(json, None);
    }

    /// Sibling of `key_never_reaches_the_database` (§4.8): a secret header's
    /// value lives only in the credential store, under the documented account
    /// scheme, with just its hint riding the row.
    #[test]
    fn secret_header_values_never_reach_the_database() {
        let conn = db();
        let keys = MemoryKeys::default();
        let s = create(
            &conn,
            &keys,
            &SetupInput {
                auth: AuthScheme::Raw,
                headers: vec![hdr("x-opencode-session", SECRET_HDR, true), hdr("user-agent", "Kyma/1.0 (Chat)", false)],
                ..with_key("Relay", KEY)
            },
        )
        .unwrap();
        let dump = dump_all(&conn);
        assert!(!dump.contains(SECRET_HDR), "no secret header value in any table");
        assert!(!dump.contains(KEY), "the key red line still holds beside it");
        assert!(dump.contains("x-opencode-session"), "the name rides the row");
        assert!(dump.contains("Kyma/1.0 (Chat)"), "non-secret values are stored");
        assert!(dump.contains("••••"), "the hint rides the row so listing never reads the store (§4.3)");
        assert_eq!(s.headers[0].value, key_hint(Some(SECRET_HDR)).unwrap(), "the list view carries the hint, never the value (§4.4)");

        // The value lives beside the API key, under `setup:<id>#hdr#<index>`;
        // the API-key account itself is unchanged.
        let held = keys.0.lock().unwrap().clone();
        assert_eq!(held.get(&format!("setup:{}#hdr#0", s.id)).map(|s| s.as_str()), Some(SECRET_HDR));
        assert_eq!(held.get(&s.id).map(|s| s.as_str()), Some(KEY), "the API-key account scheme is untouched");

        // And it materializes into the config only at config-build time (§4.7).
        bind_lane(&conn, Lane::Chat, Some(&s.id)).unwrap();
        let (chat, _) = resolve_lanes(&conn, &keys, &env(&[])).unwrap();
        let chat = chat.unwrap();
        assert_eq!(chat.auth, AuthScheme::Raw);
        assert_eq!(chat.extra_headers.len(), 2);
        assert_eq!(chat.extra_headers[0].value, SECRET_HDR, "secret value comes from the store here and only here");
        assert_eq!(chat.extra_headers[1].value, "Kyma/1.0 (Chat)");
    }

    #[test]
    fn blank_secret_header_on_update_keeps_the_stored_value() {
        let conn = db();
        let keys = MemoryKeys::default();
        let s = create(
            &conn,
            &keys,
            &SetupInput {
                headers: vec![hdr("x-opencode-session", SECRET_HDR, true)],
                ..with_key("Keep secret", KEY)
            },
        )
        .unwrap();

        // A blank secret on the form is not a clear - the COALESCE parity of
        // the API key (§4.3): value kept, hint inherited, account untouched.
        update(
            &conn,
            &keys,
            &s.id,
            &SetupInput {
                headers: vec![hdr("x-opencode-session", "   ", true)],
                ..input("Keep secret")
            },
        )
        .unwrap();
        assert_eq!(keys.get_header(&s.id, 0).unwrap().as_deref(), Some(SECRET_HDR));
        let s = visible(&conn, &s.id).unwrap();
        assert_eq!(s.headers[0].value, key_hint(Some(SECRET_HDR)).unwrap(), "the hint survives the rewrite");
        assert_eq!(keys.get(&s.id).unwrap().as_deref(), Some(KEY), "clear_key semantics are untouched by header rewrites");

        // Re-typing replaces the stored value in one pass.
        update(
            &conn,
            &keys,
            &s.id,
            &SetupInput {
                headers: vec![hdr("x-opencode-session", "sesn-replacement-7777", true)],
                ..input("Keep secret")
            },
        )
        .unwrap();
        assert_eq!(keys.get_header(&s.id, 0).unwrap().as_deref(), Some("sesn-replacement-7777"));

        // Removing the header clears its account: no stale ghost (§4.3).
        update(&conn, &keys, &s.id, &SetupInput { headers: vec![], ..input("Keep secret") }).unwrap();
        assert_eq!(keys.get_header(&s.id, 0).unwrap(), None, "the removed header's account is cleared");
        assert!(visible(&conn, &s.id).unwrap().headers.is_empty());
        assert!(dump_all(&conn).find("sesn-replacement-7777").is_none());
    }

    #[test]
    fn try_config_carries_auth_and_headers_from_the_form() {
        let conn = db();
        let keys = MemoryKeys::default();
        let saved = create(
            &conn,
            &keys,
            &SetupInput {
                auth: AuthScheme::Raw,
                headers: vec![hdr("x-opencode-session", SECRET_HDR, true)],
                ..with_key("Saved", KEY)
            },
        )
        .unwrap();

        // A secret re-typed on the form is used as is.
        let typed = config_for_try(
            &no_env,
            &keys,
            &SetupInput {
                auth: AuthScheme::Raw,
                headers: vec![hdr("x-opencode-session", "typed-sesn-1234", true)],
                ..with_key("Saved", "sk-typed-fixture-4444")
            },
            Some(&saved.id),
        )
        .unwrap();
        assert_eq!(typed.auth, AuthScheme::Raw);
        assert_eq!(typed.extra_headers[0].value, "typed-sesn-1234");

        // A blank secret takes the saved value, exactly as the key does.
        let edit = config_for_try(
            &no_env,
            &keys,
            &SetupInput {
                auth: AuthScheme::Raw,
                headers: vec![hdr("x-opencode-session", "", true)],
                ..input("Saved")
            },
            Some(&saved.id),
        )
        .unwrap();
        assert_eq!(edit.api_key, KEY);
        assert_eq!(edit.extra_headers[0].value, SECRET_HDR);

        // A fresh draft has no saved value, and a non-secret passes through.
        let fresh = config_for_try(
            &no_env,
            &keys,
            &SetupInput {
                headers: vec![hdr("user-agent", "Kyma/1.0", false)],
                ..input("Fresh")
            },
            None,
        )
        .unwrap();
        assert_eq!(fresh.auth, AuthScheme::Bearer, "absent auth defaults to bearer (§6.2)");
        assert_eq!(
            (fresh.extra_headers[0].name.as_str(), fresh.extra_headers[0].value.as_str(), fresh.extra_headers[0].secret),
            ("user-agent", "Kyma/1.0", false)
        );
        // Testing the form wrote nothing anywhere.
        assert_eq!(keys.get_header(&saved.id, 0).unwrap().as_deref(), Some(SECRET_HDR));
    }

    #[test]
    fn header_validation_rejects_reserved_names_line_breaks_and_overflow() {
        let conn = db();
        let keys = MemoryKeys::default();
        let bad: Vec<Vec<HeaderInput>> = vec![
            vec![hdr("authorization", "Bearer x", false)],
            vec![hdr("Content-Type", "text/html", false)],
            vec![hdr("content-length", "99", false)],
            vec![hdr("Host", "evil.test", false)],
            vec![hdr("user-agent", "two\nlines", false)],
            vec![hdr("user-agent", "carriage\rreturn", false)],
            vec![hdr("   ", "x", false)],
            vec![hdr("not a header name", "x", false)],
            (0..17).map(|i| hdr(&format!("x-{i}"), "v", false)).collect(),
        ];
        for headers in &bad {
            assert!(
                create(&conn, &keys, &SetupInput { headers: headers.clone(), ..input("x") }).is_err(),
                "should reject headers {headers:?}"
            );
        }
        assert_eq!(row_count(&conn), 0, "rejected header input writes nothing");
        // The clamp is exactly 16, and a secret blank at create stores no value.
        assert!(create(&conn, &keys, &SetupInput { headers: (0..16).map(|i| hdr(&format!("x-{i}"), "v", false)).collect(), ..input("max") }).is_ok());
        assert!(create(&conn, &keys, &SetupInput { headers: vec![hdr("x-a", "", true)], ..input("blank-secret") }).is_ok());

        // §6.1: an Anthropic setup can carry neither - the row normalizes.
        let a = create(
            &conn,
            &keys,
            &SetupInput {
                wire: WireKind::Anthropic,
                auth: AuthScheme::Raw,
                headers: vec![hdr("x-a", "v", false)],
                ..with_key("Anthropic-ish", KEY)
            },
        )
        .unwrap();
        assert_eq!(a.auth, AuthScheme::Bearer, "Anthropic setups store bearer whatever the form sent");
        assert!(a.headers.is_empty(), "Anthropic setups store no headers");
    }

    #[test]
    fn debug_redacts_secret_values_from_inputs_and_rows() {
        let conn = db();
        let keys = MemoryKeys::default();
        let input = SetupInput {
            auth: AuthScheme::Raw,
            headers: vec![hdr("x-opencode-session", SECRET_HDR, true), hdr("user-agent", "Kyma/1.0", false)],
            ..with_key("Secrets", KEY)
        };
        let printed = format!("{input:?}");
        assert!(!printed.contains(KEY), "the key keeps its red line");
        assert!(!printed.contains(SECRET_HDR), "every secret:true value gets the same treatment (§4.4)");
        assert!(printed.contains("<redacted>"));
        assert!(printed.contains("Kyma/1.0"), "non-secret values stay visible");

        // The row shape never held the value to begin with: secret headers
        // carry the hint (§4.4), so printing a ModelSetup is safe too.
        let s = create(&conn, &keys, &input).unwrap();
        assert!(!format!("{s:?}").contains(SECRET_HDR));
    }
}
