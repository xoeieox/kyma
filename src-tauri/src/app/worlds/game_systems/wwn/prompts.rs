use super::data;

/// Appended to IDENTITY when the campaign uses WWN.
pub const IDENTITY_SUPPLEMENT: &str = "\
This world uses the Worlds Without Number rules — a medieval fantasy sandbox where \
factions scheme, trade, and wage war while adventurers explore dangerous ruins and \
navigate political intrigue. The world is defined by its factions, each with their own \
goals, resources, and methods. Magic exists but varies — some factions wield it freely, \
others distrust it, and many have no access at all. The sandbox is alive: factions act \
between sessions, and the world changes whether the players intervene or not.";

/// Appended to CARD_EXTRACTION for WWN campaigns.
pub const CARD_EXTRACTION_SUPPLEMENT: &str = "\
For Worlds Without Number campaigns: factions should be card_type 'faction' — \
they are the primary drivers of world conflict and change. Faction assets, agents, and \
operations are connected to their faction via 'contains' edges. Locations are settlements, \
ruins, and wilderness areas where factions operate and adventurers explore. Tensions \
between factions use 'tension' edges. Do not include mechanical stats (Cunning/Force/Wealth \
numbers, asset HP, etc.) in card content — keep content purely narrative. Mechanical state \
is tracked separately in metadata.";

/// Phase-specific supplements for WWN world building.
pub fn phase_supplement(phase: &str) -> &'static str {
    match phase {
        "seed" => "\
The seed of a WWN world is the sandbox — the region, its history, and the forces that \
shape it. What geography defines this place? What civilizations rose and fell here? \
What ancient powers left their mark? The best WWN seeds establish a region with \
multiple competing interests and unresolved tensions.",

        "axis_above" => "\
In WWN, 'above' encompasses the cosmic and historical forces: ancient empires, \
fallen civilizations, the legacy of magical cataclysms, gods and their mandates, \
and the great movements of peoples. What shaped this world before the current age? \
What lingering consequences do the ancients impose on the present?",

        "axis_here" => "\
The lived world of WWN: settlements and trade routes, factions jockeying for power, \
the balance of military force and political cunning, markets and guilds, temples and \
courts. Who rules here? Who wants to rule? What resources are worth fighting over? \
Think in terms of factions — every major institution is a faction with stats and goals.",

        "axis_below" => "\
What lies beneath in WWN: ancient ruins and adventure sites, buried treasures and \
forgotten tombs, underground complexes and hidden valleys, the places adventurers \
go when they're not navigating politics. What dangers wait in the wild places? \
What secrets do the ruins hold that factions would kill to possess?",

        "connections" => "\
WWN connections are defined by faction relationships and geography. Which factions \
compete for the same resources? Which control adjacent territories? What trade routes \
connect settlements, and who controls them? Where do faction spheres of influence \
overlap, creating flashpoints for conflict?",

        _ => "",
    }
}

/// Supplement for character creation phases in WWN campaigns.
pub fn character_phase_supplement(phase: &str) -> &'static str {
    match phase {
        "concept" => "\
In WWN, characters are defined by their class, skills, and foci — but more importantly, \
by their place in the factional landscape. Are they aligned with a faction? Independent? \
Working against the established order? What draws them into adventure — treasure, \
duty, curiosity, revenge? WWN characters are competent from level 1 — they're not \
farmhands; they're already people of unusual ability.",

        "background" => "\
WWN backgrounds determine starting skills and reflect a character's life before \
adventuring. Where did they grow up — a fortified city, a frontier village, a \
merchant caravan, a noble court? What profession did they practice? Their background \
shapes which factions they know, which skills they command, and which social circles \
they can navigate.",

        "connections" => "\
In WWN, a character's connections tie them to the factional web. Which faction \
employs them, shelters them, or hunts them? Which NPCs are their allies, rivals, \
or mentors? Where are they known — which settlements recognize their face? These \
connections are the hooks that pull the character into the faction-driven narrative.",

        "finalization" => "\
Finalize the character's class, foci, and skills. In WWN, class determines combat \
and magical capability, while foci grant specialized talents. What is this character \
best at? What unique capability do they bring to a group? Also consider their \
immediate goal — what do they want to accomplish in the current situation?",

        _ => "",
    }
}

/// Build a concise class and focus reference for character creation prompts.
pub fn character_class_reference() -> String {
    let classes = data::classes();
    let foci = data::foci();

    let mut sections = Vec::new();

    // Classes
    let class_list: Vec<String> = classes.iter().map(|c| {
        let type_note = match c.class_type.as_str() {
            "full_only" => " (Full only)",
            "partial_only" => " (Partial only)",
            "full_or_partial" => " (Full or Partial)",
            _ => "",
        };
        format!("{}{}", c.name, type_note)
    }).collect();
    sections.push(format!("## WWN Classes\n{}", class_list.join(", ")));

    // Foci (just names — too much detail for a prompt)
    let foci_list: Vec<&str> = foci.iter().map(|f| f.name.as_str()).collect();
    sections.push(format!("## WWN Foci\n{}", foci_list.join(", ")));

    sections.join("\n\n")
}
