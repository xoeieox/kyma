#![allow(dead_code)]
//! Game-system scaffolding: full data models and helpers staged ahead of system-specific
//! command wiring. Items will activate as ironsworn/wwn flows ship.
pub mod ironsworn;
pub mod wwn;

use std::fmt;

/// Supported game systems.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameSystem {
    Ironsworn,
    Wwn,
    SystemAgnostic,
}

impl GameSystem {
    pub fn from_str(s: Option<&str>) -> Self {
        match s {
            Some("ironsworn") => Self::Ironsworn,
            Some("wwn") => Self::Wwn,
            _ => Self::SystemAgnostic,
        }
    }

    pub fn as_str(&self) -> Option<&'static str> {
        match self {
            Self::Ironsworn => Some("ironsworn"),
            Self::Wwn => Some("wwn"),
            Self::SystemAgnostic => None,
        }
    }
}

impl fmt::Display for GameSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ironsworn => write!(f, "Ironsworn"),
            Self::Wwn => write!(f, "Worlds Without Number"),
            Self::SystemAgnostic => write!(f, "System-Agnostic"),
        }
    }
}
