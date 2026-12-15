use super::data;

/// Appended to IDENTITY when the campaign uses Ironsworn.
pub const IDENTITY_SUPPLEMENT: &str = "\
This world uses the Ironsworn rules — a low-fantasy setting of perilous quests in the Ironlands. \
Characters swear iron vows and face danger with nothing but their resolve and a handful of companions. \
The world is harsh, communities are isolated, and the wilds between them are deadly. \
Magic is rare and mistrusted. The Old World is lost. The Ironlands are what remains.";

/// Appended to CARD_EXTRACTION for Ironsworn campaigns.
pub const CARD_EXTRACTION_SUPPLEMENT: &str = "\
For Ironsworn campaigns: when a card represents an iron vow, set card_type to 'tension' — \
vows are narratively tensions that drive the story forward. When a card represents a \
location settlement, faction, or NPC drawn from the Ironlands, ground it in the setting's \
harsh, low-fantasy tone. Do not include mechanical stats or progress track numbers in \
card content — keep content purely narrative.";

/// Phase-specific supplements for Ironsworn world building.
pub fn phase_supplement(phase: &str) -> &'static str {
    match phase {
        "seed" => "\
The seed of an Ironsworn world is rooted in the Ironlands — a peninsula of isolated \
communities connected by dangerous paths through untamed wilderness. \
What drew the Ironlanders here from the Old World? What do they fear? What do they protect?",

        "axis_above" => "\
In Ironsworn, 'above' might be the old gods, the lost Old World, ancient promises, \
or the iron vows that bind people together. What cosmic or ancestral forces shape this place?",

        "axis_here" => "\
The lived world of Ironsworn: scattered havens and steadings, the circles and leaders \
who hold fragile communities together, the trade routes and borders that define territory. \
Who are the Ironlanders here? What factions struggle for survival or dominance?",

        "axis_below" => "\
What lies beneath in the Ironlands: ancient ruins, forgotten horrors, the Firstborn who \
were here before humans, buried conflicts between communities. What does the land remember?",

        "connections" => "\
Ironsworn connections often hinge on vows — who has sworn what to whom? \
Which havens depend on each other? Which paths between settlements are contested or broken?",

        _ => "",
    }
}

/// Build a concise asset reference for character creation prompts.
pub fn character_asset_reference() -> String {
    let assets = data::assets();
    let mut sections: Vec<String> = Vec::new();

    let mut current_category = String::new();
    let mut category_assets: Vec<String> = Vec::new();

    for asset in assets {
        if asset.category != current_category {
            if !category_assets.is_empty() {
                sections.push(format!("**{}**: {}", current_category, category_assets.join(", ")));
            }
            current_category = asset.category.clone();
            category_assets.clear();
        }
        let req = asset.requirement.as_deref().unwrap_or("");
        let req_note = if req.is_empty() { String::new() } else { format!(" ({})", req) };
        category_assets.push(format!("{}{}", asset.name, req_note));
    }
    if !category_assets.is_empty() {
        sections.push(format!("**{}**: {}", current_category, category_assets.join(", ")));
    }

    format!(
        "## Ironsworn Assets\n\
         The player may choose up to 3 starting assets. Available categories:\n{}",
        sections.join("\n")
    )
}

/// Supplement for character creation phases in Ironsworn campaigns.
pub fn character_phase_supplement(phase: &str) -> &'static str {
    match phase {
        "concept" => "\
In Ironsworn, characters are defined by what they've sworn to do — their iron vows. \
Help the player think about who this person is in the Ironlands. Are they a healer, \
a warrior, a mystic, a trader? What drove them to swear their first vow?",

        "background" => "\
Where in the Ironlands did this character grow up? A fortified stronghold, \
a frontier steading, a nomadic circle? What dangers shaped them? \
In Ironsworn, everyone has lost something — what did this character lose?",

        "connections" => "\
Ironsworn characters have bonds — people they care about, communities they serve, \
allies they depend on. Which settlements or havens does this character call home? \
Who would they risk everything for? Who do they owe a debt to?",

        "finalization" => "\
What is this character's first iron vow — the oath they cannot break? \
This is what pulls them into the story. Also consider their starting assets — \
what skills, companions, or rituals define how they face the world?",

        _ => "",
    }
}
