//! Tauri commands for a `KYMA_GUI_SCENARIO` boot (`crate::gui_scenario`).

use crate::gui_scenario::{self, GuiScenario, GuiScenarioState};

/// The screen this boot opens on, or null for a normal boot.
#[tauri::command]
pub fn gui_scenario(state: tauri::State<'_, GuiScenarioState>) -> Option<GuiScenario> {
    state.0.clone()
}

/// The screen has drawn at `route`: the ready line the lane waits for.
#[tauri::command]
pub fn gui_scenario_ready(route: String, state: tauri::State<'_, GuiScenarioState>) {
    if let Some(s) = &state.0 {
        gui_scenario::say(&format!("{} ready surface={} route={route}", gui_scenario::VAR, s.surface));
    }
}
