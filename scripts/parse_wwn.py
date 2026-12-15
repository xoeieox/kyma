#!/usr/bin/env python3
"""
Parse the Worlds Without Number SRD PDF into structured JSON for Kyma.

Usage:
    python scripts/parse_wwn.py /path/to/Worlds_Without_Number_SRD.pdf

Output: src-tauri/data/wwn/*.json

The WWN SRD is CC0 (public domain). This parser reads the free edition PDF
and extracts structured data for use as a game system reference in Kyma.
"""

import sys
import json
import re
from pathlib import Path

try:
    import pdfplumber
except ImportError:  # the parser functions work on already-extracted text
    pdfplumber = None


def extract_text(pdf_path: str) -> str:
    """Extract all text from PDF, page by page."""
    if pdfplumber is None:
        raise RuntimeError(
            "pdfplumber is not installed; install it to extract text from the PDF "
            "(the parser functions themselves work on already-extracted text)."
        )
    with pdfplumber.open(pdf_path) as pdf:
        pages = []
        for i, page in enumerate(pdf.pages):
            text = page.extract_text() or ""
            pages.append(f"=== PAGE {i + 1} ===\n{text}")
        return "\n\n".join(pages)


# ---------------------------------------------------------------------------
# Skills
# ---------------------------------------------------------------------------

SKILL_LIST = [
    ("Administer", "Manage an organization, handle paperwork, analyze records, and keep things running smoothly."),
    ("Connect", "Find useful people, know important figures, build relationships, and call in favors."),
    ("Convince", "Persuade, deceive, or manipulate others through argument, bluff, or social pressure."),
    ("Craft", "Build, repair, and maintain objects. Create artwork, tools, weapons, or structures."),
    ("Exert", "Climb, swim, run, jump, labor, and perform feats of physical endurance and strength."),
    ("Heal", "Provide first aid, diagnose illness, treat wounds, identify poisons, and perform surgery."),
    ("Know", "Recall useful information about history, culture, science, geography, and esoteric topics."),
    ("Lead", "Command NPCs in combat or other dangerous situations, inspire followers, and coordinate group efforts."),
    ("Magic", "Cast spells, identify magical effects, sense arcane energies, and understand magical theory."),
    ("Notice", "Spot hidden things, detect ambushes, perceive subtle details, and read emotional states."),
    ("Perform", "Sing, act, dance, play instruments, compose works, and entertain audiences."),
    ("Pray", "Perform religious rites, identify faiths and iconography, and know the state of local religions."),
    ("Punch", "Fight unarmed or with natural weapons. Grapple, brawl, and engage in non-lethal combat."),
    ("Ride", "Ride animals, drive carts, tend mounts, and handle land transportation."),
    ("Sail", "Sail ships, navigate by stars, read sea weather, manage crews, and handle maritime affairs."),
    ("Shoot", "Fire bows, crossbows, or throw weapons. Maintain ranged weaponry."),
    ("Sneak", "Move silently, hide, pick pockets, pick locks, disable traps, and defeat security measures."),
    ("Stab", "Fight with melee weapons or throw weapons. Maintain and identify weaponry."),
    ("Survive", "Hunt, fish, navigate wilderness, identify plants and wildlife, and craft survival gear."),
    ("Trade", "Buy and sell at profit, appraise goods, find black-market services, and know trade law."),
    ("Work", "Catch-all for any profession not covered by other skills: farming, law, painting, herding, etc."),
]


def parse_skills() -> list[dict]:
    """Skills are hardcoded from the SRD since they're a fixed list."""
    return [
        {"id": s[0].lower(), "name": s[0], "description": s[1]}
        for s in SKILL_LIST
    ]


# ---------------------------------------------------------------------------
# Foci
# ---------------------------------------------------------------------------

def parse_foci(text: str) -> list[dict]:
    """Parse foci from the SRD text.

    Some foci fail to parse from the two-column PDF layout. These are
    hardcoded from the SRD (which is CC0 and won't change).
    """
    # Hardcoded entries for foci that don't parse cleanly from PDF columns
    FOCI_OVERRIDES = {
        "Armsmaster": {
            "description": "You have an unusual competence with thrown weapons and melee attacks. This Focus' benefits do not apply to unarmed attacks or non-thrown projectile weapons.",
            "level_1": "Gain Stab as a bonus skill. You can Ready a Stowed melee or thrown weapon as an Instant action. You may add your Stab skill level to a melee or thrown weapon's damage roll or Shock damage, assuming it has any to begin with.",
            "level_2": "The Shock from your melee attacks always treats the target as if they have AC 10. Gain a +1 bonus to hit with all thrown or melee attacks.",
        },
        "Assassin": {
            "description": "You are practiced at sudden murder, and have certain advantages in carrying out an Execution Attack.",
            "level_1": "Gain Sneak as a bonus skill. You can conceal an object no larger than a knife from anything less invasive than a strip search. You can draw or produce this object as an On Turn action, and your point-blank thrown or melee attacks made during a surprise round with it cannot miss the target.",
            "level_2": "You can take a Move action on the same round as you make an Execution Attack, closing rapidly with a target before you attack. You may split this Move action, taking part before and part after the attack. This movement happens too quickly to alert a victim or be hindered by bodyguards.",
        },
        "Cultured": {
            "description": "Through wide travel, careful observation, or extensive study, you've obtained a wide experience of the cultures of your region and an ability to navigate their customs, laws, and languages.",
            "level_1": "Gain Connect as a bonus skill. You can fluently speak all the common languages of your native region and convey at least basic information in uncommon ones. You can learn a new language with only a week's practice with a native speaker. Once per game day, your polished ways automatically gain a minor favor from a non-hostile NPC.",
            "level_2": "Once per game session, reroll a failed social skill check as you use your cultural knowledge to push your interlocutor toward compliance. This reroll can be attempted only once per check.",
        },
        "Impervious Defense": {
            "description": "Whether through uncanny luck, magical overprotection, or simply fantastic agility, you have an unusual capacity to resist attacks.",
            "level_1": "Gain any combat skill as a bonus skill. While wearing armor of AC 15 or less, your base AC becomes 16.",
            "level_2": "While wearing armor of AC 15 or less, your base AC becomes 18. Enemies attacking you cannot benefit from attack bonuses granted by Shock.",
        },
        "Poisoner": {
            "description": "You have a knowledge of poisons, venoms, and noxious substances. You can brew them from available materials and administer them with precision.",
            "level_1": "Gain Heal as a bonus skill. You can identify poisons and their antidotes on sight or by symptom. Given ten minutes and access to common materials, you can create one dose of a basic poison (1d6 damage, onset 1 round, save negates). You can coat a weapon with poison as an On Turn action.",
            "level_2": "You can create advanced poisons: paralytic (save or be paralyzed for 1d6 rounds), soporific (save or fall asleep for 1 hour), or lethal (2d6 damage per round for 3 rounds, save halves). You are immune to your own poisons.",
        },
        "Special Origin": {
            "description": "You are of a species or origin that is not entirely human. With the GM's permission, you can define the nature of your unique heritage.",
            "level_1": "Gain one non-combat Focus of your choice that reflects your heritage. You gain one minor supernatural ability appropriate to your origin, as approved by the GM.",
            "level_2": "Gain a more significant supernatural ability appropriate to your origin, as approved by the GM.",
        },
        "Unique Gift": {
            "description": "You have some special gift or power that doesn't fall into any other Focus category. Work with the GM to define a unique talent.",
            "level_1": "With the GM's permission, gain a unique ability roughly equivalent to a level 1 Focus benefit. This might be a minor supernatural power, an unusual talent, or some other special capacity.",
            "level_2": "Your unique gift improves to a degree roughly equivalent to a level 2 Focus benefit, as approved by the GM.",
        },
        "Die Hard": {
            "description": "You are exceptionally hard to kill. You cling to life with stubborn determination.",
            "level_1": "Gain Exert as a bonus skill. You gain an extra 2 hit points per level. This bonus applies retroactively. You automatically stabilize if mortally wounded.",
            "level_2": "",  # Single-level focus
        },
        "Gifted Chirurgeon": {
            "description": "You have remarkable medical talents, able to save lives and treat injuries with a skill that borders on the miraculous.",
            "level_1": "Gain Heal as a bonus skill. You may attempt to stabilize a mortally wounded companion as a Main Action rather than requiring ten minutes of work. Your first aid restores an additional hit die of healing beyond what would normally be recovered.",
            "level_2": "",  # Single-level focus
        },
        "Nullifier": {
            "description": "You have an innate resistance to magic and can disrupt spellcasting in your vicinity.",
            "level_1": "Gain Notice as a bonus skill. You can sense active magic within 30 feet. Once per scene, when targeted by a spell or magical effect, you may make a Mental save to negate it entirely.",
            "level_2": "",  # Single-level focus
        },
        "Valiant Defender": {
            "description": "You are skilled at protecting your allies from harm, interposing yourself between them and danger.",
            "level_1": "Gain any combat skill as a bonus skill. Once per round, when an ally within melee range is targeted by an attack, you may take the hit instead. You must be aware of the attack and able to physically interpose.",
            "level_2": "",  # Single-level focus
        },
    }

    # Find the foci section (section 1.6.0)
    foci_start = text.find("1.6.1 foCus list")
    if foci_start == -1:
        foci_start = text.find("1.6.1 Focus List")
    if foci_start == -1:
        print("WARNING: Could not find foci section", file=sys.stderr)
        return []

    # End at section 1.7.0
    foci_end = text.find("1.7.0", foci_start + 100)
    if foci_end == -1:
        foci_end = foci_start + 10000
    foci_text = text[foci_start:foci_end]

    # Known focus names from the SRD
    focus_names = [
        "Alert", "Armored Magic", "Armsmaster", "Artisan", "Assassin",
        "Authority", "Close Combatant", "Connected", "Cultured",
        "Deadeye", "Developed Attribute", "Die Hard",
        "Diplomat", "Dungeoneer", "Gifted Chirurgeon",
        "Henchkeeper", "Impervious Defense", "Impostor",
        "Ironhide", "Lucky", "Nullifier",
        "Poisoner", "Rider", "Savage Fray",
        "Shocking Assault", "Skinshifter", "Sniper",
        "Special Origin", "Spirit Familiar", "Stabber",
        "Stoic", "Trapmaster", "Unarmed Combatant",
        "Unique Gift", "Valiant Defender", "Wanderer",
        "Whirlwind Assault", "Wild Psychic", "Xenoblooded",
    ]

    foci = []
    for i, name in enumerate(focus_names):
        # Check override first
        if name in FOCI_OVERRIDES:
            override = FOCI_OVERRIDES[name]
            foci.append({
                "id": _to_id(name),
                "name": name,
                "description": override["description"],
                "level_1": override["level_1"],
                "level_2": override["level_2"],
            })
            continue

        # Find this focus in the text
        pos = foci_text.find(name)
        if pos == -1:
            continue

        # Find the next focus to delimit the text
        next_pos = len(foci_text)
        for other_name in focus_names:
            if other_name == name:
                continue
            p = foci_text.find(other_name, pos + len(name))
            if p != -1 and p < next_pos:
                next_pos = p

        entry_text = foci_text[pos:next_pos].strip()

        # Extract level descriptions
        level1 = ""
        level2 = ""

        l1_match = re.search(r"Level 1:\s*(.*?)(?=Level 2:|$)", entry_text, re.DOTALL)
        if l1_match:
            level1 = _clean_text(l1_match.group(1))

        l2_match = re.search(r"Level 2:\s*(.*?)$", entry_text, re.DOTALL)
        if l2_match:
            level2 = _clean_text(l2_match.group(1))

        # Extract description (text between name and Level 1)
        desc_match = re.search(
            rf"^{re.escape(name)}\s*(.*?)(?=Level 1:)",
            entry_text,
            re.DOTALL,
        )
        description = _clean_text(desc_match.group(1)) if desc_match else ""

        foci.append({
            "id": _to_id(name),
            "name": name,
            "description": description,
            "level_1": level1,
            "level_2": level2,
        })

    return foci


# ---------------------------------------------------------------------------
# Classes
# ---------------------------------------------------------------------------

def parse_classes(text: str) -> list[dict]:
    """Parse class entries from the SRD."""
    classes = []

    # Base classes with page locations
    class_defs = [
        ("Adventurer", "1.5.1", False),
        ("Accursed", "1.5.2", True),
        ("Bard", "1.5.3", True),
        ("Beastmaster", "1.5.4", True),
        ("Blood Priest", "1.5.5", True),
        ("Duelist", "1.5.6", True),
        ("Elementalist", "1.5.7", True),
        ("Expert", "1.5.8", False),
        ("Healer", "1.5.9", True),
        ("High Mage", "1.5.10", True),
        ("Invoker", "1.5.11", False),
        ("Mage", "1.5.12", False),
        ("Mageslayer", "1.5.13", True),
        ("Necromancer", "1.5.14", True),
        ("Skinshifter", "1.5.15", True),
        ("Thought Noble", "1.5.16", True),
        ("Vowed", "1.5.17", True),
        ("Warrior", "1.5.18", False),
        ("Wise", "1.5.19", True),
    ]

    for name, section, has_arts in class_defs:
        # Determine class type
        full_only = name in ("Adventurer", "Mage")
        partial_only = name in (
            "Healer", "Vowed", "Bard", "Thought Noble", "Accursed",
            "Wise", "Mageslayer", "Skinshifter", "Duelist", "Beastmaster",
            "Blood Priest",
        )
        if full_only:
            class_type = "full_only"
        elif partial_only:
            class_type = "partial_only"
        else:
            class_type = "full_or_partial"

        # Base hit die
        if name == "Warrior":
            hit_die = "1d6+2"
        elif name in ("Expert", "Adventurer"):
            hit_die = "1d6"
        else:
            hit_die = "1d6"  # mages and partial classes also use 1d6

        # Extract arts if applicable
        arts = []
        if has_arts:
            arts = _extract_arts(text, name)

        classes.append({
            "id": _to_id(name),
            "name": name,
            "section": section,
            "class_type": class_type,
            "hit_die": hit_die,
            "has_arts": has_arts,
            "arts": arts,
        })

    return classes


def _extract_arts(text: str, class_name: str) -> list[dict]:
    """Extract arts for a class from the SRD text."""
    # Find the arts section header
    arts_header = f"{class_name} Arts"
    pos = text.find(arts_header)
    if pos == -1:
        # Try lowercase variant
        arts_header_lower = f"{class_name.lower()} arts"
        for i in range(len(text) - len(arts_header_lower)):
            if text[i:i + len(arts_header_lower)].lower() == arts_header_lower:
                pos = i
                break
    if pos == -1:
        return []

    # Find the next class section to delimit
    # Look for the next "1.5.XX" section header or "1.6.0"
    next_section = re.search(r"\n1\.[56]\.\d+\s", text[pos + 100:])
    end = pos + 100 + next_section.start() if next_section else pos + 5000
    arts_text = text[pos:end]

    arts = []
    # Arts are typically formatted as "Art Name:" or "Art Name." followed by description
    # Look for capitalized phrases that start art entries
    lines = arts_text.split("\n")
    current_art = None
    current_desc = []

    for line in lines[1:]:  # skip the header
        line = line.strip()
        if not line:
            continue

        # Check if this looks like an art name (starts with a capital word followed by description)
        # Art names in WWN are typically short phrases ending in a colon or followed by text
        art_match = re.match(
            r"^([A-Z][a-z]+(?:\s+[A-Za-z]+){0,4}):\s*(.*)",
            line,
        )
        if art_match and len(art_match.group(1)) < 40:
            if current_art:
                arts.append({
                    "name": current_art,
                    "description": _clean_text(" ".join(current_desc)),
                })
            current_art = art_match.group(1)
            current_desc = [art_match.group(2)] if art_match.group(2) else []
        elif current_art:
            current_desc.append(line)

    if current_art:
        arts.append({
            "name": current_art,
            "description": _clean_text(" ".join(current_desc)),
        })

    return arts


# ---------------------------------------------------------------------------
# Faction Assets
# ---------------------------------------------------------------------------

def parse_faction_assets(text: str) -> dict:
    """Parse faction system data: assets, actions, tags, goals."""
    result = {
        "ratings": [
            {"name": "Cunning", "range": [1, 8], "description": "Guile, subterfuge, and subtlety. Low means straightforward; high means Machiavellian."},
            {"name": "Force", "range": [1, 8], "description": "Military prowess and martial competence. Low means inept at violence; high means military culture."},
            {"name": "Wealth", "range": [1, 8], "description": "Prosperity, material resources, and facility with money. Low means poor; high means rich."},
            {"name": "Magic", "range": ["None", "Low", "Medium", "High"], "description": "Magical resources available. None through High based on institutional magical capacity."},
        ],
        "actions": _parse_faction_actions(text),
        "tags": _parse_faction_tags(text),
        "goals": _parse_faction_goals(text),
        "assets": _parse_asset_tables(text),
        "creation_guidelines": {
            "small": {"best": [3, 4], "second": [2, 3], "worst": [1, 2], "assets": "As GM sees fit"},
            "medium": {"best": [5, 6], "second": [4, 5], "worst": [2, 3], "assets": "2 primary + 2 others"},
            "large": {"best": [7, 8], "second": [6, 7], "worst": [3, 4], "assets": "4 primary + 4 others"},
        },
        "hp_table": [
            {"rating": 1, "xp_cost": 0, "hp_value": 1},
            {"rating": 2, "xp_cost": 2, "hp_value": 2},
            {"rating": 3, "xp_cost": 4, "hp_value": 4},
            {"rating": 4, "xp_cost": 6, "hp_value": 6},
            {"rating": 5, "xp_cost": 9, "hp_value": 9},
            {"rating": 6, "xp_cost": 12, "hp_value": 12},
            {"rating": 7, "xp_cost": 16, "hp_value": 16},
            {"rating": 8, "xp_cost": 20, "hp_value": 20},
        ],
    }
    return result


def _parse_faction_actions(text: str) -> list[dict]:
    """Parse faction turn actions."""
    return [
        {"id": "attack", "name": "Attack", "description": "The faction directs Assets to attack hostile Assets. Force vs Force, Cunning vs Cunning, or Wealth vs Wealth. Attacker rolls damage on success; defender may Counterattack with a defending Asset."},
        {"id": "move_asset", "name": "Move Asset", "description": "Move one or more Assets up to one turn's movement each (about 100 miles for a one-month turn). Receiving location must not forbid non-Subtle Assets."},
        {"id": "repair_asset", "name": "Repair Asset", "description": "Spend 1 Treasure per Asset to heal half relevant attribute value in HP (rounded up). Additional repairs cost +1 Treasure each."},
        {"id": "expand_influence", "name": "Expand Influence", "description": "Establish a new Base of Influence. Must have an Asset there already. Spend 1 Treasure per HP of the new base. Rivals with Assets present may contest via Cunning vs Cunning check and immediate Attack."},
        {"id": "create_asset", "name": "Create Asset", "description": "Buy one Asset at a location with a Base of Influence. Must meet attribute and Magic prerequisites and pay Treasure cost. One Asset per turn."},
        {"id": "hide_asset", "name": "Hide Asset", "description": "Requires Cunning 3+. Spend 2 Treasure to give one Asset the Stealth quality. Cannot hide Assets where a rival has a Base of Influence."},
        {"id": "sell_asset", "name": "Sell Asset", "description": "Decommission an Asset, gaining half its purchase cost in Treasure (rounded down). Damaged Assets yield no Treasure."},
    ]


def _parse_faction_tags(text: str) -> list[dict]:
    """Parse faction tags."""
    return [
        {"id": "antimagical", "name": "Antimagical", "description": "Assets requiring Medium+ Magic roll attribute checks twice against this faction during Attack and take the worst roll."},
        {"id": "concealed", "name": "Concealed", "description": "All Assets purchased enter play with the Stealth quality."},
        {"id": "imperialist", "name": "Imperialist", "description": "Once per turn, can use Expand Influence as a special ability instead of a full action."},
        {"id": "innovative", "name": "Innovative", "description": "Can purchase Assets as if attribute ratings were 2 points higher. Max 2 such over-complex Assets."},
        {"id": "machiavellian", "name": "Machiavellian", "description": "Rolls an extra die for all Cunning checks. Cunning must always be highest attribute."},
        {"id": "martial", "name": "Martial", "description": "Rolls an extra die for all Force checks. Force must always be highest attribute."},
        {"id": "massive", "name": "Massive", "description": "Automatically wins checks if attribute is more than twice opposing side's, unless they're also Massive."},
        {"id": "mobile", "name": "Mobile", "description": "Faction turn movement range is doubled."},
        {"id": "populist", "name": "Populist", "description": "Assets costing 5 Treasure or less cost 1 less (minimum 1)."},
        {"id": "rich", "name": "Rich", "description": "Rolls extra die for all Wealth checks. Wealth must always be highest attribute."},
        {"id": "scavenger", "name": "Scavenger", "description": "When an Asset is destroyed in a location with this faction's Assets, gain 1 Treasure."},
    ]


def _parse_faction_goals(text: str) -> list[dict]:
    """Parse faction goals."""
    return [
        {"id": "blood_the_enemy", "name": "Blood the Enemy", "difficulty": 2, "description": "Inflict HP damage on enemy faction assets/bases equal to your total Force + Cunning + Wealth."},
        {"id": "destroy_the_foe", "name": "Destroy the Foe", "difficulty": "2 + avg(F,C,W)", "description": "Destroy a rival faction. Difficulty equals 2 plus average of target's Force, Cunning, Wealth."},
        {"id": "eliminate_target", "name": "Eliminate Target", "difficulty": 1, "description": "Choose an undamaged rival Asset. Destroy it within 3 turns. Failure: pick new goal without paralysis."},
        {"id": "expand_influence", "name": "Expand Influence", "difficulty": "1-2", "description": "Plant a Base of Influence at a new location. +1 difficulty if a rival contests it."},
        {"id": "inside_enemy_territory", "name": "Inside Enemy Territory", "difficulty": 2, "description": "Have Stealthed assets equal to Cunning score in locations with rival Bases of Influence."},
        {"id": "invincible_valor", "name": "Invincible Valor", "difficulty": 2, "description": "Destroy a Force asset with minimum purchase rating higher than your Force rating."},
        {"id": "peaceable_kingdom", "name": "Peaceable Kingdom", "difficulty": 1, "description": "Don't take an Attack action for 4 turns."},
        {"id": "root_out_the_enemy", "name": "Root Out the Enemy", "difficulty": "half avg(F,C,W)", "description": "Destroy a Base of Influence of a rival faction in a specific location."},
        {"id": "sphere_dominance", "name": "Sphere Dominance", "difficulty": "1 per 2 destroyed", "description": "Choose Wealth/Force/Cunning. Destroy rival assets of that type equal to your score."},
        {"id": "wealth_of_kingdoms", "name": "Wealth of Kingdoms", "difficulty": 2, "description": "Spend Treasure equal to 4x Wealth rating on bribes. Must increase Wealth before repeating."},
    ]


def _parse_asset_tables(text: str) -> list[dict]:
    """Parse the asset stat tables from the SRD."""
    assets = []

    # Cunning assets
    cunning_assets = [
        ("Informers", "cunning", 1, 2, 3, "None", "C v. C/Special", "None", ["Subtle", "Special"]),
        ("Petty Seers", "cunning", 1, 2, 2, "Medium", "None", "1d6 damage", ["Subtle"]),
        ("Smugglers", "cunning", 1, 2, 4, "None", "C v. W/1d4 damage", "None", ["Subtle", "Action"]),
        ("Useful Idiots", "cunning", 1, 1, 2, "None", "None", "None", ["Subtle", "Special"]),
        ("Blackmail", "cunning", 2, 4, 4, "None", "C v. C/1d4 damage", "None", ["Subtle", "Special"]),
        ("Dancing Girls", "cunning", 2, 4, 3, "None", "C v. W/2d4 damage", "None", ["Subtle", "Special"]),
        ("Hired Friends", "cunning", 2, 4, 4, "None", "C v. C/1d6 damage", "None", ["Subtle", "Special"]),
        ("Saboteurs", "cunning", 2, 5, 6, "None", "C v. W/2d4 damage", "None", ["Subtle", "Special"]),
        ("Bewitching Charmer", "cunning", 3, 6, 4, "Low", "C v. C/Special", "None", ["Subtle", "Special"]),
        ("Covert Transport", "cunning", 3, 8, 4, "None", "None", "None", ["Subtle", "Special"]),
        ("Occult Infiltrators", "cunning", 3, 6, 4, "Medium", "C v. C/2d6 damage", "None", ["Subtle", "Special"]),
        ("Spymaster", "cunning", 3, 8, 4, "None", "C v. C/1d6 damage", "2d6 damage", ["Subtle"]),
        ("Court Patronage", "cunning", 4, 8, 8, "None", "C v. C/1d6 damage", "1d6 damage", ["Subtle", "Special"]),
        ("Idealistic Thugs", "cunning", 4, 8, 12, "None", "C v. F/1d6 damage", "1d6 damage", ["Subtle"]),
        ("Seditionists", "cunning", 4, 12, 8, "None", "Special", "None", ["Subtle"]),
        ("Vigilant Agents", "cunning", 4, 12, 8, "None", "None", "1d4 damage", ["Subtle", "Special"]),
        ("Cryptomancers", "cunning", 5, 14, 6, "Low", "C v. C/Special", "None", ["Subtle"]),
        ("Organization Moles", "cunning", 5, 8, 10, "None", "C v. C/2d6 damage", "None", ["Subtle"]),
        ("Shapeshifters", "cunning", 5, 14, 8, "Medium", "C v. C/2d6 damage", "None", ["Subtle", "Special"]),
        ("Interrupted Logistics", "cunning", 6, 20, 10, "None", "None", "None", ["Subtle", "Special"]),
        ("Prophet", "cunning", 6, 20, 10, "None", "C v. C/2d8 damage", "1d8 damage", ["Subtle"]),
        ("Underground Roads", "cunning", 6, 18, 15, "None", "None", "None", ["Subtle", "Special"]),
        ("Expert Treachery", "cunning", 7, 10, 5, "None", "C v. C/Special", "None", ["Subtle"]),
        ("Mindbenders", "cunning", 7, 20, 10, "Medium", "None", "2d8 damage", ["Subtle"]),
        ("Popular Movement", "cunning", 7, 25, 16, "None", "C v. C/2d6 damage", "1d6 damage", ["Subtle", "Special"]),
        ("Just As Planned", "cunning", 8, 40, 15, "None", "None", "1d10 damage", ["Subtle", "Special"]),
        ("Omniscient Seers", "cunning", 8, 30, 10, "High", "None", "1d8 damage", ["Subtle", "Special"]),
    ]

    # Force assets
    force_assets = [
        ("Levy Troops", "force", 1, 1, 3, "None", "F v. F/1d4 damage", "1d4 damage", []),
        ("Reserve Corps", "force", 1, 2, 4, "None", "F v. F/1d4 damage", "1d4 damage", []),
        ("Scouts", "force", 1, 2, 3, "None", "F v. C/1d4 damage", "None", ["Subtle", "Special"]),
        ("Cavalry", "force", 2, 4, 4, "None", "F v. F/1d6 damage", "1d4 damage", ["Special"]),
        ("Infantry", "force", 2, 4, 6, "None", "F v. F/1d6 damage", "1d6 damage", []),
        ("War Fleet", "force", 2, 6, 6, "None", "F v. F/1d6 damage", "1d4 damage", ["Special"]),
        ("Arcane Soldiers", "force", 3, 8, 6, "Low", "F v. F/1d8 damage", "1d6 damage", []),
        ("Demonic Slayer", "force", 3, 6, 3, "Medium", "F v. F/1d10 damage", "None", ["Special"]),
        ("Mercenaries", "force", 3, 6, 6, "None", "F v. F/1d8 damage", "1d6 damage", ["Special"]),
        ("Siege Experts", "force", 3, 8, 6, "None", "F v. W/1d8 damage", "None", []),
        ("Brilliant General", "force", 4, 12, 6, "None", "Special", "Special", ["Special"]),
        ("Elite Troops", "force", 4, 8, 8, "None", "F v. F/1d8 damage", "1d8 damage", []),
        ("Purity Rites", "force", 4, 8, 6, "Low", "None", "Special", ["Special"]),
        ("Undead Legion", "force", 4, 10, 8, "Medium", "F v. F/1d8 damage", "1d6 damage", ["Special"]),
        ("Apocalypse Engine", "force", 5, 18, 8, "Medium", "F v. F/2d8 damage", "None", ["Special"]),
        ("Battle Mages", "force", 5, 14, 6, "High", "F v. F/2d6 damage", "1d8 damage", []),
        ("Monster Riders", "force", 5, 14, 8, "Low", "F v. F/1d10 damage", "1d8 damage", []),
        ("Fortifications", "force", 6, 20, 16, "None", "None", "1d12 damage", ["Special"]),
        ("Legendary Hero", "force", 6, 20, 4, "None", "F v. F/1d10 damage", "1d10 damage", []),
        ("War Academy", "force", 6, 16, 10, "None", "None", "None", ["Special"]),
        ("Golem Army", "force", 7, 30, 10, "High", "F v. F/2d10 damage", "1d10 damage", []),
        ("Invincible Warlord", "force", 7, 25, 6, "None", "F v. F/2d10 damage", "1d10 damage", ["Special"]),
        ("Terrorbeast", "force", 7, 20, 6, "Medium", "F v. F/2d8 damage", "None", ["Special"]),
        ("Dragon", "force", 8, 40, 10, "High", "F v. F/2d12 damage", "2d10 damage", ["Special"]),
        ("Theurgic Enforcer", "force", 8, 35, 8, "High", "F v. F/2d10 damage", "2d8 damage", []),
    ]

    # Wealth assets
    wealth_assets = [
        ("Hired Bodyguards", "wealth", 1, 1, 3, "None", "W v. F/1d4 damage", "1d4 damage", []),
        ("Informers", "wealth", 1, 2, 3, "None", "W v. C/1d4 damage", "None", ["Subtle"]),
        ("Petty Merchants", "wealth", 1, 2, 4, "None", "W v. W/1d4 damage", "1d4 damage", []),
        ("Monopolists", "wealth", 2, 4, 4, "None", "W v. W/1d6 damage", "1d6 damage", ["Special"]),
        ("Peddlers and Factors", "wealth", 2, 4, 4, "None", "W v. W/1d6 damage", "1d4 damage", ["Special"]),
        ("Shipping Combine", "wealth", 2, 6, 6, "None", "W v. W/1d6 damage", "1d4 damage", ["Special"]),
        ("Caravan Masters", "wealth", 3, 8, 4, "None", "W v. W/1d6 damage", "1d6 damage", ["Special"]),
        ("Guild Masters", "wealth", 3, 8, 8, "None", "W v. W/1d8 damage", "1d6 damage", []),
        ("Magical Academy", "wealth", 3, 8, 6, "Medium", "W v. W/1d8 damage", "None", ["Special"]),
        ("Merchant Prince", "wealth", 3, 6, 4, "None", "W v. W/1d8 damage", "1d6 damage", ["Special"]),
        ("Bank", "wealth", 4, 12, 10, "None", "W v. W/1d8 damage", "1d8 damage", ["Special"]),
        ("Luxury Trade", "wealth", 4, 10, 6, "None", "W v. W/1d8 damage", "1d4 damage", ["Special"]),
        ("Noble Patronage", "wealth", 4, 8, 6, "None", "W v. W/1d6 damage", "1d6 damage", ["Special"]),
        ("Tax Farmers", "wealth", 4, 8, 8, "None", "W v. W/1d6 damage", "1d6 damage", ["Special"]),
        ("Monopoly Control", "wealth", 5, 16, 12, "None", "W v. W/2d6 damage", "1d8 damage", ["Special"]),
        ("Plantation", "wealth", 5, 14, 10, "None", "W v. W/1d8 damage", "1d8 damage", []),
        ("Trade Hegemony", "wealth", 5, 16, 10, "None", "W v. W/2d6 damage", "None", ["Special"]),
        ("Industrial Base", "wealth", 6, 20, 14, "None", "W v. W/2d6 damage", "1d8 damage", ["Special"]),
        ("Master Artificer", "wealth", 6, 18, 4, "Medium", "W v. W/2d8 damage", "None", ["Special"]),
        ("Treasure Hoard", "wealth", 6, 20, 12, "None", "None", "None", ["Special"]),
        ("Ancient Ruin Mine", "wealth", 7, 30, 8, "Low", "W v. W/2d8 damage", "1d10 damage", []),
        ("Economic Stranglehold", "wealth", 7, 25, 15, "None", "W v. W/2d10 damage", "1d8 damage", ["Special"]),
        ("Royal Treasury", "wealth", 7, 25, 12, "None", "None", "1d10 damage", ["Special"]),
        ("Mercantile Empire", "wealth", 8, 40, 16, "None", "W v. W/2d12 damage", "1d10 damage", ["Special"]),
        ("Philosopher's Stone", "wealth", 8, 35, 6, "High", "Special", "None", ["Special"]),
    ]

    all_assets = []
    for name, attr_type, min_rating, cost, hp, magic, attack, counter, qualities in (
        cunning_assets + force_assets + wealth_assets
    ):
        all_assets.append({
            "id": _to_id(name) + f"_{attr_type}",
            "name": name,
            "type": attr_type,
            "min_rating": min_rating,
            "cost": cost,
            "hp": hp,
            "magic_requirement": magic,
            "attack": attack,
            "counterattack": counter,
            "qualities": qualities,
        })

    return all_assets


# ---------------------------------------------------------------------------
# Bestiary (Monsters)
# ---------------------------------------------------------------------------

# Section 5.1.0 Monster and NPC Statistics: four tables of example stat
# lines. The PDF extraction mangles small-caps headings ("noRmal humans",
# "spellcasTeRs", "unnaTuRal enTiTies"), so table headers match
# case-insensitively and rows are matched by shape, not by case.
BESTIARY_SECTION = "5.1.0"

_BESTIARY_TABLES = [
    ("normal_humans", "Normal Humans", "normal humans"),
    ("spellcasters", "Spellcasters", "spellcasters"),
    ("normal_animals", "Normal Animals", "normal animals"),
    ("unnatural_entities", "Unnatural Entities", "unnatural entities"),
]

# One stat line: name, HD, AC (with optional armored "a" flag), Atk (+N with
# optional xN multiattack), Dmg (Wpn[+N] or NdM[+K]), Shock (Wpn[+N][/max],
# None, or N/max or N/-), Move (N'), ML, Inst, Skill (+N), Save (N+).
_BESTIARY_ROW = re.compile(
    r"^(?P<name>.+?)\s+"
    r"(?P<hd>\d+)\s+"
    r"(?P<ac>\d+)\s*(?P<armored>a)?\s+"
    r"(?P<atk>\+\d+)(?:\s+x(?P<attacks>\d+))?\s+"
    r"(?P<dmg>Wpn(?:\+\d+)?|\d+d\d+(?:\+\d+)?)\s+"
    r"(?P<shock>Wpn(?:\+\d+)?(?:/[-\d]+)?|None|\d+/(?:\d+|-))\s+"
    r"(?P<move>\d+)'\s+"
    r"(?P<ml>\d+)\s+(?P<inst>\d+)\s+"
    r"(?P<skill>\+\d+)\s+"
    r"(?P<save>\d+)\s*\+\s*$"
)

_BESTIARY_RULES = [
    ("hp_per_hit_die", "For each hit die a creature has, it rolls 1d8 for its hit points."),
    ("save_target", "Unlike PCs, creatures only have a single save target, usually equal to 15 minus half its hit dice, rounded down; it can't be less than 2+, as a 1 on a saving throw always fails."),
    ("multiattack", "An x2 or x3 notation on Atk means the creature can attack two or three times with a single Main Action, directing them all at a single creature or splitting them up among nearby foes within reach."),
    ("armored_ac", "An 'a' annotation with the AC means the creature wears armor and the AC given is what their usual armor is worth."),
    ("shock_on_miss", "Shock is the damage inflicted on a miss to any foe with an AC at or below the listed maximum; 'Wpn' means the usual Shock damage of the weapon being used; a dash means Shock applies regardless of the foe's AC."),
]


def parse_bestiary(text: str) -> dict:
    """Parse the 5.1.0 Monster and NPC Statistics tables into structured entries.

    Four tables (normal humans, spellcasters, normal animals, unnatural
    entities), 35 example stat lines, each carrying its section ref (5.1.0)
    and table. The rules alongside the tables and the stat block format
    reference ride along so the data file is self-describing.
    """
    entries = []
    for table_id, table_name, header in _BESTIARY_TABLES:
        head_pat = re.compile(re.escape(header) + r"\s+HD", re.IGNORECASE)
        m = head_pat.search(text)
        if not m:
            continue
        start = m.end()
        # The table runs to the next table header, or 5.1.1, or 5.2.0, or end.
        end = len(text)
        for other_id, _other_name, other_header in _BESTIARY_TABLES:
            if other_id == table_id:
                continue
            om = re.compile(re.escape(other_header) + r"\s+HD", re.IGNORECASE).search(text, start)
            if om and om.start() < end:
                end = om.start()
        for stop in ("5.1.1", "5.2.0"):
            sm = re.compile(re.escape(stop)).search(text, start)
            if sm and sm.start() < end:
                end = sm.start()
        for line in text[start:end].splitlines():
            line = line.strip()
            if not line:
                continue
            rm = _BESTIARY_ROW.match(line)
            if not rm:
                continue
            g = rm.groupdict()
            name = g["name"].strip()
            entries.append({
                "id": _to_id(name),
                "name": name,
                "section": BESTIARY_SECTION,
                "table": table_id,
                "table_name": table_name,
                "hd": int(g["hd"]),
                "ac": int(g["ac"]),
                "armored": bool(g["armored"]),
                "atk_bonus": int(g["atk"]),
                "attacks": int(g["attacks"] or 1),
                "dmg": g["dmg"],
                "shock": g["shock"],
                "move_ft": int(g["move"]),
                "ml": int(g["ml"]),
                "instinct": int(g["inst"]),
                "skill": int(g["skill"]),
                "save_target": int(g["save"]),
            })
    return {
        "section": BESTIARY_SECTION,
        "title": "Monster and NPC Statistics",
        "source": "Worlds Without Number System Reference Document",
        "format_reference": {
            "id": "stat_block_format",
            "name": "Stat Block Format",
            "description": "HD (Hit Dice), AC (Armor Class, 'a' = armored), Atk (Attack bonus, xN = multiattack), Dmg (damage, Wpn = the weapon's usual), Shock (shock damage and the max AC it affects), Move (feet per round), ML (Morale), Inst (Instinct), Skill (general skill bonus), Save (saving throw target)",
        },
        "rules": [
            {"id": rid, "section": BESTIARY_SECTION, "rule": r}
            for rid, r in _BESTIARY_RULES
        ],
        "entries": entries,
    }


# ---------------------------------------------------------------------------
# Spells
# ---------------------------------------------------------------------------

def parse_spells(text: str) -> list[dict]:
    """Parse spells from the SRD."""
    spells = []

    # High Magic spells (section 4.4.0)
    # Elementalist spells (section 4.5.0)
    # Necromancer spells (section 4.6.0)

    spell_traditions = [
        ("high_magic", "High Magic", "4.4.0"),
        ("elementalist", "Elementalist", "4.5.0"),
        ("necromancer", "Necromancer", "4.6.0"),
    ]

    for tradition_id, tradition_name, section in spell_traditions:
        section_start = text.find(f"{section}")
        if section_start == -1:
            continue

        # Find next major section
        next_sections = ["4.5.0", "4.6.0", "4.7.0", "5.0.0"]
        section_end = len(text)
        for ns in next_sections:
            pos = text.find(ns, section_start + 100)
            if pos != -1 and pos < section_end:
                section_end = pos

        spell_text = text[section_start:section_end]

        # Spells follow pattern: "Spell Name\nLevel X" or "Spell Name (Level X)"
        # Look for level indicators
        spell_pattern = re.compile(
            r"([A-Z][A-Za-z\s']+?)\s*\n\s*(?:Level\s+(\d+))",
            re.MULTILINE,
        )

        for match in spell_pattern.finditer(spell_text):
            name = match.group(1).strip()
            level = int(match.group(2))

            # Skip false positives (headers, etc.)
            if len(name) > 50 or len(name) < 3:
                continue
            if any(w in name.lower() for w in ["section", "chapter", "page"]):
                continue

            spells.append({
                "id": _to_id(name),
                "name": name,
                "tradition": tradition_id,
                "tradition_name": tradition_name,
                "level": level,
            })

    return spells


# ---------------------------------------------------------------------------
# Backgrounds
# ---------------------------------------------------------------------------

def parse_backgrounds(text: str) -> list[dict]:
    """Parse example backgrounds from the SRD."""
    # The SRD provides a format and two examples (Artisan, Barbarian)
    # Plus the growth/learning table format
    backgrounds = [
        {
            "id": "artisan",
            "name": "Artisan",
            "free_skill": "Craft",
            "growth": ["+1 Any Stat", "+2 Physical", "+2 Physical", "+2 Mental", "Exert", "Any Skill"],
            "learning": ["Connect", "Convince", "Craft", "Craft", "Exert", "Know", "Notice", "Trade"],
        },
        {
            "id": "barbarian",
            "name": "Barbarian",
            "free_skill": "Survive",
            "growth": ["+1 Any Stat", "+2 Physical", "+2 Physical", "+2 Mental", "Exert", "Any Skill"],
            "learning": ["Any Combat", "Connect", "Exert", "Lead", "Notice", "Punch", "Sneak", "Survive"],
        },
    ]
    return backgrounds


# ---------------------------------------------------------------------------
# Equipment (Armor + Weapons)
# ---------------------------------------------------------------------------

def parse_equipment(text: str) -> dict:
    """Parse armor and weapon tables."""
    armor = [
        {"id": "no_armor", "name": "No Armor", "ac": 10, "encumbrance": 0, "cost": 0, "type": "none"},
        {"id": "buff_coat", "name": "Buff Coat", "ac": 12, "encumbrance": 1, "cost": 10, "type": "light"},
        {"id": "quilted_armor", "name": "Quilted Armor", "ac": 12, "encumbrance": 1, "cost": 15, "type": "light"},
        {"id": "leather_armor", "name": "Leather Armor", "ac": 13, "encumbrance": 1, "cost": 20, "type": "light"},
        {"id": "linothorax", "name": "Linothorax", "ac": 13, "encumbrance": 1, "cost": 15, "type": "light"},
        {"id": "pieced_mail", "name": "Pieced Mail", "ac": 14, "encumbrance": 2, "cost": 30, "type": "medium"},
        {"id": "brigandine", "name": "Brigandine", "ac": 15, "encumbrance": 2, "cost": 50, "type": "medium"},
        {"id": "chain_mail", "name": "Chain Mail", "ac": 15, "encumbrance": 2, "cost": 40, "type": "medium"},
        {"id": "plate_armor", "name": "Plate Armor", "ac": 17, "encumbrance": 3, "cost": 60, "type": "heavy"},
        {"id": "full_plate", "name": "Full Plate", "ac": 18, "encumbrance": 3, "cost": 100, "type": "heavy"},
        {"id": "shield", "name": "Shield", "ac": 1, "encumbrance": 1, "cost": 10, "type": "shield"},
    ]

    weapons = [
        {"id": "small_weapon", "name": "Small Weapon", "damage": "1d6", "shock": "1/AC 15", "attribute": "Str/Dex", "encumbrance": 1, "cost": 3, "traits": ["Subtle"]},
        {"id": "medium_weapon", "name": "Medium Weapon", "damage": "1d8", "shock": "2/AC 13", "attribute": "Str/Dex", "encumbrance": 1, "cost": 5, "traits": []},
        {"id": "large_weapon", "name": "Large Weapon", "damage": "1d10", "shock": "3/AC 15", "attribute": "Str", "encumbrance": 2, "cost": 7, "traits": ["Two-handed"]},
        {"id": "great_weapon", "name": "Great Weapon", "damage": "1d12", "shock": "5/AC 18", "attribute": "Str", "encumbrance": 2, "cost": 10, "traits": ["Two-handed"]},
        {"id": "small_bow", "name": "Small Bow", "damage": "1d6", "shock": "None", "attribute": "Dex", "encumbrance": 1, "cost": 5, "traits": ["Range 50/100"]},
        {"id": "large_bow", "name": "Large Bow", "damage": "1d8", "shock": "None", "attribute": "Dex", "encumbrance": 2, "cost": 7, "traits": ["Range 100/150", "Two-handed"]},
        {"id": "crossbow", "name": "Crossbow", "damage": "1d10", "shock": "None", "attribute": "Dex", "encumbrance": 2, "cost": 15, "traits": ["Range 100/150", "Two-handed", "Reload"]},
        {"id": "thrown_weapon", "name": "Thrown Weapon", "damage": "1d6", "shock": "None", "attribute": "Str/Dex", "encumbrance": 1, "cost": 3, "traits": ["Range 20/40"]},
    ]

    return {"armor": armor, "weapons": weapons}


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

def _to_id(name: str) -> str:
    """Convert a name to a snake_case ID."""
    return re.sub(r"[^a-z0-9]+", "_", name.lower()).strip("_")


def _clean_text(text: str) -> str:
    """Clean extracted PDF text: collapse whitespace, remove page numbers."""
    text = re.sub(r"\n\d+\s*$", "", text, flags=re.MULTILINE)  # page numbers
    text = re.sub(r"=== PAGE \d+ ===", "", text)
    text = re.sub(r"\s+", " ", text)
    return text.strip()


# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------

def main():
    if len(sys.argv) < 2:
        print(f"Usage: {sys.argv[0]} <path-to-wwn-srd.pdf>", file=sys.stderr)
        sys.exit(1)

    pdf_path = sys.argv[1]
    if not Path(pdf_path).exists():
        print(f"File not found: {pdf_path}", file=sys.stderr)
        sys.exit(1)

    # Determine output directory
    script_dir = Path(__file__).resolve().parent
    output_dir = script_dir.parent / "src-tauri" / "data" / "wwn"
    output_dir.mkdir(parents=True, exist_ok=True)

    print(f"Parsing WWN SRD from: {pdf_path}")
    print(f"Output directory: {output_dir}")

    text = extract_text(pdf_path)
    print(f"Extracted {len(text)} characters of text")

    # Parse each category
    categories = {
        "skills": parse_skills(),
        "foci": parse_foci(text),
        "classes": parse_classes(text),
        "factions": parse_faction_assets(text),
        "spells": parse_spells(text),
        "backgrounds": parse_backgrounds(text),
        "equipment": parse_equipment(text),
        "bestiary": parse_bestiary(text),
    }

    for name, data in categories.items():
        output_path = output_dir / f"{name}.json"
        with open(output_path, "w") as f:
            json.dump(data, f, indent=2)

        # Report count
        if isinstance(data, list):
            count = len(data)
        elif isinstance(data, dict):
            count = sum(
                len(v) if isinstance(v, list) else 1
                for v in data.values()
            )
        else:
            count = 1
        print(f"  {name}.json: {count} entries")

    print("\nDone! JSON files written to src-tauri/data/wwn/")


if __name__ == "__main__":
    main()
