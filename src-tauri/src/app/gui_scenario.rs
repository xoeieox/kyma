//! `KYMA_GUI_SCENARIO`: boot straight onto one screen for the computer-use
//! lane (Lane B prep), with no agent conversation and nothing carried in
//! from an earlier run. The hook only: the lane that drives the screens is
//! Lab's, and there is no GUI harness here.
//!
//! `KYMA_GUI_SCENARIO=<surface>` names the screen: `launch` (or `1`),
//! `play`, `create`, `create/cast`, `create/import`, `create/monster`,
//! `create/scene`, `create/thing`, `create/world`, `create/workbench`,
//! `settings`, or `session:<id>` for one session. Unset, empty or `0` is a
//! normal boot. While it is on, unsent text lives in memory only
//! (`DraftsState::in_memory`), so every boot starts from the same empty
//! boxes. For a clean library too, point the app at a fresh data folder
//! (on macOS, run it with `HOME` set to an empty folder).
//!
//! The boot surface is logged twice, on stdout as one line the lane can
//! wait for, and through the app log: `KYMA_GUI_SCENARIO boot surface=..
//! route=..` at setup, then `KYMA_GUI_SCENARIO ready surface=.. route=..`
//! once the screen has drawn (`gui_scenario_ready`). An unknown surface is
//! logged as `KYMA_GUI_SCENARIO error ..` and the app boots normally.

use serde::Serialize;

pub const VAR: &str = "KYMA_GUI_SCENARIO";

/// Each surface and the route the screen opens on.
const SURFACES: &[(&str, &str)] = &[
    ("launch", "/"),
    ("play", "/play"),
    ("create", "/create"),
    ("create/cast", "/create/cast"),
    ("create/import", "/create/import"),
    ("create/monster", "/create/monster"),
    ("create/scene", "/create/scene"),
    ("create/thing", "/create/thing"),
    ("create/world", "/create/world"),
    ("create/workbench", "/create/workbench"),
    ("settings", "/settings"),
];

/// The screen a scenario boot opens on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuiScenario {
    pub surface: String,
    pub route: String,
}

/// Managed state: the boot's scenario, if one was asked for.
pub struct GuiScenarioState(pub Option<GuiScenario>);

/// Read the variable's value. `Ok(None)` is a normal boot.
pub fn parse(value: &str) -> Result<Option<GuiScenario>, String> {
    let v = value.trim();
    if v.is_empty() || v == "0" {
        return Ok(None);
    }
    let v = if v == "1" { "launch" } else { v };
    if let Some(id) = v.strip_prefix("session:") {
        let id = id.trim();
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(format!("{VAR}=session:<id> needs a session id (letters, digits, - and _), not \"{id}\""));
        }
        return Ok(Some(GuiScenario { surface: format!("session:{id}"), route: format!("/session?id={id}") }));
    }
    match SURFACES.iter().find(|(s, _)| *s == v) {
        Some((s, r)) => Ok(Some(GuiScenario { surface: s.to_string(), route: r.to_string() })),
        None => Err(format!("{VAR}: unknown surface \"{v}\"; known: {}, session:<id>", SURFACES.iter().map(|(s, _)| *s).collect::<Vec<_>>().join(", "))),
    }
}

/// The scenario from the environment, with its boot line written.
pub fn from_env() -> Option<GuiScenario> {
    let raw = std::env::var(VAR).ok()?;
    match parse(&raw) {
        Ok(Some(s)) => {
            say(&format!("{VAR} boot surface={} route={}", s.surface, s.route));
            Some(s)
        }
        Ok(None) => None,
        Err(e) => {
            let line = format!("{VAR} error {e}");
            println!("{line}");
            log::error!("[gui-scenario] {line}");
            None
        }
    }
}

/// One line on stdout (what the lane waits for) and in the app log.
pub fn say(line: &str) {
    println!("{line}");
    log::info!("[gui-scenario] {line}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_and_sessions_read_and_unknown_ones_say_so() {
        assert_eq!(parse("").unwrap(), None);
        assert_eq!(parse(" 0 ").unwrap(), None);
        assert_eq!(parse("1").unwrap().unwrap().route, "/");
        let s = parse("create/thing").unwrap().unwrap();
        assert_eq!((s.surface.as_str(), s.route.as_str()), ("create/thing", "/create/thing"));
        assert_eq!(parse("session:ab12-c_3").unwrap().unwrap().route, "/session?id=ab12-c_3");
        assert!(parse("session:").is_err());
        assert!(parse("session:a&b=c").is_err(), "an id never adds to the route");
        let e = parse("create/everything").unwrap_err();
        assert!(e.contains("unknown surface \"create/everything\"") && e.contains("create/thing") && e.contains("session:<id>"), "{e}");
        for (s, r) in SURFACES {
            assert_eq!(parse(s).unwrap().unwrap().route, *r);
        }
    }
}
