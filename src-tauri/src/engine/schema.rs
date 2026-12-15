//! Each owner's own schema (split S8). The engine, every mod and the app keep
//! their own list of migration steps; `migrate` runs whatever an owner hasn't
//! had yet and records each owner's count in `schema_version`.
//!
//! Before the split there was one numbered history (`PRAGMA user_version`,
//! v1 to v32) that named every table in the app. Those steps now live with
//! their owners and keep their old number as `legacy`. A fresh library runs
//! them in that old order, so it comes out exactly as before, and
//! `user_version` is still stamped as it was: an older build opening the file
//! sees v32 and works. In a library from before the split (one with a
//! `user_version` and no `schema_version` yet) the legacy steps at or below
//! its `user_version` count as done, so it is carried across without running
//! anything. An owner first seen later (a mod loaded for the first time)
//! starts from its first step.
//!
//! New steps take `legacy: 0`, run after every legacy step, and only move
//! their owner's own count; `user_version` stays at 32 from here on.

use rusqlite::{params, Connection};

/// What a step does.
pub enum Do {
    Sql(&'static str),
    Run(fn(&Connection) -> Result<(), String>),
}

pub struct Step {
    /// The step's number in the old single history, or 0 for a step added after it.
    pub legacy: i64,
    pub does: Do,
}

/// One owner's steps, in order. An owner's version is how many it has run.
pub struct Schema {
    pub owner: &'static str,
    pub steps: &'static [Step],
}

const SCHEMA_VERSION: &str = "CREATE TABLE IF NOT EXISTS schema_version (owner TEXT PRIMARY KEY, version INTEGER NOT NULL);";

/// Bring every owner's tables up to date, engine first, in the order given.
pub fn migrate(conn: &Connection, schemas: &[&Schema]) -> Result<(), String> {
    conn.execute_batch("PRAGMA foreign_keys = ON;").map_err(|e| e.to_string())?;
    let before_split = conn
        .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'schema_version'", [], |r| r.get::<_, i64>(0))
        .map_err(|e| e.to_string())?
        == 0;
    conn.execute_batch(SCHEMA_VERSION).map_err(|e| e.to_string())?;
    let mut legacy: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    let mut done: Vec<usize> = Vec::with_capacity(schemas.len());
    for s in schemas {
        let had: Option<i64> = conn
            .query_row("SELECT version FROM schema_version WHERE owner = ?1", [s.owner], |r| r.get(0))
            .ok();
        let n = match had {
            Some(v) => v.max(0) as usize,
            // First seen: in a library from before the split, the legacy steps it already ran.
            None => {
                let n = if before_split { s.steps.iter().take_while(|st| st.legacy > 0 && st.legacy <= legacy).count() } else { 0 };
                set_version(conn, s.owner, n)?;
                n
            }
        };
        done.push(n.min(s.steps.len()));
    }
    // Every step still to run, the legacy ones in their old order, then the new
    // ones owner by owner.
    let mut todo: Vec<(i64, usize, usize)> = Vec::new();
    for (o, s) in schemas.iter().enumerate() {
        for i in done[o]..s.steps.len() {
            let l = s.steps[i].legacy;
            todo.push((if l > 0 { l } else { i64::MAX }, o, i));
        }
    }
    todo.sort();
    for (_, o, i) in todo {
        let s = schemas[o];
        // An owner's steps run in its own order; a later one waits for the earlier.
        if done[o] != i {
            continue;
        }
        let st = &s.steps[i];
        match st.does {
            Do::Sql(sql) => conn.execute_batch(sql).map_err(|e| e.to_string())?,
            Do::Run(f) => f(conn)?,
        }
        done[o] = i + 1;
        set_version(conn, s.owner, done[o])?;
        if st.legacy > legacy {
            legacy = st.legacy;
            conn.execute_batch(&format!("PRAGMA user_version = {legacy};")).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn set_version(conn: &Connection, owner: &str, n: usize) -> Result<(), String> {
    conn.execute(
        "INSERT INTO schema_version (owner, version) VALUES (?1, ?2) ON CONFLICT(owner) DO UPDATE SET version = excluded.version",
        params![owner, n as i64],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Each owner's recorded version.
#[cfg(test)]
pub fn versions(conn: &Connection) -> Result<Vec<(String, i64)>, String> {
    let mut st = conn.prepare("SELECT owner, version FROM schema_version ORDER BY owner").map_err(|e| e.to_string())?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
    rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    static A: Schema = Schema { owner: "a", steps: &[Step { legacy: 1, does: Do::Sql("CREATE TABLE a1 (x);") }, Step { legacy: 3, does: Do::Sql("CREATE TABLE a3 (x);") }, Step { legacy: 0, does: Do::Sql("CREATE TABLE a_new (x);") }] };
    static B: Schema = Schema { owner: "b", steps: &[Step { legacy: 2, does: Do::Sql("CREATE TABLE b2 (x); INSERT INTO a1 VALUES (1);") }] };

    fn tables(c: &Connection) -> Vec<String> {
        let mut st = c.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }

    #[test]
    fn a_fresh_library_runs_legacy_steps_in_their_old_order() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c, &[&A, &B]).unwrap();
        assert_eq!(tables(&c), ["a1", "a3", "a_new", "b2", "schema_version"]);
        let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 3, "user_version stops at the last legacy step");
        assert_eq!(versions(&c).unwrap(), [("a".to_string(), 3), ("b".to_string(), 1)]);
        migrate(&c, &[&A, &B]).unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM a1", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "a second run does nothing");
    }

    #[test]
    fn an_existing_library_counts_its_user_version_as_done() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE a1 (x); CREATE TABLE b2 (x); CREATE TABLE a3 (x); PRAGMA user_version = 3;").unwrap();
        migrate(&c, &[&A, &B]).unwrap();
        assert_eq!(tables(&c), ["a1", "a3", "a_new", "b2", "schema_version"]);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM a1", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "b's legacy step didn't run again");
    }

    #[test]
    fn an_owner_loaded_later_still_gets_its_tables() {
        let c = Connection::open_in_memory().unwrap();
        static C: Schema = Schema { owner: "c", steps: &[Step { legacy: 0, does: Do::Sql("CREATE TABLE c1 (x);") }] };
        migrate(&c, &[&A]).unwrap();
        migrate(&c, &[&A, &B, &C]).unwrap();
        let t = tables(&c);
        assert!(t.contains(&"c1".to_string()) && t.contains(&"b2".to_string()), "{t:?}");
        let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 3);
    }
}
