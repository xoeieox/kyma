//! The Kyma app's own built-in packs (D-178: default packs ship with the
//! app). Each mod lists its own defaults (`Mod::builtin_packs`); these are the
//! app's, handed to the loader by the host. Their data is still read where it
//! always was (the Worlds half reads WWN and Ironsworn), so these entries name them for Settings and the
//! on/off switch; no mod reads them as packs yet.

use crate::packs::{Found, Manifest};

fn manifest(name: &str, version: &str, for_mod: Option<&str>, provenance: &str) -> Manifest {
    Manifest { name: name.into(), version: version.into(), for_mod: for_mod.map(str::to_string), provenance: provenance.into(), ..Default::default() }
}

pub fn builtin() -> Vec<Found> {
    vec![
        // D-176: WWN is a pack on the combat mod. Fights keep their own d20 core
        // numbers until combat reads a pack's.
        Found::builtin(manifest("wwn", "srd", Some("combat"), "Worlds Without Numbers SRD (data/wwn)"), false, &[]),
        Found::builtin(manifest("ironsworn", "classic", None, "Ironsworn classic (data/ironsworn), data only"), false, &[]),
    ]
}
