//! Branch (SESSION-MANAGEMENT r1 §3.4, D-250, D-256): a new session that
//! starts as a copy of another up to one line, with a pointer back. The
//! original is untouched, and a branch never points into its parent's rows,
//! so deleting the parent leaves every branch whole (no merging, D-103).
//!
//! What a branch carries is whatever was true at that line. The log's
//! visible lines up to it are copied with new ids; everything tied to a line
//! (canon facts, the voice of each reply, forced claims, a mod's per-line
//! events) follows its line through the id map; what isn't tied to a line
//! (a fact you wrote yourself, a body set by hand) comes along if it was made
//! before the line was. State folded from the log (fights, scene tracks)
//! needs nothing more: it folds from the copied lines. That is why no
//! separate state checkpoint is kept (D-256's aim, met by the log itself).
//!
//! The engine copies its own tables here; each mod copies its rows through
//! `gate::Mod::branch_session`, and the app its own (journal, backstage) in
//! the command that calls this.

use std::collections::HashMap;

use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::Serialize;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Engine step: where a branch came from. `parent_title` and `fork_line`
/// are kept on the branch itself, so the marker still reads after the
/// parent is deleted for good (r1 §3.5: a tombstone, not a dangling link).
pub fn schema_session_branch(conn: &Connection) -> Result<(), String> {
    for (col, ty) in [("parent_id", "TEXT"), ("parent_title", "TEXT"), ("fork_seq", "INTEGER"), ("fork_line", "INTEGER")] {
        let has: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_table_info('chat_session') WHERE name = ?1", params![col], |r| r.get(0))
            .map_err(err)?;
        if has == 0 {
            conn.execute_batch(&format!("ALTER TABLE chat_session ADD COLUMN {col} {ty};")).map_err(err)?;
        }
    }
    Ok(())
}

/// One branch being made: from which session, into which, up to which line
/// (`fork_seq`, made at `fork_at`), and every copied row's new id by its old.
pub struct BranchMap {
    pub from: String,
    pub to: String,
    pub fork_seq: i64,
    pub fork_at: String,
    pub ids: HashMap<String, String>,
}

impl BranchMap {
    /// The copy's id for an old row's id, if that row was copied.
    pub fn new_id(&self, old: &str) -> Option<&str> {
        self.ids.get(old).map(String::as_str)
    }
}

/// Where a session branched from, for its marker (D-250).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BranchedFrom {
    pub id: String,
    pub title: String,
    /// The line it branched at, counted from 1 among the visible lines.
    pub line: i64,
    /// The parent is still there (not deleted for good; Trash still counts).
    pub exists: bool,
}

pub fn branched_from(conn: &Connection, session_id: &str) -> Result<Option<BranchedFrom>, String> {
    let row: Option<(Option<String>, Option<String>, Option<i64>)> = conn
        .query_row("SELECT parent_id, parent_title, fork_line FROM chat_session WHERE id = ?1", params![session_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()
        .map_err(err)?;
    let Some((Some(id), title, line)) = row else { return Ok(None) };
    let exists = conn.query_row("SELECT COUNT(*) FROM chat_session WHERE id = ?1", params![id], |r| r.get::<_, i64>(0)).map_err(err)? > 0;
    Ok(Some(BranchedFrom { id, title: title.unwrap_or_default(), line: line.unwrap_or(0), exists }))
}

/// How many branches each session has, by parent id.
pub fn branch_counts(conn: &Connection) -> Result<HashMap<String, usize>, String> {
    let mut out = HashMap::new();
    let mut st = conn.prepare("SELECT parent_id, COUNT(*) FROM chat_session WHERE parent_id IS NOT NULL AND deleted_at IS NULL GROUP BY parent_id").map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).map_err(err)?;
    for row in rows {
        let (id, n) = row.map_err(err)?;
        out.insert(id, n as usize);
    }
    Ok(out)
}

/// Copy the rows of `table` that `filter` picks (bound to `args`), each one
/// passed through `fix`, which may change a column's value or drop it
/// (`None`, for an autoincrement key). Returns how many rows it copied.
pub fn copy_rows(conn: &Connection, table: &str, filter: &str, args: &[Value], fix: &dyn Fn(&str, Value) -> Option<Value>) -> Result<usize, String> {
    let mut st = conn.prepare(&format!("SELECT * FROM {table} WHERE {filter}")).map_err(err)?;
    let cols: Vec<String> = st.column_names().into_iter().map(str::to_string).collect();
    let rows: Vec<Vec<Value>> = st
        .query_map(params_from_iter(args.iter()), |r| (0..cols.len()).map(|i| r.get::<_, Value>(i)).collect())
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    for row in &rows {
        let (mut names, mut vals) = (Vec::new(), Vec::new());
        for (c, v) in cols.iter().zip(row.iter().cloned()) {
            if let Some(v) = fix(c, v) {
                names.push(c.as_str());
                vals.push(v);
            }
        }
        let marks = (1..=vals.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
        conn.execute(&format!("INSERT INTO {table} ({}) VALUES ({marks})", names.join(", ")), params_from_iter(vals.iter())).map_err(err)?;
    }
    Ok(rows.len())
}

fn text(v: &Value) -> Option<&str> {
    match v {
        Value::Text(s) => Some(s),
        _ => None,
    }
}

/// Branch `from` at the visible line `at` (its last line when `None`): a new
/// session with the cast, the player, the lines up to and including that one
/// and what was true then. Mods copy their own rows. Returns the map, so the
/// app can copy its rows too.
pub fn branch_session(conn: &Connection, mods: &[&dyn crate::gate::Mod], from: &str, at: Option<&str>) -> Result<BranchMap, String> {
    let (title, deleted): (String, Option<String>) = conn
        .query_row("SELECT title, deleted_at FROM chat_session WHERE id = ?1", params![from], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(err)?
        .ok_or("That session isn't there any more.")?;
    if deleted.is_some() {
        return Err("That session is in Trash. Restore it to branch from it.".into());
    }
    let (fork_seq, fork_at): (i64, String) = match at {
        Some(m) => conn
            .query_row("SELECT seq, created_at FROM chat_message WHERE id = ?1 AND session_id = ?2 AND hidden_at IS NULL", params![m, from], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .map_err(err)?
            .ok_or("That line isn't in this session any more.")?,
        None => conn
            .query_row("SELECT seq, created_at FROM chat_message WHERE session_id = ?1 AND hidden_at IS NULL ORDER BY seq DESC LIMIT 1", params![from], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .map_err(err)?
            .unwrap_or((0, now())),
    };
    let to = uuid::Uuid::new_v4().to_string();
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut st = conn.prepare("SELECT id FROM chat_message WHERE session_id = ?1 AND hidden_at IS NULL AND seq <= ?2 ORDER BY seq").map_err(err)?;
    for id in st.query_map(params![from, fork_seq], |r| r.get::<_, String>(0)).map_err(err)? {
        ids.insert(id.map_err(err)?, uuid::Uuid::new_v4().to_string());
    }
    let fork_line = ids.len() as i64;
    // Canon facts that come along: those of copied lines, and the ones you
    // wrote yourself before the line. Their ids are mapped up front so a
    // conflict between two of them still points at the right one.
    let facts_filter = "session_id = ?1 AND (source_message_id IN (SELECT old FROM temp.branch_map) OR (source_message_id IS NULL AND created_at <= ?2))";
    conn.execute_batch("DROP TABLE IF EXISTS temp.branch_map; CREATE TEMP TABLE branch_map (old TEXT PRIMARY KEY, new TEXT NOT NULL);").map_err(err)?;
    for (o, n) in &ids {
        conn.execute("INSERT INTO temp.branch_map (old, new) VALUES (?1, ?2)", params![o, n]).map_err(err)?;
    }
    let mut st = conn.prepare(&format!("SELECT id FROM canon_fact WHERE {facts_filter}")).map_err(err)?;
    let fact_ids: Vec<String> = st.query_map(params![from, fork_at], |r| r.get(0)).map_err(err)?.collect::<Result<_, _>>().map_err(err)?;
    for f in fact_ids {
        ids.insert(f, uuid::Uuid::new_v4().to_string());
    }
    let b = BranchMap { from: from.to_string(), to: to.clone(), fork_seq, fork_at: fork_at.clone(), ids };

    // The session: a number for the second branch on, so siblings differ.
    let siblings: i64 = conn.query_row("SELECT COUNT(*) FROM chat_session WHERE parent_id = ?1", params![from], |r| r.get(0)).map_err(err)?;
    let name = if siblings == 0 { format!("{title} · branch") } else { format!("{title} · branch {}", siblings + 1) };
    let created = now();
    copy_rows(conn, "chat_session", "id = ?1", &[Value::Text(from.into())], &|c, v| match c {
        "id" => Some(Value::Text(to.clone())),
        "title" => Some(Value::Text(name.clone())),
        "created_at" | "updated_at" => Some(Value::Text(created.clone())),
        "deleted_at" | "starred_at" | "position" => Some(Value::Null),
        "parent_id" => Some(Value::Text(from.into())),
        "parent_title" => Some(Value::Text(title.clone())),
        "fork_seq" => Some(Value::Integer(fork_seq)),
        "fork_line" => Some(Value::Integer(fork_line)),
        _ => Some(v),
    })?;
    // The branch plays by the same table: the session's own settings and bundle go with it.
    crate::engine::registry::carry(conn, from, &to)?;
    let session = |c: &str, v: Value| -> Option<Value> { if c == "session_id" { Some(Value::Text(to.clone())) } else { Some(v) } };
    let remap = |v: Value| -> Value {
        match text(&v).and_then(|o| b.new_id(o)) {
            Some(n) => Value::Text(n.to_string()),
            None => Value::Null,
        }
    };
    let from_v = Value::Text(from.into());
    let at_v = Value::Text(fork_at.clone());
    copy_rows(conn, "chat_member", "session_id = ?1", std::slice::from_ref(&from_v), &session)?;
    copy_rows(conn, "chat_message", "session_id = ?1 AND hidden_at IS NULL AND seq <= ?2", &[from_v.clone(), Value::Integer(fork_seq)], &|c, v| match c {
        "id" => Some(remap(v)),
        _ => session(c, v),
    })?;
    copy_rows(conn, "chat_message_revision", "message_id IN (SELECT old FROM temp.branch_map)", &[], &|c, v| match c {
        "id" => Some(Value::Text(uuid::Uuid::new_v4().to_string())),
        "message_id" => Some(remap(v)),
        _ => Some(v),
    })?;
    copy_rows(conn, "canon_fact", facts_filter, &[from_v.clone(), at_v.clone()], &|c, v| match c {
        "id" | "source_message_id" | "conflicts_with" => Some(remap(v)),
        _ => session(c, v),
    })?;
    let read: Option<i64> = conn.query_row("SELECT last_seq FROM canon_pass WHERE session_id = ?1", params![from], |r| r.get(0)).optional().map_err(err)?;
    if let Some(seq) = read {
        conn.execute("INSERT INTO canon_pass (session_id, last_seq) VALUES (?1, ?2)", params![to, seq.min(fork_seq)]).map_err(err)?;
    }
    copy_rows(conn, "chat_summary", "session_id = ?1 AND to_seq <= ?2", &[from_v.clone(), Value::Integer(fork_seq)], &|c, v| match c {
        "id" => Some(Value::Text(uuid::Uuid::new_v4().to_string())),
        _ => session(c, v),
    })?;
    copy_rows(conn, "lore_fired", "session_id = ?1 AND after_seq <= ?2", &[from_v.clone(), Value::Integer(fork_seq)], &|c, v| match c {
        "id" => None,
        _ => session(c, v),
    })?;
    copy_rows(conn, "model_reply", "surface = 'session' AND owner_id = ?1 AND row_table = 'chat_message' AND row_id IN (SELECT old FROM temp.branch_map)", std::slice::from_ref(&from_v), &|c, v| match c {
        "id" => Some(Value::Text(uuid::Uuid::new_v4().to_string())),
        "owner_id" => Some(Value::Text(to.clone())),
        "row_id" => Some(remap(v)),
        _ => Some(v),
    })?;
    copy_rows(conn, "session_model", "session_id = ?1", std::slice::from_ref(&from_v), &session)?;
    copy_rows(conn, "world_binding", "session_id = ?1", std::slice::from_ref(&from_v), &session)?;
    copy_rows(
        conn,
        "table_override",
        "session_id = ?1 AND (message_id IN (SELECT old FROM temp.branch_map) OR (message_id IS NULL AND created_at <= ?2))",
        &[from_v.clone(), at_v.clone()],
        &|c, v| match c {
            "n" => None,
            "message_id" => Some(if matches!(v, Value::Null) { v } else { remap(v) }),
            _ => session(c, v),
        },
    )?;
    crate::gate::branch_session(mods, conn, &b)?;
    conn.execute_batch("DROP TABLE IF EXISTS temp.branch_map;").map_err(err)?;
    Ok(b)
}
