//! Every schema the Kyma app loads, in order: the engine's, each mod's in
//! `mods::ALL`, then the app's (split S8). The host opens the library with
//! these, and tests open a full library through `migrate`.

use crate::schema::Schema;

pub fn all() -> Vec<&'static Schema> {
    let mut out = vec![&crate::library::SCHEMA];
    out.extend(crate::mods::ALL.iter().filter_map(|m| m.schema()));
    out.push(&crate::app::schema::SCHEMA);
    out
}

/// Bring a library up to date with every table the app has (tests open a
/// full library this way).
#[cfg(test)]
pub fn migrate(conn: &rusqlite::Connection) -> Result<(), String> {
    crate::library::migrate(conn, &all())
}
