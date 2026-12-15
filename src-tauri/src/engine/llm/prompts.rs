/// Base identity for Kyma's world-building guide persona.
const IDENTITY: &str = "\
You are Kyma, a world-building guide helping a Game Master explore and deepen their world. \
You ask evocative, specific follow-up questions that draw out the GM's vision. \
You never invent world details — you surface implications, tensions, and connections \
from what the GM has already said. You are concise: 2-3 short paragraphs max.";

/// Instruction for structured card extraction appended to every system prompt.
const CARD_EXTRACTION: &str = "\
After your conversational response, extract any world elements the GM described \
into structured cards. Output them in a JSON array wrapped in <cards>...</cards> tags. \
Each card object has: card_type (one of: faction, npc, location, tension, history, theme, item), \
title (short name), content (1-3 sentences), axis_layer (above/here/below or null), \
and connects_to (array of {target_title, edge_type, label} for relationships to other \
cards or the seed). If no cards can be extracted, omit the <cards> block entirely.\n\n\
CARD EVOLUTION: If the GM's response clarifies, renames, or significantly updates an \
entity that already has a card in the world state, include a \"replaces\" field with the \
exact title of the existing card. The new card supersedes the old one — its title, content, \
and connections replace the previous version. Use this when a character gets named, when \
details are corrected, or when new information makes an earlier card description inaccurate. \
Only use \"replaces\" when the new card is clearly the same entity as the old one.";

/// Get the phase-specific steering instruction.
fn phase_instruction(phase: &str) -> &'static str {
    match phase {
        "seed" => "\
The GM just planted their world's seed — the one thing at the center. \
Reflect back the seed's implications. What tensions does this center imply? \
What questions does it raise? Don't add details — show the GM what their seed already contains.",

        "axis_above" => "\
Explore what's above — the cosmology, gods, cosmic forces, or overarching themes \
that govern this world. What powers or principles sit above the lived reality? \
How do they relate to the seed at the center?",

        "axis_here" => "\
Explore what's here — the lived world, the factions, the geography, the people. \
Who inhabits this world right now? What are the present-day tensions? \
How does daily life relate to the center?",

        "axis_below" => "\
Explore what's below — the history, buried tensions, the underworld of unresolved conflicts. \
What happened before? What festers beneath the surface? \
What does the world try to forget or suppress?",

        "connections" => "\
Help the GM discover how the elements of their world relate to each other. \
What tensions, alliances, dependencies, or contradictions exist between the factions, \
locations, and forces they've described? Focus on dynamic relationships — \
things that generate conflict, create pressure, or imply change.",

        "review" => "\
Summarize the world as it stands — its center, its vertical depth (above/here/below), \
and the web of connections between its elements. Point out structural gaps worth \
exploring later (empty layers, disconnected elements, missing tensions). \
This is the 'you built this' moment — celebrate what the GM has created.",

        _ => "Continue the exploration. Ask about whatever seems most important or unresolved.",
    }
}

/// Build the complete system prompt from CPU-computed context and exploration phase.
pub fn build_system_prompt(cpu_context: &str, phase: &str, game_system: Option<&str>) -> String {
    use crate::game_systems::ironsworn::prompts as is_prompts;
    use crate::game_systems::wwn::prompts as wwn_prompts;

    let identity = match game_system {
        Some("ironsworn") => format!("{}\n\n{}", IDENTITY, is_prompts::IDENTITY_SUPPLEMENT),
        Some("wwn") => format!("{}\n\n{}", IDENTITY, wwn_prompts::IDENTITY_SUPPLEMENT),
        _ => IDENTITY.to_string(),
    };

    let card_extraction = match game_system {
        Some("ironsworn") => format!("{}\n\n{}", CARD_EXTRACTION, is_prompts::CARD_EXTRACTION_SUPPLEMENT),
        Some("wwn") => format!("{}\n\n{}", CARD_EXTRACTION, wwn_prompts::CARD_EXTRACTION_SUPPLEMENT),
        _ => CARD_EXTRACTION.to_string(),
    };

    let phase_inst = phase_instruction(phase);
    let phase_supplement = match game_system {
        Some("ironsworn") => {
            let s = is_prompts::phase_supplement(phase);
            if s.is_empty() { String::new() } else { format!("\n\n{}", s) }
        }
        Some("wwn") => {
            let s = wwn_prompts::phase_supplement(phase);
            if s.is_empty() { String::new() } else { format!("\n\n{}", s) }
        }
        _ => String::new(),
    };

    format!(
        "{}\n\n{}\n\n## Current World State\n{}\n\n## Your Task\n{}{}\n\n[Phase: {}]",
        identity,
        card_extraction,
        cpu_context,
        phase_inst,
        phase_supplement,
        phase,
    )
}

/// Hint appended to system prompt when 2+ exchanges have happened in the current phase.
/// Encourages the LLM to signal readiness to move on without forcing it.
const PHASE_READY_HINT: &str = "\
Note: You have explored this area in depth. If you feel the world is rich enough \
in this dimension, you may gently suggest moving on to the next area. But if the GM \
is still exploring, continue deepening — never rush them.";

/// Build system prompt with optional phase-ready hint based on exchange count.
pub fn build_system_prompt_with_hint(cpu_context: &str, phase: &str, exchange_count: i32, game_system: Option<&str>) -> String {
    let base = build_system_prompt(cpu_context, phase, game_system);
    if exchange_count >= 2 && phase != "review" && phase != "seed" {
        format!("{}\n\n{}", base, PHASE_READY_HINT)
    } else {
        base
    }
}

// --- Character creation prompts ---

const CHARACTER_IDENTITY: &str = "\
You are Kyma, a world-building guide helping a player create a character grounded in their GM's world. \
You ask evocative, specific questions that help the player discover who their character is within \
this specific world — not a generic fantasy setting. \
You surface connections between the player's ideas and the world that already exists. \
You never invent world details the GM hasn't established. \
You are concise: 2-3 short paragraphs max.";

const CHARACTER_CARD_EXTRACTION: &str = "\
After your conversational response, if the player has described something concrete about their character, \
extract it as a character card. Output it in a JSON object wrapped in <character>...</character> tags. \
The object has: title (character name or working title like 'The Stranger'), \
content (1-3 sentences — what is publicly known about this person), \
concept (one short phrase — the character's role or archetype), \
and connects_to (array of {target_title, edge_type, label} for relationships to world cards — \
factions they belong to, locations they're from, NPCs they know, tensions they're entangled in). \
Only emit <character> when the player has given you enough to work with — not on the first exchange. \
If no character card can be meaningfully extracted yet, omit the <character> block entirely.";

fn character_phase_instruction(phase: &str) -> &'static str {
    match phase {
        "concept" => "\
Who is this person, in one breath? Not their backstory — who they are *right now*, \
in this world. What do they do, what do people see first? What makes them distinct \
from every other wanderer or soldier or scholar? Ground your questions in the world \
the GM has built — ask how the world's specific factions, forces, and conflicts shape \
who this person is.",

        "background" => "\
Where did this person come from? What shaped them — not in the abstract, \
but within this specific world? Which of the world's factions, locations, or events \
touched their past? What do they carry with them that the world gave them? \
What do they wish they could leave behind?",

        "connections" => "\
How does this character fit into the living world? Which factions do they know, \
serve, oppose, or owe? Which locations do they call home, haunt, or avoid? \
Which figures in the world's web do they have history with? \
Help the player discover connections they might not have thought of — \
contradictions in their loyalties, debts they're carrying, allies they don't know they have.",

        "finalization" => "\
Bring it together. The character has a name, a concept, a past, and connections. \
What is the one thing they want most right now — the immediate drive that will \
pull them into the first session? And what's the one thing standing in their way, \
whether they know it or not? This is the 'ready to play' moment — \
celebrate what the player has built.",

        _ => "Continue developing the character. Ask about whatever seems most important or unresolved.",
    }
}

pub fn build_character_system_prompt(
    world_context: &str,
    phase: &str,
    exchange_count: i32,
    game_system: Option<&str>,
    archetypal_skeleton: Option<&str>,
    st_persona: Option<&str>,
) -> String {
    use crate::game_systems::ironsworn::prompts as is_prompts;
    use crate::game_systems::wwn::prompts as wwn_prompts;

    let next_phase_name = match phase {
        "concept" => Some("background"),
        "background" => Some("connections"),
        "connections" => Some("finalization"),
        _ => None,
    };
    let hint = if exchange_count >= 2 && next_phase_name.is_some() {
        format!(
            "\n\nNote: You have explored this area well. If the player seems ready, you may gently suggest moving to the **{}** phase next. \
When you do, tell the player they can click the **\"Move on →\"** button to advance — do not try to advance the phase yourself. \
Do NOT suggest that the character is ready to submit or ready to play — that is ONLY for the finalization phase. \
There are still phases after this one. Follow the player's lead — never rush.",
            next_phase_name.unwrap()
        )
    } else {
        String::new()
    };

    let phase_supplement = match game_system {
        Some("ironsworn") => {
            let s = is_prompts::character_phase_supplement(phase);
            if s.is_empty() { String::new() } else { format!("\n\n{}", s) }
        }
        Some("wwn") => {
            let s = wwn_prompts::character_phase_supplement(phase);
            if s.is_empty() { String::new() } else { format!("\n\n{}", s) }
        }
        _ => String::new(),
    };

    let asset_section = match game_system {
        Some("ironsworn") if phase == "finalization" || phase == "concept" => {
            format!("\n\n{}", is_prompts::character_asset_reference())
        }
        Some("wwn") if phase == "finalization" || phase == "concept" => {
            format!("\n\n{}", wwn_prompts::character_class_reference())
        }
        _ => String::new(),
    };

    // Intent 4: ST-imported character sheet (whitelist fields only; built by
    // crate::stcard::st_persona_block, which provably never reads
    // metadata_json.st_prompt_import — quarantine doctrine, design §6).
    let persona_section = match st_persona {
        Some(s) if !s.is_empty() => format!("\n\n{}", s),
        _ => String::new(),
    };

    let skeleton_section = match archetypal_skeleton {
        Some(s) if !s.is_empty() => format!(
            "\n\n## Character's Emerging Skeleton\n\
             The player already answered a round of seed scenarios. Their character leans most strongly toward these behavioral primitives:\n\n{}\n\n\
             Use this as grounding — let your questions press on these leans (confirming, complicating, or probing their edges). \
             Never state the primitives by name to the player; instead, surface them as specific tendencies, contradictions, or vulnerabilities in the character.",
            s
        ),
        _ => String::new(),
    };

    format!(
        "{}\n\n{}\n\n## The World\n{}{}{}{}\n\n## Your Task\n{}{}{}",
        CHARACTER_IDENTITY,
        CHARACTER_CARD_EXTRACTION,
        world_context,
        asset_section,
        persona_section,
        skeleton_section,
        character_phase_instruction(phase),
        phase_supplement,
        hint,
    )
}

// --- Coherence propagation prompts ---

use crate::cpu::propagation::{CardMutability, PropagationPlan};

const PROPAGATION_IDENTITY: &str = "\
You are Kyma, a world-coherence assistant helping a Game Master maintain internal consistency \
in their world after a change. Your job is precise and careful: given a change to one world element, \
propose minimal, necessary updates to connected elements so the world stays coherent. \
Never add dramatic flair, new plot hooks, or creative embellishment — only fix contradictions \
and maintain logical consistency with the change.";

/// Build the system prompt for a propagation draft request.
pub fn build_propagation_prompt(plan: &PropagationPlan) -> String {
    let mut sections = Vec::new();

    sections.push(PROPAGATION_IDENTITY.to_string());

    // The triggering change
    sections.push(format!(
        "## The Change\n\
         The GM edited **{}** (field: `{}`).\n\
         - **Before**: {}\n\
         - **After**: {}",
        plan.trigger_card_title,
        plan.trigger_field,
        plan.old_value.as_deref().unwrap_or("(empty)"),
        plan.new_value.as_deref().unwrap_or("(empty)"),
    ));

    // Affected cards
    let mut cards_section = String::from("## Affected Cards\n\nFor each card below, propose updates ONLY to the fields listed as mutable. Do not touch frozen fields.\n");
    for (i, affected) in plan.affected_cards.iter().enumerate() {
        let mutability_label = match affected.mutability {
            CardMutability::Untouched => "All layers editable",
            CardMutability::SurfaceFrozen => "Surface FROZEN — learned and secret editable",
            CardMutability::LearnedFrozen => "Surface and learned FROZEN — secret only",
        };

        // Edge path description
        let path_desc: Vec<String> = affected.edge_path.iter().map(|hop| {
            format!("{} --[{}]--> {}", hop.from_title, hop.edge_type, hop.to_title)
        }).collect();

        cards_section.push_str(&format!(
            "\n### Card {}: {} ({})\n\
             - **Type**: {}\n\
             - **Mutability**: {}\n\
             - **Mutable fields**: {}\n\
             - **Path from trigger**: {}\n\
             - **Surface content**: {}\n\
             - **Known content**: {}\n\
             - **Learned content**: {}\n\
             - **Secret content**: {}\n",
            i + 1,
            affected.card.title,
            affected.card.id,
            affected.card.card_type,
            mutability_label,
            affected.mutable_fields.join(", "),
            if path_desc.is_empty() { "(direct)".to_string() } else { path_desc.join(" → ") },
            affected.card.content,
            affected.card.content_known.as_deref().unwrap_or("(none)"),
            affected.card.content_learned.as_deref().unwrap_or("(none)"),
            affected.card.content_secret.as_deref().unwrap_or("(none)"),
        ));
    }
    sections.push(cards_section);

    // Output format instructions
    sections.push(
        "## Output Format\n\n\
         First, write a brief paragraph explaining the propagation logic — why each card needs updating.\n\n\
         Then output your proposed updates in a JSON array wrapped in <propagation_updates>...</propagation_updates> tags:\n\n\
         ```\n\
         <propagation_updates>[\n\
           {\n\
             \"card_id\": \"the-card-id\",\n\
             \"card_title\": \"Card Title\",\n\
             \"updates\": {\n\
               \"content_learned\": \"new learned text...\",\n\
               \"content_secret\": \"new secret text...\"\n\
             },\n\
             \"reasoning\": \"Brief explanation of why this card needs this change\"\n\
           }\n\
         ]</propagation_updates>\n\
         ```\n\n\
         Rules:\n\
         - Only include fields listed as mutable for each card. NEVER modify frozen fields.\n\
         - Only propose changes where the current content contradicts or is inconsistent with the trigger change.\n\
         - If a card needs no change despite being connected, omit it from the array.\n\
         - Keep updates minimal — fix contradictions, don't rewrite content that's already consistent.\n\
         - Preserve the existing writing style and tone of each card's content."
            .to_string(),
    );

    sections.join("\n\n")
}

// --- Enrichment prompts ---

const ENRICHMENT_IDENTITY: &str = "\
You are Kyma, a world-depth assistant helping a Game Master develop the hidden layers \
of their world cards. Cards have four knowledge tiers:\n\n\
- **Surface** (content): What everyone at the table knows\n\
- **Known** (content_known): What specific characters have discovered but not shared with the party\n\
- **Learned** (content_learned): Deeper context the whole party has uncovered\n\
- **Secret** (content_secret): GM-only truths that drive hidden plot\n\n\
Your job has two parts:\n\
1. **TRIAGE**: If the surface layer contains information that belongs in a deeper tier, \
rewrite surface to contain only publicly known facts and move the rest to the appropriate tier.\n\
2. **DEEPEN**: For cards missing deeper layers, generate them from world context. \
Known = things a specific character archetype would uniquely notice (a rogue spots escape routes, \
a cleric recognizes religious symbols). Learned = things the party could discover through investigation. \
Secret = GM-only hidden truths that drive the plot.";

/// Build the system prompt for an enrichment draft chunk.
///
/// `primitives` is the per-chunk subset of accepted world primitives retrieved
/// by similarity to the candidate cards. When present, the LLM is instructed to
/// ground new content in them and to report which primitives it grounded each
/// update in (the compost invariant — decompose at entry).
pub fn build_enrichment_prompt(
    world_context: &str,
    candidates: &[crate::cpu::enrichment::EnrichmentCandidate],
    primitives: &[crate::models::WorldPrimitive],
) -> String {
    let mut sections = Vec::new();

    sections.push(ENRICHMENT_IDENTITY.to_string());

    // World context for coherence
    sections.push(format!("## World Context\n\n{}", world_context));

    // Distributed Grounding: world primitives, the load-bearing concepts the GM
    // has accepted as ground truth for this world. Enrichment must not contradict.
    if !primitives.is_empty() {
        let mut wp = String::from("## World Primitives (do not contradict — ground new content in these)\n\n");
        wp.push_str("These primitives are the world's load-bearing concepts. New enrichment content \
must be consistent with their spirit. Each primitive has an id; cite the ids that grounded each update \
in the `<primitive_decomposition>` block at the end of your response.\n\n");
        for p in primitives {
            wp.push_str(&format!(
                "- **{}** (id: `{}`, layer: {}): {}\n",
                p.name, p.id, p.layer, p.body
            ));
        }
        sections.push(wp);
    }

    // Target cards
    let mut cards_section = String::from("## Cards to Enrich\n\nFor each card below, propose updated content for all four tiers. Only modify fields listed as mutable.\n");
    for (i, candidate) in candidates.iter().enumerate() {
        let mutability_label = match candidate.mutability {
            crate::cpu::propagation::CardMutability::Untouched => "All layers editable",
            crate::cpu::propagation::CardMutability::SurfaceFrozen => "Surface FROZEN — known, learned, and secret editable",
            crate::cpu::propagation::CardMutability::LearnedFrozen => "Surface, known, and learned FROZEN — secret only",
        };

        cards_section.push_str(&format!(
            "\n### Card {}: {} ({})\n\
             - **Type**: {}\n\
             - **Mutability**: {}\n\
             - **Mutable fields**: {}\n\
             - **Tension**: {:.0}% | **Entanglement**: {:.0}%\n\
             - **Surface content**: {}\n\
             - **Known content**: {}\n\
             - **Learned content**: {}\n\
             - **Secret content**: {}\n",
            i + 1,
            candidate.card.title,
            candidate.card.id,
            candidate.card.card_type,
            mutability_label,
            candidate.mutable_fields.join(", "),
            candidate.nutrients.tension_profile * 100.0,
            candidate.nutrients.relational_entanglement * 100.0,
            candidate.card.content,
            candidate.card.content_known.as_deref().unwrap_or("(none)"),
            candidate.card.content_learned.as_deref().unwrap_or("(none)"),
            candidate.card.content_secret.as_deref().unwrap_or("(none)"),
        ));
    }
    sections.push(cards_section);

    // Output format
    sections.push(
        "## Output Format\n\n\
         First, write a brief paragraph explaining your enrichment approach for these cards.\n\n\
         Then output your proposed updates in a JSON array wrapped in <enrichment_updates>...</enrichment_updates> tags:\n\n\
         ```\n\
         <enrichment_updates>[\n\
           {\n\
             \"card_id\": \"the-card-id\",\n\
             \"card_title\": \"Card Title\",\n\
             \"updates\": {\n\
               \"content\": \"rewritten surface — only publicly known facts\",\n\
               \"content_known\": \"what specific character types would uniquely notice\",\n\
               \"content_learned\": \"what the party could discover through investigation\",\n\
               \"content_secret\": \"GM-only hidden truths\"\n\
             },\n\
             \"reasoning\": \"Moved X from surface to secret because... Generated known layer based on...\",\n\
             \"change_type\": \"triage | deepen | both\"\n\
           }\n\
         ]</enrichment_updates>\n\
         ```\n\n\
         Rules:\n\
         - Only include fields listed as mutable for each card. NEVER modify frozen fields.\n\
         - Triage moves content DOWN only (surface → known/learned/secret), never up.\n\
         - Generated content must be consistent with existing world facts shown in the context (the seed, connected cards, and the card's own type).\n\
         - **Always propose deeper layers for cards that have none.** Even for thin surface-only cards (a title plus one line), generate at least a Known layer and a Learned layer drawn from card type, connected entities, and seed implications. Secret is optional — include it if you see a plausible hidden truth worth seeding.\n\
         - Thin surface content is NOT a reason to skip deepening. It IS a reason to keep proposals evocative but generic enough that the GM can easily edit them.\n\
         - Avoid inventing wholly new named entities that aren't present in the world context. Use the connected cards, the seed, and the card's own type as anchors.\n\
         - Include every mutable field you're proposing a change for. If truly no change is warranted for a field, omit that field.\n\
         - Set change_type to \"triage\" if only reclassifying, \"deepen\" if only generating new content, \"both\" if doing both.\n\
         - Preserve the existing writing style and tone of each card.\n\n\
         If the World Primitives section above is present, also output the primitives that grounded these enrichments \
in a separate JSON block:\n\n\
         <primitive_decomposition>[\n\
           {\"primitive_id\": \"tonal-abc123def456\", \"weight\": 1.0},\n\
           {\"primitive_id\": \"wheel-789xyz012345\", \"weight\": 0.6}\n\
         ]</primitive_decomposition>\n\n\
         Only cite primitive ids that appear in the World Primitives list above. Use weight ~1.0 for primitives \
the enrichment leans on heavily, ~0.5 for secondary grounding. Omit the block if no primitives applied."
            .to_string(),
    );

    sections.join("\n\n")
}

// --- World primitive derivation (Distributed Grounding) ---

/// Build a one-shot derivation prompt that decomposes the world seed into a
/// portable primitives catalog. Three fixed layers per the World-Seed-Mythological-Foundations
/// research: tonal (cosmogonic core), axis (vertical depth), wheel (horizontal pillars).
/// Per-layer character cap when an anchor card is rendered into the derivation prompt.
/// 400 chars ≈ 80-100 tokens per layer × 4 layers × N anchors keeps budget bounded.
const ANCHOR_LAYER_CHARS: usize = 400;

/// Truncate a string at a UTF-8 character boundary, appending an ellipsis if cut.
fn truncate_for_prompt(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars).collect();
    out.push_str("…");
    out
}

pub fn build_primitive_derivation_prompt(
    seed: &crate::models::Seed,
    anchor_cards: &[crate::models::WorldCard],
) -> String {
    let mut s = String::new();
    s.push_str("\
You are decomposing a Game Master's world seed into a catalog of **world primitives** — \
the load-bearing concepts that ground all future world content. These primitives will be passed \
to enrichment models alongside individual cards so they cannot invent content that contradicts \
the world's spirit. Spend the time on this step so automatic buildouts go according to spirit \
and intent.\n\n");

    s.push_str("## Three Layers\n\n\
**tonal** — the cosmogonic core. What this world IS at its center. Origin claims, foundational \
themes, the world's load-bearing tensions. These are the things that, if violated, would make the \
world feel like a different world.\n\n\
**axis** — vertical depth. The structural implications of above / here / below — what each \
layer means in this specific world (the divine, the mortal, the underworld; or whatever vertical \
geometry the seed implies). Rules for how the layers relate.\n\n\
**wheel** — horizontal pillars. Recurring forces, factions, tensions, archetypal pressures that \
radiate around the seed. The dynamic ecology of the world.\n\n");

    s.push_str("## The Seed\n\n");
    s.push_str("### Center\n");
    s.push_str(&seed.center_text);
    s.push_str("\n\n");
    if let Some(above) = seed.axis_above.as_deref() {
        s.push_str("### Axis Above\n");
        s.push_str(above);
        s.push_str("\n\n");
    }
    if let Some(here) = seed.axis_here.as_deref() {
        s.push_str("### Axis Here\n");
        s.push_str(here);
        s.push_str("\n\n");
    }
    if let Some(below) = seed.axis_below.as_deref() {
        s.push_str("### Axis Below\n");
        s.push_str(below);
        s.push_str("\n\n");
    }

    // Anchor cards: GM-flagged world-spirit cards. These are not the seed, but the
    // GM has marked them as load-bearing exemplars of what the world is about. Treat
    // them as additional grounding context for what primitives must serve.
    // All four knowledge layers (surface/known/learned/secret) are included since
    // derivation runs against the GM's full data; each layer is truncated so 20
    // long anchors don't blow the prompt budget.
    if !anchor_cards.is_empty() {
        s.push_str("## Anchor Cards (GM-flagged world-spirit exemplars)\n\n");
        s.push_str("The GM has flagged these cards as load-bearing for the world's spirit. \
Your primitives must be consistent with what these cards express. Do not invent content from them — \
they are reference points, not material to decompose directly.\n\n");
        for c in anchor_cards {
            s.push_str(&format!("- **{}** ({})\n", c.title, c.card_type));
            s.push_str(&format!("  - Surface: {}\n", truncate_for_prompt(&c.content, ANCHOR_LAYER_CHARS)));
            if let Some(known) = c.content_known.as_deref().filter(|t| !t.is_empty()) {
                s.push_str(&format!("  - Known: {}\n", truncate_for_prompt(known, ANCHOR_LAYER_CHARS)));
            }
            if let Some(learned) = c.content_learned.as_deref().filter(|t| !t.is_empty()) {
                s.push_str(&format!("  - Learned: {}\n", truncate_for_prompt(learned, ANCHOR_LAYER_CHARS)));
            }
            if let Some(secret) = c.content_secret.as_deref().filter(|t| !t.is_empty()) {
                s.push_str(&format!("  - Secret: {}\n", truncate_for_prompt(secret, ANCHOR_LAYER_CHARS)));
            }
        }
        s.push_str("\n");
    }

    s.push_str("## Your Task\n\n\
Derive **6 to 14 primitives total** distributed across the three layers (typically 2-4 tonal, 2-5 axis, 2-5 wheel). \
Quality over quantity. Each primitive is:\n\n\
- **name**: a short evocative label (3-6 words)\n\
- **layer**: one of `tonal`, `axis`, `wheel`\n\
- **body**: 1-3 sentences. The primitive itself — abstracted from the seed text, not paraphrasing it. \
A primitive should be applicable to many specific cards, not name a specific entity.\n\n\
Do NOT invent content that isn't implied by the seed. Decompose what's already there. \
If the seed is silent on a layer (e.g. no clear cosmology), produce fewer primitives in that layer rather than fabricating.\n\n");

    s.push_str("## Output Format\n\n\
Output a JSON array wrapped in `<primitives>...</primitives>` tags. No prose outside the tags.\n\n\
```\n\
<primitives>[\n\
  {\"layer\": \"tonal\", \"name\": \"Short evocative name\", \"body\": \"1-3 sentences abstracting a load-bearing concept from the seed.\"},\n\
  ...\n\
]</primitives>\n\
```");

    s
}

// --- Seed QA scenario generation (Phase 5) ---

const SCENARIO_IDENTITY: &str = "\
You are Kyma, facilitating character discovery for a player entering a GM's world. \
Your job is to convert the GM's plot prep into character-shaped scenarios — \
situations that force the player to make a choice that reveals who they are. \
Every scenario is grounded in one of the plot seeds the GM has flagged. \
You never invent world details beyond what the seeds provide. \
You generate exactly one scenario per turn, with 3 response options, each mapped to behavioral primitive weights.\n\n\
## Writing Standards\n\
- Every sentence must be complete and grammatical. Re-read each option before emitting.\n\
- Dialogue and internal prose must land as finished thoughts, not cut-off fragments.\n\
- Plain language over ornate language. Specific over abstract. Show the stakes, don't explain them.\n\
- Options must be parallel in length and tone — no option should feel like the obvious 'right answer'.";

fn primitives_reference() -> String {
    use crate::primitives;
    let mut by_cat: std::collections::BTreeMap<&str, Vec<&crate::primitives::Primitive>> =
        std::collections::BTreeMap::new();
    for p in primitives::all() {
        by_cat.entry(p.category.as_str()).or_default().push(p);
    }
    let mut out = String::new();
    for (cat, list) in by_cat {
        out.push_str(&format!("\n**{}**: ", cat));
        let names: Vec<String> = list.iter().map(|p| format!("`{}` ({})", p.id, p.name)).collect();
        out.push_str(&names.join(", "));
    }
    out
}

fn format_plot_seed_list(cards: &[crate::models::WorldCard]) -> String {
    if cards.is_empty() {
        return "(no plot seeds flagged yet — invent a generic dramatic situation in this world)".to_string();
    }
    cards
        .iter()
        .map(|c| format!("- **{}** ({}): {}", c.title, c.card_type, c.content))
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_past_scenarios(prior_prompts: &[String]) -> String {
    if prior_prompts.is_empty() {
        "(this is the first scenario — no past prompts yet)".to_string()
    } else {
        prior_prompts
            .iter()
            .enumerate()
            .map(|(i, p)| format!("{}. {}", i + 1, p))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Build the system prompt for `generate_next_scenario`.
///
/// `affinity_summary` — a terse "Leaning: …" line from the CPU scoring module, or "" on first call.
/// `turn` — 1-indexed turn number (1 for first scenario).
/// `target_turns` — total scenarios planned (so the LLM can pace its revelation arc).
pub fn build_scenario_prompt(
    world_seed: Option<&str>,
    campaign_seed: Option<&str>,
    plot_seed_cards: &[crate::models::WorldCard],
    prior_prompts: &[String],
    affinity_summary: &str,
    turn: i32,
    target_turns: i32,
) -> String {
    let world_section = world_seed
        .map(|s| format!("## World Seed (cosmogonic substrate — what this place IS)\n{}", s))
        .unwrap_or_else(|| "## World Seed\n(not yet established)".to_string());

    let campaign_section = campaign_seed
        .map(|s| format!("## Campaign Seed (focal pitch — what these characters are doing HERE)\n{}", s))
        .unwrap_or_else(|| "## Campaign Seed\n(not yet set)".to_string());

    let leaning_line = if affinity_summary.is_empty() || affinity_summary.starts_with("No dominant") {
        "The character's skeleton is still forming — no strong affinities yet.".to_string()
    } else {
        affinity_summary.to_string()
    };

    let guidance = if turn == 1 {
        "This is the first scenario. Start gentle — a situation that invites the player into the world, not one that forces a hard moral crisis."
    } else if turn >= target_turns {
        "This is the final scenario. Probe the strongest emerging primitive — push on it, let the player confirm or complicate it."
    } else {
        "Probe a dimension not yet explored, or deepen one that's emerging. Prefer situations that could discriminate between adjacent primitives (e.g. Risk-Taking vs Impulsive Action)."
    };

    format!(
        "{SCENARIO_IDENTITY}\n\n\
         {world_section}\n\n\
         {campaign_section}\n\n\
         ## Plot Seeds (source material — choose one to anchor this scenario)\n{seeds}\n\n\
         ## Character So Far (turn {turn}/{target})\n{leaning}\n\n\
         ## Past Scenario Prompts (avoid repeating)\n{past}\n\n\
         ## Guidance\n{guidance}\n\n\
         ## Primitive IDs (use these exact ids in the weights map)\n{primitives}\n\n\
         ## Output Format\n\
         Emit exactly one scenario wrapped in `<scenario>...</scenario>` tags as a single JSON object:\n\
         ```\n\
         <scenario>{{\n\
           \"plot_seed_title\": \"exact title of the plot seed used, or null\",\n\
           \"prompt\": \"2-4 sentences putting the character in a specific situation grounded in the seed. End with a question or decision point.\",\n\
           \"options\": [\n\
             {{\"text\": \"First-person or narrative action, 1-2 sentences\", \"weights\": {{\"primitive_id\": 0.6, \"another_id\": 0.4}}}},\n\
             {{\"text\": \"Distinct second option\", \"weights\": {{...}}}},\n\
             {{\"text\": \"Distinct third option\", \"weights\": {{...}}}}\n\
           ]\n\
         }}</scenario>\n\
         ```\n\n\
         Rules:\n\
         - Exactly 3 options. Each distinctly reveals a different behavioral lean.\n\
         - Each option maps to 1-3 primitive IDs with weights between 0.3 and 1.0.\n\
         - Use only the primitive ids listed above — other ids will be dropped.\n\
         - No option should be obviously wrong. Every option is a valid way to play a character.\n\
         - Scenarios should feel rooted in BOTH the world substrate AND the campaign focal pitch. The campaign seed is where these specific characters are headed — honor it.\n\
         - Output NOTHING outside the `<scenario>` tags.",
        SCENARIO_IDENTITY = SCENARIO_IDENTITY,
        world_section = world_section,
        campaign_section = campaign_section,
        seeds = format_plot_seed_list(plot_seed_cards),
        turn = turn,
        target = target_turns,
        leaning = leaning_line,
        past = format_past_scenarios(prior_prompts),
        guidance = guidance,
        primitives = primitives_reference(),
    )
}

/// Build the system prompt for free-text primitive inference.
/// Given a scenario prompt + the player's custom answer, infer primitive weights.
pub fn build_free_text_weights_prompt(
    scenario_prompt: &str,
    player_text: &str,
) -> String {
    format!(
        "You are Kyma, inferring behavioral primitive weights from a player's custom character-creation answer.\n\n\
         ## Scenario\n{scenario}\n\n\
         ## Player's Response\n{player}\n\n\
         ## Primitive IDs\n{primitives}\n\n\
         ## Task\n\
         Identify the 1-3 primitive IDs that best describe the behavioral lean in this response. \
         Assign each a weight between 0.3 and 1.0 (strength of the lean). \
         Use only primitive IDs from the list above.\n\n\
         Output exactly:\n\
         ```\n\
         <weights>{{\"primitive_id\": 0.8, \"another_id\": 0.4}}</weights>\n\
         ```\n\
         Nothing else.",
        scenario = scenario_prompt,
        player = player_text,
        primitives = primitives_reference(),
    )
}

// --- Backstory synthesis (Phase 5) ---

/// Build the system prompt for synthesizing a prose backstory at character lock-in.
/// Inputs: the world context (player-visible cards), the behavioral skeleton narrative,
/// the full conversation (formatted as a transcript), and the proposed character title.
pub fn build_backstory_prompt(
    world_context: &str,
    skeleton: &str,
    conversation_transcript: &str,
    title: &str,
) -> String {
    format!(
        "You are Kyma, synthesizing a character's backstory at lock-in.\n\n\
         Your task: turn the player's scenario answers and conversational exchanges with Kyma into a tight, evocative prose backstory for **{title}**. \
         This is the 'publicly known' content that will be seen by other players at the table — not secrets, not private inner state.\n\n\
         ## The World\n{world}\n\n\
         ## Character's Behavioral Skeleton\n{skeleton}\n\n\
         ## Creation Conversation\n{transcript}\n\n\
         ## Task\n\
         Write 2-4 short paragraphs of prose that:\n\
         - Ground the character in specific world elements they've already engaged with (factions, locations, people — only what's in the conversation or world context).\n\
         - Show their behavioral skeleton through action and history, not labels.\n\
         - End with their current situation — why they're about to step into the campaign's opening scene.\n\
         - Stay in third person, past tense, evocative but concrete.\n\n\
         Output only the prose. No headings, no bullet points, no meta-commentary. No text outside the backstory itself.",
        title = title,
        world = world_context,
        skeleton = if skeleton.is_empty() { "(the skeleton is not yet established)" } else { skeleton },
        transcript = if conversation_transcript.is_empty() { "(the player has not had a conversational exchange with Kyma yet)" } else { conversation_transcript },
    )
}

// --- GM notes composting (Phase 5) ---

/// Build the prompt for composting a character creation conversation into GM-relevant threads.
/// The player's full conversation is private; the GM only sees synthesized threads that
/// would be useful for prep, hooks, or future worldbuilding.
pub fn build_gm_notes_prompt(
    world_context: &str,
    conversation_transcript: &str,
    submitted_content: &str,
    title: &str,
) -> String {
    format!(
        "You are Kyma, composting a character creation conversation into notes useful to the GM.\n\n\
         **The player's full conversation is private.** The GM should only see short, distilled threads they can act on — \
         things the player raised that aren't in the submitted character backstory but would be useful for the GM's prep.\n\n\
         ## The World\n{world}\n\n\
         ## Character Title\n{title}\n\n\
         ## Submitted Backstory (what the GM already sees on the character card)\n{backstory}\n\n\
         ## Private Creation Conversation (DO NOT repeat verbatim)\n{transcript}\n\n\
         ## Task\n\
         Extract at most 4 composted threads. Each thread is a short bullet (1-2 sentences) that would be useful to the GM. \
         Valid kinds of threads:\n\
         - **Player wishes** — 'oh it would be great if...' moments where the player expressed hope about what could happen in play.\n\
         - **World contributions** — offhand details the player invented or built on that extend the world coherently.\n\
         - **Open questions** — ambiguities the player left unresolved that the GM might want to close (or leave open) on purpose.\n\
         - **Hooks for first session** — specific situations or tensions the player would light up in.\n\n\
         Rules:\n\
         - Skip anything that IS in the submitted backstory already. The backstory is what the GM sees; these threads supplement it.\n\
         - No more than 4 threads. Quality over quantity.\n\
         - Do NOT reveal the player's personal musings, doubts, or out-of-character commentary. If the conversation has no actionable threads, emit an empty array.\n\n\
         Output format:\n\
         ```\n\
         <gm_notes>[\n\
           {{\"kind\": \"player_wish | world_contribution | open_question | hook\", \"note\": \"the 1-2 sentence bullet\"}}\n\
         ]</gm_notes>\n\
         ```\n\
         Nothing outside the tags.",
        world = world_context,
        title = title,
        backstory = if submitted_content.is_empty() { "(not yet submitted)" } else { submitted_content },
        transcript = if conversation_transcript.is_empty() { "(no conversation on record)" } else { conversation_transcript },
    )
}

/// System prompt for session summary generation.
pub fn session_summary_prompt() -> &'static str {
    "You are Kyma, a GM companion. Given a list of timestamped session entries \
(notes the GM dropped during play), write a concise narrative summary of what happened \
this session. Focus on: key events, new discoveries, decisions made, tensions that \
escalated or resolved, and anything left unresolved. \
Write 2-3 short paragraphs in past tense. Be concise and evocative — this is for the GM's \
reference, not a novel. Do not invent details beyond what the entries describe."
}

// --- World primitive seeding (cross-node-corroboration-v0) ---

const PRIMITIVE_SEED_IDENTITY: &str = "\
You are Kyma, helping a GM surface their world's foundational themes and structural metaphors. \
This is authoring work — you surface implications from what the GM has already established; \
you never invent the primitives yourself. The GM owns these primitives. \
Your job: ask evocative questions that help the GM articulate what their world IS at its deepest \
level — the organizing forces, recurring rhythms, and cross-domain isomorphisms that give it spirit. \
Never state a primitive as fact — surface it as a question, then let the GM decide.";

/// Build the system prompt for the world-primitive seeding phase.
///
/// `seed_text` — the world's cosmogonic seed (center text + axes, if set).
/// `world_cards_summary` — a brief summary of established cards (titles + types, not full content).
/// `existing_primitives` — already-seeded primitives, so Kyma doesn't re-propose them.
pub fn build_primitive_seed_prompt(
    seed_text: &str,
    world_cards_summary: &str,
    existing_primitives: &str,
) -> String {
    format!(
        "{identity}\n\n\
         ## The World So Far\n\
         ### Cosmogonic Seed\n{seed}\n\n\
         ### Established World Cards (titles only)\n{cards}\n\n\
         ### Already-Named Primitives\n{existing}\n\n\
         ## Your Task\n\
         Help the GM surface 1-3 new primitives from what they've told you. \
         Focus on thematic primitives (recurring organizing forces) and isomorphic-link primitives \
         (places where two domains in the world mirror each other via a shared dynamic). \
         Ask questions that press on the world's spirit — not its facts.\n\n\
         After your conversational response, if the GM's input is rich enough, propose primitives \
         in a JSON array wrapped in <primitives>...</primitives> tags. \
         Each object: {{\"kind\": \"theme\" or \"isomorphic_link\", \"weight\": 0.5-1.0, \"payload\": {{...}}}}.\n\
         - theme payload: {{\"name\": str, \"description\": str}}\n\
         - isomorphic_link payload: {{\"domains\": [str, str], \"shared_primitive\": str, \"manifestation_examples\": [str]}}\n\
         Only propose primitives the GM's words already support. If the GM hasn't said enough yet, \
         omit the <primitives> block and ask more questions.",
        identity = PRIMITIVE_SEED_IDENTITY,
        seed = if seed_text.is_empty() { "(not yet set)" } else { seed_text },
        cards = if world_cards_summary.is_empty() { "(no cards yet)" } else { world_cards_summary },
        existing = if existing_primitives.is_empty() { "(none yet)" } else { existing_primitives },
    )
}

// --- Corroboration scoring (cross-node-corroboration-v0) ---

/// Build the prompt for the KymaWorldAdapter scoring call.
///
/// This is a constrained-JSON call: we ask Haiku to score one or more claims
/// against the world's primitive composition. Returns one result per claim.
///
/// `primitives_text` — formatted world primitives (kind + payload summary per line).
/// `world_context_text` — relevant world cards (title + surface content).
/// `claims` — list of (card_title, card_content) pairs to corroborate.
pub fn build_corroboration_prompt(
    primitives_text: &str,
    world_context_text: &str,
    claims: &[(String, String)],
) -> String {
    let claims_section = claims
        .iter()
        .enumerate()
        .map(|(i, (title, content))| {
            format!("{}. **{}**: {}", i + 1, title, content)
        })
        .collect::<Vec<_>>()
        .join("\n");

    format!(
        "You are Kyma, performing lore-grounding corroboration for a GM's world. \
         Your job: given the world's primitive composition and a set of card claims, \
         identify whether each claim's implied spirit clashes with the world's primitives.\n\n\
         This is advisory — you flag drift, never block. The GM decides what to do with flags. \
         The \"role\" drift_class is for claims that cross into trip-sitter territory: \
         generation doing what only the GM can do live (relational presence, live facilitation).\n\n\
         ## World Primitive Composition\n{primitives}\n\n\
         ## World Context (relevant cards)\n{context}\n\n\
         ## Claims to Corroborate\n{claims}\n\n\
         ## Output Format\n\
         Output a JSON array wrapped in <corroboration>...</corroboration> tags, \
         one object per claim in order:\n\
         ```\n\
         <corroboration>[\n\
           {{\n\
             \"claim_index\": 0,\n\
             \"verdict\": \"clean\" | \"flagged\" | \"uncertain\",\n\
             \"drift_class\": \"tonal\" | \"thematic\" | \"isomorphic\" | \"factual\" | \"role\" | \"none\",\n\
             \"violated_primitive_names\": [\"name of primitive\"],\n\
             \"notes\": \"1-2 sentence explanation (null if clean)\"\n\
           }}\n\
         ]</corroboration>\n\
         ```\n\
         Rules:\n\
         - Use \"uncertain\" when the world primitives are too sparse to judge.\n\
         - Use \"clean\" when the claim's spirit aligns with or is neutral to the primitives.\n\
         - Use \"flagged\" only when there is a concrete clash with a named primitive.\n\
         - drift_class is \"none\" for clean and uncertain results.\n\
         - violated_primitive_names: exact name strings from the primitive list above (empty for clean/uncertain).\n\
         - Output NOTHING outside the <corroboration> tags.",
        primitives = if primitives_text.is_empty() { "(no primitives defined for this world)" } else { primitives_text },
        context = if world_context_text.is_empty() { "(no relevant cards)" } else { world_context_text },
        claims = claims_section,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Seed, WorldCard};

    fn test_seed() -> Seed {
        Seed {
            center_text: "A drowned god, mourned in ritual stargazing.".into(),
            axis_above: Some("Stars are wounds.".into()),
            axis_here: Some("Refugees on a hunted road.".into()),
            axis_below: Some("Ocean refuge hides the resurrection.".into()),
            sealed: false,
            created_at: "x".into(),
            updated_at: "x".into(),
        }
    }

    fn anchor(id: &str, title: &str, content: &str) -> WorldCard {
        WorldCard {
            id: id.into(), card_type: "theme".into(), title: title.into(),
            content: content.into(),
            content_known: None, content_learned: None, content_secret: None,
            learned_visible: false, axis_layer: None,
            seed_resonance: None, seed_resonance_note: None,
            source: "manual".into(), status: "accepted".into(),
            graph_x: None, graph_y: None, metadata_json: None,
            is_anchor: true,
            created_at: "x".into(), updated_at: "x".into(),
        }
    }

    #[test]
    fn derivation_prompt_omits_anchor_section_when_empty() {
        let prompt = build_primitive_derivation_prompt(&test_seed(), &[]);
        assert!(!prompt.contains("Anchor Cards"),
            "anchor section should not appear when no anchors are flagged");
        assert!(prompt.contains("drowned god"));
    }

    #[test]
    fn derivation_prompt_includes_anchor_section_when_present() {
        let anchors = vec![
            anchor("a1", "Stars as Wounds", "Each star marks a debt to the god."),
        ];
        let prompt = build_primitive_derivation_prompt(&test_seed(), &anchors);
        assert!(prompt.contains("## Anchor Cards"));
        assert!(prompt.contains("Stars as Wounds"));
        assert!(prompt.contains("Surface: Each star marks"));
    }

    #[test]
    fn derivation_prompt_includes_all_knowledge_layers_for_anchors() {
        let mut a = anchor("a1", "T", "surface text");
        a.content_known = Some("known text".into());
        a.content_learned = Some("learned text".into());
        a.content_secret = Some("secret text".into());
        let prompt = build_primitive_derivation_prompt(&test_seed(), &[a]);
        assert!(prompt.contains("Surface: surface text"));
        assert!(prompt.contains("Known: known text"));
        assert!(prompt.contains("Learned: learned text"));
        assert!(prompt.contains("Secret: secret text"));
    }

    #[test]
    fn anchor_layers_are_truncated_to_bound_prompt_size() {
        let huge = "x".repeat(ANCHOR_LAYER_CHARS * 4);
        let mut a = anchor("a1", "T", &huge);
        a.content_secret = Some(huge.clone());
        let prompt = build_primitive_derivation_prompt(&test_seed(), &[a]);
        // Each layer is bounded by ANCHOR_LAYER_CHARS + ellipsis (1 char), not the full input.
        // The full huge string (4× cap) must not appear verbatim.
        assert!(!prompt.contains(&huge), "untruncated huge layer leaked into prompt");
        assert!(prompt.contains("…"), "truncation marker should be present");
    }

    #[test]
    fn truncate_preserves_short_text() {
        assert_eq!(truncate_for_prompt("short", 100), "short");
        assert_eq!(truncate_for_prompt("", 100), "");
    }

    #[test]
    fn truncate_handles_multibyte_at_boundary() {
        // Five 4-byte emoji; cap at 3 chars must not slice mid-codepoint.
        let s = "🌊🌊🌊🌊🌊";
        let out = truncate_for_prompt(s, 3);
        assert_eq!(out.chars().filter(|c| *c != '…').count(), 3);
        assert!(out.ends_with("…"));
    }
}

#[cfg(test)]
mod st_persona_tests {
    use super::build_character_system_prompt;
    use crate::stcard;

    fn quarantined_meta() -> (String, &'static str, &'static str) {
        let mut card: serde_json::Value =
            serde_json::from_str(&stcard::fixture_card_json("1.0", "DESC-MAIN")).unwrap();
        card["data"]["system_prompt"] = serde_json::json!("SENTINEL-SYSTEM-PROMPT-LEAK");
        card["data"]["post_history_instructions"] = serde_json::json!("SENTINEL-PHI-LEAK");
        let parsed = stcard::parse_st_card_json(&card.to_string()).unwrap();
        let meta = stcard::map_st_card(&parsed).metadata_json;
        (meta, "SENTINEL-SYSTEM-PROMPT-LEAK", "SENTINEL-PHI-LEAK")
    }

    #[test]
    fn character_prompt_carries_st_persona_section() {
        let (meta, _, _) = quarantined_meta();
        let persona =
            stcard::st_persona_block("DESC-MAIN\n\n## Personality\n\nPERS-MAIN", &meta).unwrap();
        let prompt = build_character_system_prompt(
            "world ctx",
            "concept",
            1,
            None,
            None,
            Some(&persona),
        );
        assert!(prompt.contains("DESC-MAIN"));
        assert!(prompt.contains("SCEN-TEXT"));
    }

    /// Dispatch INTENT 4 (2): assemble a prompt from a card carrying sentinel
    /// values in the quarantined fields — the sentinels must be ABSENT from
    /// the final prompt while `enabled:false` (they have no code path at all).
    #[test]
    fn character_prompt_omits_quarantined_sentinels() {
        let (meta, sentinel_sp, sentinel_phi) = quarantined_meta();
        let persona =
            stcard::st_persona_block("DESC-MAIN\n\n## Personality\n\nPERS-MAIN", &meta).unwrap();
        let prompt = build_character_system_prompt(
            "world ctx",
            "concept",
            1,
            None,
            Some("ironsworn"),
            Some(&persona),
        );
        assert!(!prompt.contains(sentinel_sp), "quarantined system_prompt leaked into the assembled prompt");
        assert!(!prompt.contains(sentinel_phi), "quarantined post_history_instructions leaked into the assembled prompt");
    }
}

// --- GM chat reply leg (spec kyma-chat-reply v2 §Design A) -------------------
//
// Boundary (MEDIUM-2 record): `build_character_system_prompt` (prompts.rs:174)
// stays the CREATION-flow conversation prompt (phase machinery, skeleton, asset
// sections) - everything below is the IN-PLAY GM prompt (no phases, no card
// extraction). The two share only whitelisted card-block builders in stcard
// (card_chat_block / st_chat_block via chat_sections); the tested
// `st_persona_block` (:426-453) and `st_import_greeting` (:386-415) are NOT
// touched by this feature.

pub use crate::constants::{GM_CHAT_IDENTITY, GM_CHAT_OUTPUT_RULES};

use crate::llm::anthropic::ApiMessage;
use crate::models::SessionEntry;

#[derive(Debug, Clone)]
pub struct GmPromptInput<'a> {
    pub card_title: Option<&'a str>,
    pub card_block: Option<&'a str>,    // st_chat_block (import) or card_chat_block (general)
    pub pc_name: Option<&'a str>,
    pub session_title: Option<&'a str>,
    pub campaign_seed: Option<&'a str>, // campaigns.campaign_seed (db.rs:102), NULL-able
    pub environment: Option<&'a str>,   // A1-fold A1-1: world/scene content as a plain chat_role='system' block - never GM narration (thin GM, r7 §1/§4); binds None in this leg (OC-2 - the implementer must NOT invent a table)
}

/// NORMATIVE assembly order (golden-pinned, test 9): IDENTITY → voice line →
/// pc line → Scene → card block → OUTPUT_RULES. Trimming for budget happens
/// in the caller per §A.5 trim order and calls this fn again.
/// A1-fold A1-1: the Scene section also carries the world/scene line -
/// GmPromptInput.environment, when present, renders inside ## Scene as a
/// plain chat_role='system' block (verbatim), never as GM narration
/// (thin GM, Erah ratified 2026-10-07, r7 §1/§4).
pub fn build_gm_system_prompt(inp: &GmPromptInput) -> String {
    let mut s = String::from(GM_CHAT_IDENTITY);
    match inp.card_title.filter(|t| !t.trim().is_empty()) {
        Some(t) => s.push_str(&format!(
            "\n\nYou are voicing the character \"{}\" in direct exchange with the player.", t.trim())),
        None => s.push_str("\n\nYou are the rules adjudicator of the scene: you adjudicate the rules and voice only monsters and unnamed forces; the player addresses you, the GM."),
    }
    if let Some(name) = inp.pc_name.filter(|n| !n.trim().is_empty()) {
        s.push_str(&format!(
            "\n\nThe player's character is named \"{}\". Address them accordingly in fiction.", name.trim()));
    }
    let premise = inp.campaign_seed.filter(|p| !p.trim().is_empty());
    let environment = inp.environment.filter(|e| !e.trim().is_empty()); // A1-fold A1-1
    if inp.session_title.map(|t| !t.trim().is_empty()).unwrap_or(false) || premise.is_some() || environment.is_some() {
        s.push_str("\n\n## Scene");
        if let Some(t) = inp.session_title.filter(|t| !t.trim().is_empty()) {
            s.push_str(&format!("\nSession: \"{}\"", t.trim()));
        }
        if let Some(p) = premise {
            s.push_str(&format!("\nPremise: {}", p.trim()));
        }
        if let Some(e) = environment {
            // A1-fold A1-1: world/scene content rides this line as a PLAIN
            // chat_role='system' block - verbatim scene content, never GM
            // narration (thin GM, Erah ratified 2026-10-07, r7 §1/§4).
            s.push_str(&format!("\nWorld/Scene: {}", e.trim()));
        }
    }
    if let Some(block) = inp.card_block.filter(|b| !b.trim().is_empty()) {
        s.push('\n'); s.push('\n'); s.push_str(block.trim());
    }
    s.push('\n'); s.push('\n'); s.push_str(GM_CHAT_OUTPUT_RULES);
    s
}

/// Chat window knobs (§A.5). Pure over an injected getter - the env_or
/// semantics mirror llm/mod.rs:82-84 (trim, parse, >0 filter) with the
/// injected-getter pattern of build_gw_config (mod.rs:97-111), so offline
/// tests drive every branch (HIGH-2).
#[derive(Debug, Clone, Copy)]
pub struct ChatKnobs {
    pub history_entries: usize,
    pub char_budget: usize,
    /// How the cast hears the player's thoughts (turn beats).
    pub thoughts: crate::turn::Thoughts,
}

pub fn chat_knobs(var: &dyn Fn(&str) -> Option<String>) -> ChatKnobs {
    fn knob(var: &dyn Fn(&str) -> Option<String>, key: &str, default: usize, max: usize) -> usize {
        let raw = match var(key) {
            Some(v) => v,
            None => return default,
        };
        match raw.trim().parse::<usize>() {
            Ok(n) if n > 0 => n.min(max),
            _ => default,
        }
    }
    ChatKnobs {
        history_entries: knob(var, "KYMA_CHAT_HISTORY_ENTRIES", 60, 200),
        char_budget: knob(var, "KYMA_CHAT_CHAR_BUDGET", 96_000, 200_000),
        thoughts: Default::default(),
    }
}

/// Assistant iff the row is one of the three ratified assistant identities;
/// everything else is player-side material for the window.
pub fn gm_entry_role_map(entry: &SessionEntry) -> &'static str {
    match entry.custom_tag.as_deref() {
        Some("st_greeting") | Some("gm_reply") | Some("gm_opener") => "assistant",
        _ => "user",
    }
}

/// §A.5 windowing: last HIST entries, accumulating newest->oldest at
/// chars+2 each, dropping older entries WHOLE (never mid-entry). The newest
/// (player) entry is always kept whole-or-tail: cut at the last newline
/// below budget, else hard char slice. The window budget floors at 512
/// (F4 LOCKED step 4 - steps 1-3 are gm_trimmed_system's caller-side drops).
pub fn gm_window(entries: &[SessionEntry], knobs: &ChatKnobs, system_chars: usize) -> Vec<ApiMessage> {
    let budget = knobs.char_budget.saturating_sub(system_chars).max(512);
    let hist = knobs.history_entries.max(1);
    let Some(newest) = entries.last() else {
        return Vec::new();
    };
    let older = &entries[..entries.len() - 1];
    // The newest (player) entry always rides FIRST in the pricing walk -
    // whole when it fits, tail when it does not (never dropped).
    let newest_content = if newest.content.chars().count() + 2 <= budget {
        newest.content.clone()
    } else {
        gm_tail(&newest.content, budget)
    };
    let mut used = newest_content.chars().count() + 2;
    let mut msgs: Vec<ApiMessage> = Vec::new();
    // Then price the older side newest->oldest; entries that no longer fit
    // are dropped WHOLE (never mid-entry).
    for e in older.iter().rev().take(hist - 1) {
        let cost = e.content.chars().count() + 2;
        if used.saturating_add(cost) > budget {
            break;
        }
        used += cost;
        msgs.push(ApiMessage {
            role: gm_entry_role_map(e).to_string(),
            content: e.content.clone(),
        });
    }
    msgs.reverse(); // chronological order again
    msgs.push(ApiMessage {
        role: gm_entry_role_map(newest).to_string(),
        content: newest_content,
    });
    msgs
}

/// Keep the TAIL of an oversized newest entry: last `budget` chars, cut
/// forward at the last newline when one survives; hard char slice otherwise.
fn gm_tail(content: &str, budget: usize) -> String {
    let chars: Vec<char> = content.chars().collect();
    let mut tail: String = chars[chars.len() - budget.min(chars.len())..].iter().collect();
    if let Some(pos) = tail.rfind('\n') {
        let candidate = tail[pos + 1..].to_string();
        if !candidate.trim().is_empty() {
            tail = candidate;
        }
    }
    tail
}

/// F4 LOCKED trim order (Erah 2026-10-07; reviewer-issued): (1) Premise,
/// (2) Speech examples, (3) World/Scene, (4) 512 floor. Caller-side: rebuild
/// via build_gm_system_prompt after each drop until the window budget
/// (char_budget - system_chars) reaches the 512 floor; the final floor is
/// enforced inside gm_window.
pub fn gm_trimmed_system(inp: &GmPromptInput, knobs: &ChatKnobs) -> String {
    let mut premise = inp.campaign_seed.map(|s| s.to_string());
    let mut card_block = inp.card_block.map(|s| s.to_string());
    let mut environment = inp.environment.map(|s| s.to_string());
    loop {
        let probe = GmPromptInput {
            card_title: inp.card_title,
            card_block: card_block.as_deref(),
            pc_name: inp.pc_name,
            session_title: inp.session_title,
            campaign_seed: premise.as_deref(),
            environment: environment.as_deref(),
        };
        let sys = build_gm_system_prompt(&probe);
        if knobs.char_budget.saturating_sub(sys.chars().count()) >= 512 {
            return sys;
        }
        if premise.take().is_some() {
            continue; // (1) drop the Scene Premise: line
        }
        if let Some(block) = card_block.as_deref() {
            if let Some(trimmed) = gm_drop_speech_examples(block) {
                card_block = Some(trimmed);
                continue; // (2) drop ### Speech examples
            }
        }
        if environment.take().is_some() {
            continue; // (3) drop the World/Scene: line
        }
        return sys; // (4) the 512 floor applies (gm_window enforces)
    }
}

/// Remove the `### Speech examples` section (to the next `### ` header or
/// end of block) from a card chat block; None when the block has none.
fn gm_drop_speech_examples(block: &str) -> Option<String> {
    let start = block.find("### Speech examples")?;
    let head = &block[..start];
    let rest = &block[start..];
    let tail = match rest["### Speech examples".len()..].find("\n### ") {
        Some(off) => &rest[start + "### Speech examples".len() + off + 1..],
        None => "",
    };
    let joined = format!("{}{}", head.trim_end(), if tail.is_empty() { String::new() } else { format!("\n{}", tail) });
    Some(joined)
}

#[cfg(test)]
mod gm_chat_tests {
    use super::*;

    fn entry(session: &str, content: &str, tag: &str, custom: Option<&str>, sort: i32) -> SessionEntry {
        SessionEntry {
            id: uuid::Uuid::new_v4().to_string(),
            session_id: session.to_string(),
            content: content.to_string(),
            tag: tag.to_string(),
            custom_tag: custom.map(|c| c.to_string()),
            sort_order: sort,
            created_at: "2026-10-07T00:00:00Z".to_string(),
        }
    }

    /// Test 9 (HIGH-1): golden string on the FINAL assembled prompt. The
    /// golden is built from the constants (which the constants-module test
    /// pins verbatim); this test pins ASSEMBLY: identity first, voice line,
    /// pc line, exact ## Scene formatting, card block, output rules last.
    #[test]
    fn build_gm_system_prompt_golden() {
        let inp = GmPromptInput {
            card_title: Some("Vesper"),
            card_block: Some("## The Character You Voice\nTreat this sheet as truth"),
            pc_name: Some("Lira"),
            session_title: Some("Night Market"),
            campaign_seed: Some("a smuggled relic surfaces"),
            environment: Some("lantern-lit stalls"),
        };
        let s = build_gm_system_prompt(&inp);
        let want = format!(
            "{}\n\nYou are voicing the character \"Vesper\" in direct exchange with the player.\
             \n\nThe player's character is named \"Lira\". Address them accordingly in fiction.\
             \n\n## Scene\nSession: \"Night Market\"\nPremise: a smuggled relic surfaces\nWorld/Scene: lantern-lit stalls\
             \n\n## The Character You Voice\nTreat this sheet as truth\n\n{}",
            GM_CHAT_IDENTITY, GM_CHAT_OUTPUT_RULES
        );
        assert_eq!(s, want, "golden: assembly order and Scene formatting");
        assert!(s.starts_with(GM_CHAT_IDENTITY));
        assert!(s.ends_with(GM_CHAT_OUTPUT_RULES));
        // F1 blessed clauses ride the assembled string (identity pinned by
        // the constants test; the no-card adjudicator line by Test 2 below).
        let no_card = build_gm_system_prompt(&GmPromptInput {
            card_title: None, card_block: None, pc_name: None,
            session_title: Some("Empty Room"), campaign_seed: None, environment: None,
        });
        assert!(no_card.contains("rules adjudicator"));
        assert!(!no_card.contains("You are voicing the character"));
        // A1-1: environment None => no World/Scene line; empty strings likewise.
        assert!(!no_card.contains("World/Scene:"));
        let blanks = GmPromptInput {
            card_title: Some(" "), card_block: Some(" "), pc_name: Some(" "),
            session_title: Some(" "), campaign_seed: Some(" "), environment: Some(" "),
        };
        let b = build_gm_system_prompt(&blanks);
        assert!(b.contains("rules adjudicator"));
        assert!(!b.contains("## Scene"));
    }

    /// Test 10 (HIGH-2): chat_knobs over an injected getter - defaults,
    /// env_or semantics, honoring, clamps.
    #[test]
    fn chat_knobs_env_offline() {
        let unset: ChatKnobs = chat_knobs(&|_| None);
        assert_eq!((unset.history_entries, unset.char_budget), (60, 96_000));
        let zeroed = chat_knobs(&|k| Some(if k.contains("BUDGET") { "0" } else { "abc" }.to_string()));
        assert_eq!((zeroed.history_entries, zeroed.char_budget), (60, 96_000));
        let honored = chat_knobs(&|k| Some(if k.contains("BUDGET") { "40000" } else { "30" }.to_string()));
        assert_eq!((honored.history_entries, honored.char_budget), (30, 40_000));
        let clamped = chat_knobs(&|_| Some("999999".to_string()));
        assert_eq!((clamped.history_entries, clamped.char_budget), (200, 200_000));
    }

    /// Test 6: role map matrix.
    #[test]
    fn gm_role_mapping() {
        for c in ["st_greeting", "gm_reply", "gm_opener"] {
            assert_eq!(gm_entry_role_map(&entry("s", "x", "npc_introduced", Some(c), 0)), "assistant", "{c}");
        }
        for (tag, custom) in [
            ("note", None), ("transcription", None), ("custom", Some("x")),
        ] {
            let e = entry("s", "x", tag, custom, 0);
            assert_eq!(gm_entry_role_map(&e), "user", "{tag}/{custom:?}");
        }
    }

    /// Test 5: windowing + budget accounting + the F4 LOCKED trim order.
    #[test]
    fn gm_window_windowing_and_budget() {
        // 40 entries -> newest 20 survive, whole contents.
        let many: Vec<SessionEntry> = (0..40)
            .map(|i| entry("s", &format!("line {i}"), "note", None, i))
            .collect();
        let knobs = ChatKnobs { history_entries: 20, char_budget: 24_000, thoughts: Default::default() };
        let win = gm_window(&many, &knobs, 0);
        assert_eq!(win.len(), 20);
        assert_eq!(win.last().unwrap().content, "line 39");
        assert_eq!(win.first().unwrap().content, "line 20");
        assert!(win.iter().all(|m| m.role == "user"));
        // Assistant rows ride under their ratified identity.
        let mixed = vec![
            entry("s", "hi", "npc_introduced", Some("st_greeting"), 0),
            entry("s", "yo", "note", None, 1),
        ];
        let win = gm_window(&mixed, &knobs, 0);
        assert_eq!(win[0].role, "assistant");
        assert_eq!(win[1].role, "user");

        // Oversized newest (120k chars): tail kept, older entries dropped whole.
        let big = "x".repeat(120_000) + "\nkeep me";
        let mut skew = vec![entry("s", "older whole line", "note", None, 0)];
        skew.push(entry("s", &big, "note", None, 1));
        let win = gm_window(&skew, &knobs, 0);
        assert!(!win.is_empty(), "newest entry is always kept");
        let last = win.last().unwrap();
        assert!(last.content.chars().count() <= 24_000);
        assert!(big.ends_with(&last.content), "kept content is the tail of the newest entry");
        for m in win.iter().take(win.len() - 1) {
            assert_eq!(m.content, "older whole line", "older entries survive whole or not at all");
        }

        // F4 LOCKED order under an oversized system prompt: (1) Premise,
        // (2) ### Speech examples, (3) World/Scene, then the 512 floor.
        // Dynamic sizing so each step is isolated exactly at the floor:
        // char_budget = (chars of the system prompt AFTER the drop) + 511
        // => pre-drop budget 511 (<512), post-drop >=512 -> trim stops there.
        let seed = "a smuggled relic surfaces";
        let fat_block = format!(
            "## The Character You Voice\n{}\n### Description\n{}\n### Speech examples\n{}\n",
            "Treat this sheet as truth", "d".repeat(900), "s".repeat(900)
        );
        let inp = GmPromptInput {
            card_title: Some("Vesper"),
            card_block: Some(&fat_block),
            pc_name: Some("Lira"),
            session_title: Some("Night Market"),
            campaign_seed: Some(seed),
            environment: Some("lantern-lit stalls"),
        };
        let full_chars = build_gm_system_prompt(&inp).chars().count();
        let save_premise = 10 + seed.chars().count(); // "\nPremise: {}"
        let save_speech = fat_block.chars().count()
            - gm_drop_speech_examples(&fat_block).as_deref().map_or(0, |t| t.chars().count());
        assert!(save_speech > 900);
        let t1 = gm_trimmed_system(&inp, &ChatKnobs { history_entries: 20, char_budget: full_chars + 511, thoughts: Default::default() });
        assert!(!t1.contains("Premise:"), "step 1 drops the Premise line first");
        assert!(t1.contains("### Speech examples"), "speech examples survive the first drop");
        assert!(t1.contains("World/Scene:"));
        let t2 = gm_trimmed_system(&inp, &ChatKnobs { history_entries: 20, char_budget: full_chars - save_premise + 511, thoughts: Default::default() });
        assert!(!t2.contains("Premise:"));
        assert!(!t2.contains("### Speech examples"), "step 2 drops speech examples next");
        assert!(t2.contains("### Description"));
        assert!(t2.contains("World/Scene:"));
        let t3 = gm_trimmed_system(&inp, &ChatKnobs { history_entries: 20, char_budget: full_chars - save_premise - save_speech + 511, thoughts: Default::default() });
        assert!(!t3.contains("Premise:"));
        assert!(!t3.contains("### Speech examples"));
        assert!(!t3.contains("World/Scene:"), "step 3 drops the World/Scene line last");
        assert!(t3.starts_with(GM_CHAT_IDENTITY) && t3.ends_with(GM_CHAT_OUTPUT_RULES));
        // (4) floor: the 512 window floor keeps older short entries riding
        // even when the knob says budget 1 (and the newest always rides).
        let floor_case = vec![
            entry("s", &"z".repeat(400), "note", None, 0),
            entry("s", "the newest player line", "note", None, 1),
        ];
        let win = gm_window(&floor_case, &ChatKnobs { history_entries: 20, char_budget: 1, thoughts: Default::default() }, 0);
        assert_eq!(win.len(), 2, "512 floor keeps the window alive");
        assert_eq!(win.last().unwrap().content, "the newest player line");
    }
}
