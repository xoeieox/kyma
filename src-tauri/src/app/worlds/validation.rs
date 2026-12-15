//! Worlds half: the allowed card and edge types.

pub fn validate_card_type(t: &str) -> Result<(), String> {
    match t {
        "seed" | "faction" | "npc" | "location" | "tension" | "history" | "theme"
        | "item" | "character" => Ok(()),
        _ => Err(format!("Invalid card_type: {}", t)),
    }
}

pub fn validate_edge_type(t: &str) -> Result<(), String> {
    match t {
        "tension" | "complement" | "generates" | "overcomes" | "contains" | "guards" | "threatens" | "related" => Ok(()),
        _ => Err(format!("Invalid edge_type: {}", t)),
    }
}

pub fn validate_axis_layer(l: Option<&str>) -> Result<(), String> {
    match l {
        None | Some("above") | Some("here") | Some("below") => Ok(()),
        Some(v) => Err(format!("Invalid axis_layer: {}", v)),
    }
}

pub fn validate_phase(p: &str) -> Result<(), String> {
    match p {
        "seed" | "axis_above" | "axis_here" | "axis_below" | "connections" | "review" => Ok(()),
        _ => Err(format!("Invalid phase: {}", p)),
    }
}

pub fn validate_entry_tag(t: &str) -> Result<(), String> {
    match t {
        "note" | "npc_introduced" | "location_discovered" | "decision_made"
        | "tension_escalated" | "item_acquired" | "combat" | "custom"
        | "transcription" => Ok(()),
        _ => Err(format!("Invalid entry tag: {}", t)),
    }
}

#[allow(dead_code)]
pub fn validate_change_source(s: &str) -> Result<(), String> {
    match s {
        "manual" | "propagation" | "session_review" | "enrichment" => Ok(()),
        _ => Err(format!("Invalid change_source: {}", s)),
    }
}

pub fn validate_flag_resolution(r: &str) -> Result<(), String> {
    match r {
        "pending" | "accepted" | "dismissed" => Ok(()),
        _ => Err(format!("Invalid flag resolution: {}", r)),
    }
}

pub fn validate_game_system(s: Option<&str>) -> Result<(), String> {
    match s {
        None => Ok(()),
        Some("ironsworn") => Ok(()),
        Some("wwn") => Ok(()),
        Some(v) => Err(format!("Invalid game_system: {}", v)),
    }
}
