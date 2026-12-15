//! Encounters (D-062): combat the engine runs and the model voices. The log
//! holds `combat` lines (JSON events); the encounter's state is *folded* from
//! them, so Rewind and Retry fold it back like scene tracks. Dice are seeded by
//! the session and the event's place among the combat dice, so no rerolling.
//!
//! This is the small d20 core: attack = d20 + bonus against the target's AC,
//! damage comes off HP. Packs (WWN first) bring their own numbers later; the
//! shapes here are what a pack fills in. Death is a pack setting, off by
//! default: at 0 HP a combatant is *down*, not dead.

use serde::{Deserialize, Serialize};

use crate::checks::Shape;
use crate::{chance, rounds, rules};

pub mod fight;
mod hooks;
pub mod link;
pub use hooks::COMBAT;
pub use link::Link;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    /// The party and its supporters: the left of the screen.
    Party,
    /// The conflict side: the right, whoever owns it (even a player who is the DM).
    Opposition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Zone {
    Engaged,
    Near,
    Far,
}

/// What a character brings to a fight. Lives in the character's Kyma sidecar,
/// never in the card JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CombatSheet {
    pub hp: i32,
    pub ac: i32,
    /// Initiative bonus: how quick and agile they are (d20 + this). -2..+4.
    #[serde(default)]
    pub init: i32,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub name: String,
    /// Added to the d20.
    pub bonus: i32,
    /// Damage on a hit; negative heals an ally.
    pub amount: i32,
    /// Damage dice such as "1d8+2"; when set, rolled instead of `amount` (a heal rolls it too). Empty = the fixed amount.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dice: String,
    pub reach: Zone,
    /// A rider on a hit: a poison, a burn. May take hold, for extra damage.
    #[serde(default)]
    pub effect: Option<Effect>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub name: String,
    /// Percent chance it takes hold on a hit.
    pub chance: i32,
    /// Extra damage when it does.
    pub extra: i32,
}

impl Default for CombatSheet {
    /// What an imported card with no sheet gets.
    fn default() -> Self {
        Self { hp: 10, ac: 10, init: 0, actions: vec![Action { name: "Strike".into(), bonus: 2, amount: 3, dice: String::new(), reach: Zone::Engaged, effect: None }] }
    }
}

impl CombatSheet {
    /// Keep a sheet inside what the engine can run: sane numbers, 1 to 4 actions.
    pub fn tidy(mut self) -> Self {
        self.hp = self.hp.clamp(1, 200);
        self.ac = self.ac.clamp(5, 25);
        self.init = self.init.clamp(-2, 4);
        self.actions.retain(|a| !a.name.trim().is_empty());
        self.actions.truncate(4);
        for a in &mut self.actions {
            a.name = a.name.trim().to_string();
            a.bonus = a.bonus.clamp(-5, 10);
            // Dice that don't parse are dropped; dice that do set the average, keeping a heal's sign.
            a.dice = match parse_dice(&a.dice) {
                Some((n, s, k)) => {
                    let avg = (n as f64 * (s as f64 + 1.0) / 2.0 + k as f64).round() as i32;
                    a.amount = if a.amount < 0 { -avg } else { avg };
                    a.dice.trim().to_string()
                }
                None => String::new(),
            };
            a.amount = a.amount.clamp(-20, 30);
            a.effect = a.effect.take().filter(|e| !e.name.trim().is_empty() && e.chance > 0 && e.extra > 0).map(|e| Effect { name: e.name.trim().to_string(), chance: e.chance.clamp(1, 100), extra: e.extra.clamp(1, 12) });
        }
        if self.actions.is_empty() {
            self.actions = Self::default().actions;
        }
        self
    }

    pub fn action(&self, name: &str) -> Option<&Action> {
        self.actions.iter().find(|a| a.name.eq_ignore_ascii_case(name.trim()))
    }
}

/// Where a blow landed on the body: `id` is a spot or region on the target's
/// body (`forearm_l`), `label` the words for it ("left forearm").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub id: String,
    pub label: String,
    /// What the blow did to that place, in words for the narrator (a limb that
    /// can no longer work); empty when nothing changed.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// HP of the blow that armour turned aside (D-291); the fight takes it off the damage.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub soak: i32,
}

/// A fighter entering the encounter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entrant {
    /// A cast member's id, or a made-up monster's own id.
    pub id: String,
    pub name: String,
    pub side: Side,
    pub sheet: CombatSheet,
    pub zone: Zone,
    pub initiative: i32,
    /// What it is and how it fights (monsters); told to the model.
    #[serde(default)]
    pub note: String,
    /// In DM mode, an opposition fighter the DM handed to Kyma (D-153).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kyma: bool,
    /// The monster kind it is one of (`engine::kinds`), for what's learned
    /// about its kind (D-147) and the mods that read the kind's other slots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind_id: Option<String>,
    /// HP the fight starts them on, carried over from the last fight (D-142);
    /// none: the sheet's full HP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hp: Option<i32>,
}

/// The table rules combat declares (see `engine::rules`).
pub static RULES: &[rules::RuleDef] = &[
    rules::RuleDef { id: "combat.carry_over", label: "Health carries from one fight to the next", options: &["on", "off"], default: "on" },
    rules::RuleDef { id: "combat.bleeding", label: "Open wounds bleed each round", options: &["on", "off"], default: "on" },
    rules::RuleDef { id: "combat.wounds", label: "Wounds on the body", options: &["off", "fantasy"], default: "off" },
];

/// A session's value for one of combat's rules.
pub fn rule(conn: &Connection, session_id: &str, id: &str) -> String {
    rules::value(conn, RULES, session_id, id)
}

/// Whoever fought in `last` starts the next fight where they were left (D-142).
/// Monsters are new each time, so they start full.
pub fn carry_over(entrants: &mut [Entrant], last: &State) {
    for e in entrants.iter_mut().filter(|e| !e.id.starts_with("mon:")) {
        if let Some(f) = last.fighter(&e.id) {
            e.hp = Some(f.hp);
        }
    }
}

/// What a fighter means to do this round (F1, D-138): declared before anyone
/// rolls, resolved in initiative order. NPCs' intents are shown to the player
/// before they choose (telegraphed, D-144).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Intent {
    pub actor: String,
    /// attack | heal | social | attempt | hold
    pub kind: String,
    /// A move from the sheet (attack, heal), a social move (`SOCIAL`), or
    /// for an attempt what is tried ("jump the gap").
    pub action: String,
    /// A fighter id; empty for a hold, and for an attempt aimed at nobody.
    #[serde(default)]
    pub target: String,
    /// The telegraph: one line of what they mean to do, in words.
    #[serde(default)]
    pub line: String,
    /// In character, why (an ally following, adapting to or refusing an order).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// The player's how bonus (-3..3, D-067), read when they declared.
    #[serde(default)]
    pub style: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// An attempt's difficulty (WWN: 6 easy, 8 typical, 10 hard).
    #[serde(default)]
    pub dc: i32,
    /// The model gave nothing usable: the engine picked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pick: bool,
}

/// Moves everyone has that do no damage (r4 §2.2): an opposed d20 that sets a
/// condition on the target. A bark is a Distract, never a Bite.
pub const SOCIAL: [&str; 4] = ["Distract", "Taunt", "Trick", "Demand surrender"];

/// The social move a name stands for ("Feint" is a Trick, "Challenge" a Taunt).
pub fn social_move(name: &str) -> Option<&'static str> {
    let n = name.trim().to_lowercase();
    match n.as_str() {
        "distract" | "bark" | "draw attention" => Some("Distract"),
        "taunt" | "challenge" | "provoke" => Some("Taunt"),
        "trick" | "feint" | "bluff" => Some("Trick"),
        _ if n.starts_with("demand") || n.contains("surrender") || n == "intimidate" => Some("Demand surrender"),
        _ => None,
    }
}

/// One line of the combat log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "lowercase")]
pub enum Event {
    /// Combat begins; initiative is already rolled.
    /// `dm`: the player runs the opposition; the cast is the party.
    Start {
        entrants: Vec<Entrant>,
        #[serde(default)]
        dm: bool,
    },
    /// Someone acts. `described` is the how: a stance or trick that earned
    /// `style` (-3..=3) with the reason in `why`, applied by the engine.
    Act {
        actor: String,
        action: String,
        target: String,
        die: i32,
        style: i32,
        why: String,
        /// critical | hit | miss | fumble
        result: String,
        /// HP change applied to the target (negative = damage).
        delta: i32,
        /// A rider that took hold on this hit.
        #[serde(default)]
        effect: Option<String>,
        /// How the damage or heal was rolled, e.g. "1d8+2: 5+2 = 7"; a fixed amount is just its number, e.g. "5"; empty when no hit.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        dmg: String,
        /// What conditions added to the roll (a distracted target -2 AC is +2 here).
        #[serde(default, skip_serializing_if = "is_zero")]
        edge: i32,
        /// Where the blow landed, when a mod on `fight.where` placed it (D-291).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Hit>,
    },
    /// Someone moves to another zone.
    Move { actor: String, to: Zone },
    /// The fight is over: a side is down or someone fled.
    End { reason: String },
    /// What fighters mean to do this round, from the declare call (or the
    /// player's own choice: `chosen`). A later intent for the same actor
    /// replaces the earlier one. `ms` and `calls`: how long the model took and
    /// how many calls it needed (one, then per side, then the engine's pick).
    Declare {
        round: u32,
        intents: Vec<Intent>,
        #[serde(default)]
        chosen: bool,
        #[serde(default)]
        ms: u64,
        #[serde(default)]
        calls: u32,
    },
    /// A non-damaging move: an opposed d20 (`die` against `against`); on a
    /// success the target takes `condition`.
    Social {
        actor: String,
        action: String,
        target: String,
        die: i32,
        against: i32,
        style: i32,
        why: String,
        /// success | fail
        result: String,
        #[serde(default)]
        condition: Option<String>,
    },
    /// Anything physical that isn't an attack: 2d6 + how against a difficulty.
    Attempt {
        actor: String,
        what: String,
        dice: Vec<i32>,
        style: i32,
        dc: i32,
        result: String,
    },
    /// Nothing they meant to do is left to do: they hold and guard (attacks on
    /// them -2 until their next turn).
    Hold { actor: String, why: String },
    /// The player's declared action went stale before it came round (their
    /// target fell): the round pauses and they choose again (D-145).
    Stale { actor: String, why: String },
    /// In DM mode, an opposition fighter handed to Kyma or taken back (D-153).
    Hand { id: String, kyma: bool },
    /// An open wound bleeds at the round's end: `hp` lost, from `label` (D-291).
    Bleed {
        target: String,
        hp: i32,
        label: String,
    },
    /// Between fights: rest, first aid, a potion or magic mends these fighters
    /// (D-142). `hp` is what each gets back; none: all of it.
    Rest {
        ids: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hp: Option<i32>,
        why: String,
    },
}

fn is_zero(n: &i32) -> bool {
    *n == 0
}

/// A combatant mid-fight, derived.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Fighter {
    pub entrant: Entrant,
    pub hp: i32,
    pub down: bool,
    /// distracted, defending, provoked:<id>, yielded. All but yielded last
    /// until the fighter's own next action.
    pub conditions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct State {
    pub active: bool,
    /// The player is the dungeon master: they act for the opposition.
    pub dm: bool,
    pub round: u32,
    /// Initiative order, highest first; ties go to the party.
    pub order: Vec<String>,
    pub fighters: Vec<Fighter>,
    /// Index into `order` of whose turn it is.
    pub turn: usize,
    /// This round's intents, one per fighter, in the order declared.
    pub pending: Vec<Intent>,
    /// The player's own action went stale: why, until they choose again.
    pub stale: Option<String>,
    /// What other mods add to each attacker's roll on each target, through
    /// the `fight.edge` extension point (`Link::edges`); filled in by the
    /// caller, never folded or stored.
    #[serde(skip)]
    pub edges: Vec<(String, String, i32)>,
    /// Moves a fighter can't use right now, `(fighter, move, why)`, through
    /// the `fight.gear` extension point (`Link::barred`): a weapon move with
    /// the weapon out of hand. Filled in by the caller like `edges`.
    #[serde(skip)]
    pub barred: Vec<(String, String, String)>,
}

/// What a fighter falls back on when every move they have needs a weapon they no longer hold.
pub const UNARMED: &str = "Unarmed strike";

fn unarmed() -> Action {
    Action { name: UNARMED.into(), bonus: 0, amount: 1, dice: "1d2".into(), reach: Zone::Engaged, effect: None }
}

impl State {
    /// Why `fighter` can't use `action` now, if a link said so.
    pub fn barred_why(&self, fighter: &str, action: &str) -> Option<&str> {
        self.barred.iter().find(|(f, a, _)| f == fighter && a.eq_ignore_ascii_case(action)).map(|(_, _, w)| w.as_str())
    }
    pub fn fighter(&self, id: &str) -> Option<&Fighter> {
        self.fighters.iter().find(|f| f.entrant.id == id)
    }

    fn fighter_mut(&mut self, id: &str) -> Option<&mut Fighter> {
        self.fighters.iter_mut().find(|f| f.entrant.id == id)
    }

    /// Does the player decide this fighter's turn?
    pub fn player_acts_for(&self, id: &str, player_id: &str) -> bool {
        if self.dm {
            self.fighter(id).is_some_and(|f| f.entrant.side == Side::Opposition && !f.entrant.kyma)
        } else {
            id == player_id
        }
    }

    pub fn active_id(&self) -> Option<&str> {
        self.active.then(|| self.order.get(self.turn).map(String::as_str)).flatten()
    }

    /// A side with everyone down has lost.
    pub fn beaten_side(&self) -> Option<Side> {
        [Side::Party, Side::Opposition]
            .into_iter()
            .find(|s| self.fighters.iter().filter(|f| f.entrant.side == *s).all(|f| f.down) && self.fighters.iter().any(|f| f.entrant.side == *s))
    }

    pub fn intent(&self, id: &str) -> Option<&Intent> {
        self.pending.iter().find(|i| i.actor == id)
    }

    /// Standing fighters, in initiative order, still without an intent this
    /// round: the ones the player decides (`mine`) or the others.
    pub fn undeclared(&self, player_id: &str, mine: bool) -> Vec<String> {
        self.order
            .iter()
            .filter(|id| self.fighter(id).is_some_and(|f| !f.down) && self.intent(id).is_none() && self.player_acts_for(id, player_id) == mine)
            .cloned()
            .collect()
    }

    /// What the fight waits on: `declare` (the model decides the others),
    /// `choose` (the player), `resolve` (the engine), or `None` when it's over.
    pub fn phase(&self, player_id: &str) -> Option<&'static str> {
        rounds::phase(self.active, !self.undeclared(player_id, false).is_empty(), !self.undeclared(player_id, true).is_empty())
    }

    pub fn has(&self, id: &str, condition: &str) -> bool {
        self.fighter(id).is_some_and(|f| f.conditions.iter().any(|c| c == condition))
    }

    /// Who provoked this fighter, if anyone.
    pub fn provoker(&self, id: &str) -> Option<&str> {
        self.fighter(id)?.conditions.iter().find_map(|c| c.strip_prefix("provoked:"))
    }

    /// Advance to the next fighter still standing; a full lap is a new round,
    /// and a new round has no intents yet.
    fn advance(&mut self) {
        let fighters = &self.fighters;
        if rounds::advance(&self.order, &mut self.turn, &mut self.round, |id| fighters.iter().any(|f| f.entrant.id == id && !f.down)) {
            self.pending.clear();
        }
    }
}

/// Fold the combat events of a session (oldest first) into a state.
pub fn fold(events: &[Event]) -> State {
    let mut s = State::default();
    for e in events {
        match e {
            Event::Start { entrants, dm } => {
                let order = rounds::order(entrants, |e| e.initiative, |e| e.side == Side::Opposition);
                s = State {
                    active: true,
                    dm: *dm,
                    round: 1,
                    order: order.iter().map(|e| e.id.clone()).collect(),
                    fighters: entrants.iter().map(|e| Fighter { hp: e.hp.map_or(e.sheet.hp, |h| h.clamp(1, e.sheet.hp.max(1))), down: false, conditions: vec![], entrant: e.clone() }).collect(),
                    turn: 0,
                    pending: vec![],
                    stale: None,
                    edges: vec![],
                    barred: vec![],
                };
                s.skip_down();
            }
            Event::Act { actor, target, delta, .. } if s.active => {
                s.spent(actor);
                if let Some(f) = s.fighter_mut(target) {
                    f.hp = (f.hp + delta).clamp(0, f.entrant.sheet.hp);
                    f.down = f.hp == 0 || f.conditions.iter().any(|c| c == "yielded");
                }
                s.next();
            }
            Event::Social { actor, target, condition, .. } if s.active => {
                s.spent(actor);
                if let (Some(c), Some(f)) = (condition, s.fighter_mut(target)) {
                    f.conditions.retain(|x| x != c && !(c.starts_with("provoked:") && x.starts_with("provoked:")));
                    f.conditions.push(c.clone());
                    if c == "yielded" {
                        f.down = true;
                    }
                }
                s.next();
            }
            Event::Attempt { actor, .. } if s.active => {
                s.spent(actor);
                s.next();
            }
            Event::Hold { actor, .. } if s.active => {
                s.spent(actor);
                if let Some(f) = s.fighter_mut(actor) {
                    f.conditions.push("defending".into());
                }
                s.next();
            }
            Event::Move { actor, to } if s.active => {
                if let Some(f) = s.fighter_mut(actor) {
                    f.entrant.zone = *to;
                }
                s.advance();
            }
            Event::Declare { intents, chosen, .. } if s.active => {
                for i in intents {
                    s.pending.retain(|p| p.actor != i.actor);
                    s.pending.push(i.clone());
                }
                if *chosen {
                    s.stale = None;
                }
            }
            Event::Stale { actor, why } if s.active => {
                s.pending.retain(|p| &p.actor != actor);
                s.stale = Some(why.clone());
            }
            Event::Hand { id, kyma } => {
                if let Some(f) = s.fighter_mut(id) {
                    f.entrant.kyma = *kyma;
                }
                // A fighter changing hands declares afresh.
                s.pending.retain(|p| &p.actor != id);
            }
            Event::End { .. } => s.active = false,
            Event::Bleed { target, hp, .. } if s.active => {
                if let Some(f) = s.fighter_mut(target) {
                    f.hp = (f.hp - hp).clamp(0, f.entrant.sheet.hp);
                    f.down = f.hp == 0 || f.conditions.iter().any(|c| c == "yielded");
                }
                s.skip_down();
            }
            Event::Rest { ids, hp, .. } if !s.active => {
                for id in ids {
                    if let Some(f) = s.fighter_mut(id) {
                        f.hp = hp.map_or(f.entrant.sheet.hp, |h| f.hp + h).clamp(0, f.entrant.sheet.hp);
                        f.down = f.hp == 0;
                    }
                }
            }
            _ => {}
        }
    }
    s
}

impl State {
    /// A fighter's own action ends what lasted until it: distracted, defending, provoked.
    fn spent(&mut self, actor: &str) {
        if let Some(f) = self.fighter_mut(actor) {
            rounds::lapse(&mut f.conditions, &["yielded"]);
        }
        self.stale = None;
    }

    /// After an action: the fight ends when a side is down, else the next turn.
    fn next(&mut self) {
        if self.beaten_side().is_some() {
            self.active = false;
        } else {
            self.advance();
        }
    }

    /// The first turn goes to someone standing.
    fn skip_down(&mut self) {
        if self.order.get(self.turn).and_then(|id| self.fighter(id)).is_some_and(|f| f.down) {
            self.advance();
        }
    }
}

/// The d20 for a session's `n`th combat die (0-based).
pub fn d20(session_id: &str, n: usize) -> i32 {
    chance::roll(&chance::combat_key(session_id, n, None), crate::dice::D20.sides())
}

/// Parse damage dice: "NdS", "NdS+K", "NdS-K" or "dS" (N = 1). N is 1..=10,
/// S is 2..=20, K is -10..=20. Whitespace and case don't matter.
pub fn parse_dice(s: &str) -> Option<(i32, i32, i32)> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    let (n, rest) = s.split_once('d')?;
    let n = if n.is_empty() { 1 } else { n.parse::<i32>().ok().filter(|n| (1..=10).contains(n))? };
    let k_at = rest.find(['+', '-']).unwrap_or(rest.len());
    let sides = rest[..k_at].parse::<i32>().ok().filter(|s| (2..=20).contains(s))?;
    let k = if k_at == rest.len() { 0 } else { rest[k_at..].parse::<i32>().ok().filter(|k| (-10..=20).contains(k))? };
    Some((n, sides, k))
}

/// Roll damage dice for the session's `n`th combat roll. Each die has its own
/// seed. `count_mult` 2 doubles the dice (a critical). Returns the total (the
/// sum plus the modifier, at least 1) and the individual dice.
pub fn roll_dice(session_id: &str, n: usize, spec: (i32, i32, i32), count_mult: i32) -> (i32, Vec<i32>) {
    let (count, sides, k) = spec;
    let rolls: Vec<i32> = (0..count * count_mult)
        .map(|i| chance::roll(&chance::combat_key(session_id, n, Some(&format!("dmg:{i}"))), sides as u64))
        .collect();
    let total = (rolls.iter().sum::<i32>() + k).max(1);
    (total, rolls)
}

/// The log's account of a dice roll, e.g. "2d8+2: 5+3+2 = 10".
fn dice_text(spec: (i32, i32, i32), count_mult: i32, rolls: &[i32], total: i32) -> String {
    let (count, sides, k) = spec;
    let k_txt = match k {
        0 => String::new(),
        k if k > 0 => format!("+{k}"),
        k => k.to_string(),
    };
    let sum = rolls.iter().map(i32::to_string).collect::<Vec<_>>().join("+");
    format!("{}d{sides}{k_txt}: {sum}{k_txt} = {total}", count * count_mult)
}

/// Resolve one action against a target now. A 20 always hits and doubles the
/// damage (the dice, when it has them); a 1 always misses. Healing (negative
/// amount) needs no roll to hit, but its dice are still rolled.
pub fn resolve(state: &State, session_id: &str, dice_used: usize, actor: &str, action: &str, target: &str, style: i32, why: &str) -> Result<Event, String> {
    if !state.active {
        return Err("There's no fight going.".into());
    }
    let a = state.fighter(actor).ok_or("That one isn't in the fight.")?;
    if a.down {
        return Err(format!("{} is down.", a.entrant.name));
    }
    let t = state.fighter(target).ok_or("That target isn't in the fight.")?;
    let bare = unarmed();
    let act = a.entrant.sheet.action(action).or_else(|| (action == UNARMED).then_some(&bare)).ok_or_else(|| format!("{} has no action called {action}.", a.entrant.name))?;
    let style = style.clamp(-3, 3);
    let dice = parse_dice(&act.dice);
    // Damage (or heal) for a roll of `mult` times the dice; fixed when there are no dice.
    let amount_for = |mult: i32| match dice {
        Some(spec) => {
            let (total, rolls) = roll_dice(session_id, dice_used, spec, mult);
            (total, dice_text(spec, mult, &rolls, total))
        }
        None => (act.amount.abs() * mult, (act.amount.abs() * mult).to_string()),
    };
    if act.amount < 0 {
        let (heal, dmg) = amount_for(1);
        return Ok(Event::Act {
            actor: actor.into(),
            action: act.name.clone(),
            target: target.into(),
            die: 0,
            style,
            why: why.into(),
            result: "hit".into(),
            delta: heal,
            effect: None,
            dmg,
            edge: 0,
            at: None,
        });
    }
    let edge = edge_of(state, actor, target);
    let die = d20(session_id, dice_used);
    let total = die + act.bonus + style + edge;
    let result = match die {
        20 => "critical",
        1 => "fumble",
        _ if total >= t.entrant.sheet.ac => "hit",
        _ => "miss",
    };
    let (mut delta, dmg) = match result {
        "critical" | "hit" => {
            let (dmg, text) = amount_for(if result == "critical" { 2 } else { 1 });
            (-dmg, text)
        }
        _ => (0, String::new()),
    };
    let mut effect = None;
    if let (Some(e), true) = (&act.effect, delta < 0) {
        // A 0-based percentile: under the rider's chance, it takes hold.
        if chance::roll(&chance::combat_key(session_id, dice_used, Some("rider")), 100) - 1 < e.chance {
            delta -= e.extra;
            effect = Some(e.name.clone());
        }
    }
    Ok(Event::Act { actor: actor.into(), action: act.name.clone(), target: target.into(), die, style, why: why.into(), result: result.into(), delta, effect, dmg, edge, at: None })
}

/// What conditions add to an attack roll: a distracted attacker -2, a
/// distracted target +2 (its guard is down), a guarding target -2, and a
/// provoked attacker -2 on anyone but who provoked it.
pub fn edge_of(state: &State, actor: &str, target: &str) -> i32 {
    let mut e = 0;
    if state.has(actor, "distracted") {
        e -= 2;
    }
    if state.has(target, "distracted") {
        e += 2;
    }
    if state.has(target, "defending") {
        e -= 2;
    }
    if state.provoker(actor).is_some_and(|p| p != target) {
        e -= 2;
    }
    e + state.edges.iter().filter(|(a, t, _)| a == actor && t == target).map(|(_, _, b)| *b).sum::<i32>()
}

/// A seeded die for the `n`th combat line, `tag` keeping it apart from that line's other dice.
fn die(session_id: &str, n: usize, tag: &str, sides: u64) -> i32 {
    chance::roll(&chance::combat_key(session_id, n, Some(tag)), sides)
}

/// A social move (`SOCIAL`): the actor's d20 + how against the target's d20;
/// ties go to the target. On a success: Distract and Trick leave the target
/// distracted, Taunt leaves it provoked by the actor, and Demand surrender
/// makes a target at half HP or less yield (out of the fight) and only
/// unsettles a healthier one (distracted). Morale comes later (F6).
pub fn social(state: &State, session_id: &str, n: usize, actor: &str, action: &str, target: &str, style: i32, why: &str) -> Result<Event, String> {
    let a = state.fighter(actor).ok_or("That one isn't in the fight.")?;
    if a.down {
        return Err(format!("{} is down.", a.entrant.name));
    }
    let t = state.fighter(target).ok_or("That target isn't in the fight.")?;
    let action = social_move(action).ok_or_else(|| format!("{action} isn't a move everyone has."))?;
    let style = style.clamp(-3, 3);
    let die = d20(session_id, n) + style + if state.has(actor, "distracted") { -2 } else { 0 };
    let against = self::die(session_id, n, "against", 20);
    let won = die > against;
    let condition = won.then(|| match action {
        "Taunt" => format!("provoked:{actor}"),
        "Demand surrender" if t.hp * 2 <= t.entrant.sheet.hp => "yielded".into(),
        _ => "distracted".into(),
    });
    Ok(Event::Social { actor: actor.into(), action: action.into(), target: target.into(), die, against, style, why: why.into(), result: if won { "success" } else { "fail" }.into(), condition })
}

/// An attempt (r4 §2.2): 2d6 + how against a difficulty, WWN's skill check
/// without the skill and attribute, which come with F4.
pub fn attempt(session_id: &str, n: usize, actor: &str, what: &str, style: i32, dc: i32) -> Event {
    let dice = vec![die(session_id, n, "2d6:0", 6), die(session_id, n, "2d6:1", 6)];
    let style = style.clamp(-3, 3);
    let dc = if dc <= 0 { 8 } else { dc.clamp(5, 14) };
    let result = if dice.iter().sum::<i32>() + style >= dc { "success" } else { "fail" };
    Event::Attempt { actor: actor.into(), what: what.trim().into(), dice, style, dc, result: result.into() }
}

/// The next settled event of a round (F1): the fighter whose turn it is
/// carries out what they declared, checked against what has happened since.
/// `None` while the player still has to choose. An NPC whose target fell
/// turns on the one who provoked it or the first foe still standing (an
/// ally's heal goes to the most hurt ally), or holds; the player's own stale
/// action pauses the round instead (D-145).
pub fn settle(state: &State, session_id: &str, n: usize, player_id: &str) -> Result<Option<Event>, String> {
    if state.phase(player_id) != Some("resolve") {
        return Ok(None);
    }
    let Some(actor) = state.active_id().map(str::to_string) else { return Ok(None) };
    let f = state.fighter(&actor).ok_or("That one isn't in the fight.")?;
    let mine = state.player_acts_for(&actor, player_id);
    let Some(i) = state.intent(&actor).cloned() else {
        return Ok((!mine).then(|| Event::Hold { actor: actor.clone(), why: "no plan this round".into() }));
    };
    let side = f.entrant.side;
    let standing = |id: &str, same: bool| state.fighter(id).is_some_and(|x| !x.down && (x.entrant.side == side) == same);
    let style = if mine && !state.dm { i.style } else { 0 };
    let why = if i.why.is_empty() { i.line.clone() } else { i.why.clone() };
    let fallen = state.fighter(&i.target).map_or("Your target".to_string(), |t| t.entrant.name.clone());
    let stale = |what: &str| Event::Stale { actor: actor.clone(), why: format!("{fallen} {what} before {}'s turn came round. Choose again.", f.entrant.name) };
    Ok(Some(match i.kind.as_str() {
        "attempt" => attempt(session_id, n, &actor, &i.action, style, i.dc),
        "hold" => Event::Hold { actor: actor.clone(), why: if i.reason.is_empty() { "waits".into() } else { i.reason.clone() } },
        "heal" => {
            let target = if state.fighter(&i.target).is_some_and(|t| t.entrant.side == side) {
                Some(i.target.clone())
            } else {
                state.fighters.iter().filter(|x| x.entrant.side == side && !x.down).min_by_key(|x| x.hp * 100 / x.entrant.sheet.hp.max(1)).map(|x| x.entrant.id.clone())
            };
            let heals = || f.entrant.sheet.actions.iter().filter(|a| a.amount < 0);
            let act = heals().find(|a| a.name.eq_ignore_ascii_case(&i.action)).or_else(|| heals().next()).map(|a| a.name.clone());
            match (target, act) {
                (Some(t), Some(a)) => resolve(state, session_id, n, &actor, &a, &t, style, &why)?,
                _ => Event::Hold { actor: actor.clone(), why: "nobody to heal".into() },
            }
        }
        kind => {
            let target = if standing(&i.target, false) {
                Some(i.target.clone())
            } else if mine {
                return Ok(Some(stale(if state.fighter(&i.target).is_some_and(|t| t.down) { "went down" } else { "is out of reach" })));
            } else {
                state.provoker(&actor).filter(|p| standing(p, false)).map(str::to_string).or_else(|| state.order.iter().find(|id| standing(id, false)).cloned())
            };
            let Some(target) = target else { return Ok(Some(Event::Hold { actor: actor.clone(), why: "nobody left to face".into() })) };
            if kind == "social" {
                social(state, session_id, n, &actor, &i.action, &target, style, &why)?
            } else {
                // A move whose weapon is out of hand can't be used: another move, else bare hands.
                let usable = |a: &&Action| a.amount >= 0 && state.barred_why(&actor, &a.name).is_none();
                let act = f.entrant.sheet.action(&i.action).filter(usable).or_else(|| f.entrant.sheet.actions.iter().find(usable));
                let why = match state.barred_why(&actor, &i.action) {
                    Some(no) => format!("{no}, so not {}", i.action),
                    None => why,
                };
                match act {
                    Some(a) => resolve(state, session_id, n, &actor, &a.name.clone(), &target, style, &why)?,
                    None if f.entrant.sheet.actions.iter().any(|a| a.amount >= 0) => resolve(state, session_id, n, &actor, UNARMED, &target, style, &why)?,
                    None => Event::Hold { actor: actor.clone(), why: "no way to attack".into() },
                }
            }
        }
    }))
}

/// Initiative for the `i`th entrant of the fight that starts at combat line `n`:
/// d20 plus the sheet's initiative bonus (agility), seeded so a rewound fight starts the same.
pub fn initiative(session_id: &str, n: usize, i: usize, sheet: &CombatSheet) -> i32 {
    chance::roll(&chance::combat_key(session_id, n, Some(&format!("init:{i}"))), crate::dice::D20.sides()) + sheet.init
}

/// The engine's one-line read of the turn order, e.g.
/// "Initiative · Ada 16 · Mordecai 12 · you act first".
pub fn initiative_line(state: &State, player_id: &str) -> String {
    let Some(first) = state.order.first() else { return "Initiative · nobody is fighting".into() };
    let rolls: Vec<String> = state.order.iter().filter_map(|id| state.fighter(id)).map(|f| format!("{} {}", f.entrant.name, f.entrant.initiative)).collect();
    let who = if first == player_id {
        "you act first".to_string()
    } else {
        format!("{} acts first", state.fighter(first).map_or("Someone", |f| f.entrant.name.as_str()))
    };
    format!("Initiative · {} · {who}", rolls.join(" · "))
}

/// A hit's size in words for a target at `hp` of `max` before `delta` lands (negative = damage), and
/// how they stand after: what the narration should match, without numbers.
pub fn severity(delta: i32, hp: i32, max: i32) -> (&'static str, &'static str) {
    let max = max.max(1) as f64;
    let share = (-delta).max(0) as f64 / max;
    let wound = match share {
        s if s < 0.2 => "a scratch, nothing more (narrate it as small)",
        s if s < 0.35 => "a real but light wound",
        s if s < 0.5 => "a serious wound",
        _ => "a terrible wound",
    };
    let after = (hp + delta).clamp(0, max as i32) as f64 / max;
    let left = match after {
        a if a >= 0.95 => "unhurt",
        a if a >= 0.75 => "barely hurt",
        a if a >= 0.5 => "hurt but steady",
        a if a >= 0.25 => "badly hurt",
        a if a > 0.0 => "barely standing",
        _ => "down",
    };
    (wound, left)
}

/// What the model is told of a settled event: words, not numbers.
pub fn words(state: &State, e: &Event) -> String {
    match e {
        Event::Start { entrants, .. } => {
            let side = |s: Side| {
                entrants.iter().filter(|e| e.side == s).map(|e| if e.note.is_empty() { e.name.clone() } else { format!("{} ({})", e.name, e.note.trim_end_matches('.')) }).collect::<Vec<_>>().join(", ")
            };
            format!("Combat begins. On one side: {}. Against them: {}.", side(Side::Party), side(Side::Opposition))
        }
        Event::Move { actor, to } => {
            let n = state.fighter(actor).map(|f| f.entrant.name.as_str()).unwrap_or("Someone");
            format!("{n} moves to {} range.", format!("{to:?}").to_lowercase())
        }
        Event::End { reason } => format!("The fight is over: {reason}."),
        Event::Bleed { target, hp, label } => {
            let t = name_in(state, target);
            let left = state.fighter(target).map_or(false, |f| f.hp - hp <= 0);
            format!("{t} bleeds from the wound to the {label}, losing {} HP.{}", hp, if left { format!(" {t} goes down.") } else { String::new() })
        }
        Event::Rest { ids, why, .. } => {
            let names = ids.iter().map(|id| name_in(state, id)).collect::<Vec<_>>().join(", ");
            format!("{names} recover{}: {why}.", if ids.len() == 1 { "s" } else { "" })
        }
        Event::Act { actor, action, target, result, why, delta, effect, at, .. } => {
            let a = state.fighter(actor).map(|f| f.entrant.name.as_str()).unwrap_or("Someone");
            let t = state.fighter(target).map(|f| f.entrant.name.as_str()).unwrap_or("someone");
            let how = if why.trim().is_empty() { String::new() } else { format!(" ({})", why.trim()) };
            let tf = state.fighter(target);
            let down = tf.is_some_and(|f| *delta < 0 && f.hp + delta <= 0);
            // How bad, for this target: 3 is a scratch on a 16 HP adventurer and a lot for a rat.
            let (wound, left) = tf.map(|f| severity(*delta, f.hp, f.entrant.sheet.hp)).unwrap_or(("a wound", ""));
            let out = match result.as_str() {
                "critical" | "hit" if *delta > 0 => format!("{t} is healed{}", if left.is_empty() { String::new() } else { format!("; {t} is now {left}") }),
                "critical" if !down => format!("a critical hit, {wound}; {t} is now {left}"),
                "hit" if !down => format!("a hit, {wound}; {t} is now {left}"),
                "critical" | "hit" => format!("a {} hit, {wound}", if result == "critical" { "critical" } else { "telling" }),
                "fumble" => "a fumble: it goes badly for the attacker".into(),
                _ => "a miss".into(),
            };
            let took = effect.as_ref().map(|e| format!(" The {} takes hold.", e.to_lowercase())).unwrap_or_default();
            let took = match at.as_ref().filter(|_| *delta < 0) {
                Some(h) => format!("{took} It lands on {t}'s {}.{}", h.label, if h.note.is_empty() { String::new() } else { format!(" {}", h.note) }),
                None => took,
            };
            format!("{a} uses {action} on {t}{how}: {out}.{took}{}", if down { format!(" {t} goes down.") } else { String::new() })
        }
        Event::Social { actor, action, target, result, condition, why, .. } => {
            let a = name_in(state, actor);
            let t = name_in(state, target);
            let how = if why.trim().is_empty() { String::new() } else { format!(" ({})", why.trim()) };
            let verb = match action.as_str() {
                "Distract" => format!("distract {t}"),
                "Taunt" => format!("goad {t} into coming for {a}"),
                "Trick" => format!("trick {t}"),
                _ => format!("make {t} surrender"),
            };
            let out = match condition.as_deref() {
                None => "it doesn't work".to_string(),
                Some("yielded") => format!("it works: {t} yields and is out of the fight"),
                Some(c) if c.starts_with("provoked:") => format!("it works: {t} is set on {a} and fights anyone else badly"),
                Some(_) if action == "Demand surrender" => format!("{t} won't surrender yet, but it's shaken: off guard until its next move"),
                Some(_) => format!("it works: {t} is off guard until its next move"),
            };
            let _ = result;
            format!("{a} tries to {verb}{how}: {out}. No one is hurt by it.")
        }
        Event::Attempt { actor, what, result, .. } => {
            format!("{} tries to {}: {}.", name_in(state, actor), lower_first(what.trim_end_matches('.')), if result == "success" { "it works" } else { "it doesn't work" })
        }
        Event::Hold { actor, why } => format!("{} holds back and guards ({why}).", name_in(state, actor)),
        Event::Stale { why, .. } => why.clone(),
        Event::Declare { .. } => String::new(),
        Event::Hand { id, kyma } => format!("{} is now played by {}.", name_in(state, id), if *kyma { "Kyma" } else { "you" }),
    }
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

fn name_in<'a>(state: &'a State, id: &str) -> &'a str {
    state.fighter(id).map(|f| f.entrant.name.as_str()).unwrap_or("Someone")
}

/// A settled event the narration voices: blows, moves, tries, the start and the end.
pub fn told(e: &Event) -> bool {
    !matches!(e, Event::Declare { .. } | Event::Stale { .. } | Event::Hand { .. })
}

/// One line of the combat log panel (r1 §5): the round, what kind of line,
/// the numbers in short, and the log line it came from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub id: String,
    pub round: u32,
    pub kind: &'static str,
    pub text: String,
    /// Kyma's choice when the model gave nothing usable, or a changed target.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

fn signed(n: i32) -> String {
    if n >= 0 {
        format!("+{n}")
    } else {
        format!("−{}", -n)
    }
}

/// The combat log of the latest fight, oldest first.
pub fn rows(history: &[ChatMessage]) -> Vec<Row> {
    let lines: Vec<(&ChatMessage, Logged)> = history.iter().filter_map(|m| of(m).map(|l| (m, l))).collect();
    let from = lines.iter().rposition(|(_, l)| matches!(l.event, Event::Start { .. })).unwrap_or(0);
    let mut events: Vec<Event> = lines[..from].iter().map(|(_, l)| l.event.clone()).collect();
    let mut out = Vec::new();
    for (m, l) in &lines[from..] {
        let st = fold(&events);
        let n = |id: &str| name_in(&st, id).to_string();
        let round = if matches!(l.event, Event::Start { .. }) { 1 } else { st.round };
        let row = |kind: &'static str, text: String, note: String| Row { id: m.id.clone(), round, kind, text, note };
        let r = match &l.event {
            Event::Start { entrants, dm } => {
                let after = fold(&[l.event.clone()]);
                let order = after.order.iter().filter_map(|id| after.fighter(id)).map(|f| format!("{} {}", f.entrant.name, f.entrant.initiative)).collect::<Vec<_>>().join(" · ");
                let foes = entrants.iter().filter(|e| e.side == Side::Opposition).count();
                Some(row("start", format!("Fight begins{} · {foes} against the party · initiative {order}", if *dm { " · you run the opposition" } else { "" }), String::new()))
            }
            Event::Act { actor, action, target, die, style, result, delta, dmg, edge, effect, at, .. } => {
                let t = st.fighter(target);
                let text = if *die == 0 {
                    format!("{} → {} · {action} · heals {} HP", n(actor), n(target), signed(*delta))
                } else {
                    let bonus = st.fighter(actor).and_then(|f| f.entrant.sheet.action(action)).map_or(0, |a| a.bonus);
                    let mods: String = [bonus, *style, *edge].iter().filter(|x| **x != 0).map(|x| signed(*x).replace('−', "-")).collect();
                    let ac = t.map_or(0, |t| t.entrant.sheet.ac);
                    let hurt = if *delta < 0 { format!(" {} HP", signed(*delta)) } else { String::new() };
                    let rider = effect.as_ref().map(|e| format!(" · {e}")).unwrap_or_default();
                    let rider = match at.as_ref().filter(|_| *delta < 0) {
                        Some(h) => format!("{rider} · {}{}", h.label, if h.note.is_empty() { String::new() } else { format!(" ({})", h.note.trim_end_matches('.')) }),
                        None => rider,
                    };
                    let down = t.is_some_and(|t| *delta < 0 && t.hp + delta <= 0);
                    format!("{} → {} · {action} · {die}{mods} vs AC {ac} · {result}{hurt}{rider}{}", n(actor), n(target), if down { " · down" } else { "" })
                };
                let _ = dmg;
                Some(row("act", text, String::new()))
            }
            Event::Social { actor, action, target, die, against, result, condition, .. } => {
                let what = match condition.as_deref() {
                    Some("yielded") => "yields".to_string(),
                    Some(c) if c.starts_with("provoked:") => "provoked".into(),
                    Some(_) => "distracted".into(),
                    None => "no effect".into(),
                };
                Some(row("social", format!("{} → {} · {action} · {die} vs {against} · {result}: {what}", n(actor), n(target)), String::new()))
            }
            Event::Attempt { actor, what, dice, style, dc, result } => {
                let sum = dice.iter().map(i32::to_string).collect::<Vec<_>>().join("+");
                let how = if *style == 0 { String::new() } else { signed(*style).replace('−', "-") };
                Some(row("attempt", format!("{} · tries to {} · 2d6 {sum}{how} vs {dc} · {result}", n(actor), lower_first(what)), String::new()))
            }
            Event::Hold { actor, why } => Some(row("hold", format!("{} holds and guards", n(actor)), why.clone())),
            Event::Stale { why, .. } => Some(row("stale", format!("Paused · {why}"), String::new())),
            Event::Move { actor, to } => Some(row("move", format!("{} moves to {}", n(actor), format!("{to:?}").to_lowercase()), String::new())),
            Event::Hand { id, kyma } => Some(row("hand", format!("{} · now played by {}", n(id), if *kyma { "Kyma" } else { "you" }), String::new())),
            Event::Declare { chosen: true, intents, .. } => intents.first().map(|i| row("chosen", format!("{} · means to {}", n(&i.actor), i.line), String::new())),
            Event::Declare { intents, ms, calls, .. } => {
                let picks = intents.iter().filter(|i| i.pick).count();
                let note = format!("{} {} in {:.1}s{}", calls, if *calls == 1 { "model call" } else { "model calls" }, *ms as f64 / 1000.0, if picks > 0 { format!(" · {picks} engine pick{}", if picks == 1 { "" } else { "s" }) } else { String::new() });
                Some(row("declare", format!("Round {round} · {} declared", intents.len()), note))
            }
            Event::Bleed { target, hp, label } => Some(row("bleed", format!("{} · bleeds from the {label} · -{hp} HP", n(target)), String::new())),
            Event::Rest { ids, why, .. } => Some(row("rest", format!("{} · recovers", ids.iter().map(|id| n(id)).collect::<Vec<_>>().join(", ")), why.clone())),
            Event::End { reason } => {
                let after = fold(&events.iter().cloned().chain([l.event.clone()]).collect::<Vec<_>>());
                let party = after.fighters.iter().filter(|f| f.entrant.side == Side::Party).map(|f| format!("{} {}/{}{}", f.entrant.name, f.hp, f.entrant.sheet.hp, if f.down { " down" } else { "" })).collect::<Vec<_>>().join(", ");
                Some(row("end", format!("Fight over · {reason}"), format!("After: {party}")))
            }
        };
        out.extend(r);
        events.push(l.event.clone());
    }
    out
}

// ───────────────────────── in the log and the library ─────────────────────────

use rusqlite::{params, Connection, OptionalExtension};

use crate::chat::{self, ChatMessage};

/// What a `combat` log line holds: the event, and the words the model hears.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Logged {
    #[serde(flatten)]
    pub event: Event,
    pub said: String,
}

pub fn of(m: &ChatMessage) -> Option<Logged> {
    (m.kind == "combat").then(|| serde_json::from_str(&m.content).ok()).flatten()
}

pub fn state_of(history: &[ChatMessage]) -> State {
    fold(&history.iter().filter_map(of).map(|l| l.event).collect::<Vec<_>>())
}

/// How many combat lines are in the log: the next die's place.
pub fn dice_used(history: &[ChatMessage]) -> usize {
    history.iter().filter(|m| m.kind == "combat").count()
}

/// Settle an event: write it to the log with what the model will hear.
pub fn log(conn: &Connection, session_id: &str, who: Option<&str>, event: Event) -> Result<ChatMessage, String> {
    let history = chat::messages(conn, session_id)?;
    let said = words(&state_of(&history), &event);
    let l = Logged { event, said };
    chat::append(conn, session_id, "combat", who, &serde_json::to_string(&l).map_err(|e| e.to_string())?)
}

/// What the model is told of a combat line.
pub fn model_line(l: &Logged) -> String {
    format!("(Kyma settled this in the fight: {} This is decided: voice exactly this, and don't change or reroll it.)", l.said)
}

/// The turn frame for a cast reply during or just after a fight (F0): what
/// was settled since the cast last spoke, in order, and whose turn comes next,
/// which hasn't happened yet. Without it the model moves the fight on in prose
/// (the hobgoblins attacking on Scarlett's line), and prose never touches HP.
/// `None` when nothing in the fight is waiting to be voiced.
pub fn turn_frame(history: &[ChatMessage]) -> Option<String> {
    let since = history.iter().rposition(|m| m.kind == "npc").map_or(0, |i| i + 1);
    let settled: Vec<String> = history[since..].iter().filter_map(of).filter(|l| told(&l.event)).map(|l| l.said).collect();
    let state = state_of(history);
    if settled.is_empty() && !state.active {
        return None;
    }
    let lines = if settled.is_empty() {
        "(nothing yet)".to_string()
    } else {
        settled.iter().enumerate().map(|(i, s)| format!("{}. {s}", i + 1)).collect::<Vec<_>>().join("\n")
    };
    // Rounds (F1): everyone declares, the engine resolves in initiative order, and one reply narrates the round.
    let next = if state.active {
        let meant: Vec<String> = state.pending.iter().filter(|i| !i.line.is_empty()).map(|i| format!("{} means to {}", name_in(&state, &i.actor), i.line.trim_end_matches('.'))).collect();
        let shown = if meant.is_empty() { String::new() } else { format!(" What they mean to do next, which has not happened: {}. They may show it (a look, a stance, a word), not do it.", meant.join("; ")) };
        format!(
            "What comes next in the fight (round {}) has not happened yet. In this reply nobody attacks, strikes, casts, moves in the fight or is hurt beyond the lines above. Characters may speak and react.{shown}",
            state.round
        )
    } else {
        "The fight is over. Tell the aftermath; no new blows land.".into()
    };
    Some(format!("(Kyma, the fight's referee. Settled since the last reply, in this order:\n{lines}\nNarrate only these, as they happened. {next})"))
}

/// The mechanics pack a fight runs on. Only the small d20 core exists so far;
/// a pack names its own overlay, so a character can be one thing in d20 and
/// another in a numberless game while the card stays as it is (D-064).
pub const D20: &str = "d20";

pub fn sheet_of(conn: &Connection, character_id: &str) -> Result<CombatSheet, String> {
    let raw: Option<String> = conn
        .query_row("SELECT sheet FROM mechanics_overlay WHERE character_id = ?1 AND pack = ?2", params![character_id, D20], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default())
}

/// Where this character's overlay came from: `kyma`, `desk`, or `None` when
/// they are still on the plain default.
pub fn overlay_source(conn: &Connection, character_id: &str) -> Option<String> {
    conn.query_row("SELECT source FROM mechanics_overlay WHERE character_id = ?1 AND pack = ?2", params![character_id, D20], |r| r.get(0)).optional().ok().flatten()
}

pub fn has_sheet(conn: &Connection, character_id: &str) -> bool {
    overlay_source(conn, character_id).is_some()
}

pub fn set_sheet(conn: &Connection, character_id: &str, sheet: CombatSheet) -> Result<CombatSheet, String> {
    set_overlay(conn, character_id, sheet, "desk", "")
}

/// Keep a character's mechanics for the d20 pack. `source` is `kyma` when it
/// was read from the card and accepted as it was, `desk` when you wrote or
/// changed it. `why` is Kyma's reading of the card, kept with it.
pub fn set_overlay(conn: &Connection, character_id: &str, sheet: CombatSheet, source: &str, why: &str) -> Result<CombatSheet, String> {
    let sheet = sheet.tidy();
    conn.execute(
        "INSERT OR REPLACE INTO mechanics_overlay (character_id, pack, sheet, source, why, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))",
        params![character_id, D20, serde_json::to_string(&sheet).map_err(|e| e.to_string())?, if source == "kyma" { "kyma" } else { "desk" }, why],
    )
    .map_err(|e| e.to_string())?;
    Ok(sheet)
}

// ───────────────────────── monsters ─────────────────────────

/// A monster Kyma drafted (or you wrote): kept with the session so it stays
/// after it falls, and savable to a roster you can bring into other games.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Monster {
    pub id: String,
    pub name: String,
    /// What it is and how it fights, in a line or two. Told to the model; the
    /// engine doesn't read it (a poison, say, is flavor until riders exist).
    pub note: String,
    pub sheet: CombatSheet,
    pub saved: bool,
    pub session_id: Option<String>,
    /// The kind this is one of (`engine::kinds`); the sheet is its combat
    /// facet as placed, and the instance's own from then on.
    #[serde(default)]
    pub kind_id: Option<String>,
}

/// A draft before you accept it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonsterDraft {
    pub name: String,
    pub note: String,
    pub sheet: CombatSheet,
    /// A draft for a kind you already have (its missing stat block): accepting
    /// writes the sheet onto that kind instead of making a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind_id: Option<String>,
}

/// Read monsters out of a model reply: one JSON object or an array of them.
pub fn parse_drafts(text: &str) -> Vec<MonsterDraft> {
    use serde_json::Value;
    let (a, b) = (text.find(['[', '{']), text.rfind([']', '}']));
    let Some(raw) = a.zip(b).and_then(|(a, b)| text.get(a..=b)) else { return vec![] };
    let items = match serde_json::from_str::<Value>(raw) {
        Ok(Value::Array(v)) => v,
        Ok(v @ Value::Object(_)) => vec![v],
        _ => return vec![],
    };
    items
        .into_iter()
        .filter_map(|v| {
            let name = v["name"].as_str()?.trim().to_string();
            if name.is_empty() {
                return None;
            }
            let num = |k: &str, d: i64| v[k].as_i64().unwrap_or(d) as i32;
            let actions = v["actions"]
                .as_array()?
                .iter()
                .filter_map(|a| {
                    Some(Action {
                        effect: a["effect"].as_object().and_then(|e| {
                            Some(Effect { name: e.get("name")?.as_str()?.to_string(), chance: e.get("chance")?.as_i64()? as i32, extra: e.get("extra")?.as_i64()? as i32 })
                        }),
                        name: a["name"].as_str()?.to_string(),
                        bonus: a["bonus"].as_i64().unwrap_or(2) as i32,
                        amount: a["damage"].as_i64().or(a["amount"].as_i64()).unwrap_or(3) as i32,
                        dice: a["dice"].as_str().unwrap_or("").to_string(),
                        reach: match a["reach"].as_str().unwrap_or("engaged") {
                            "far" => Zone::Far,
                            "near" => Zone::Near,
                            _ => Zone::Engaged,
                        },
                    })
                })
                .collect();
            Some(MonsterDraft { name, note: v["note"].as_str().unwrap_or("").trim().to_string(), sheet: CombatSheet { hp: num("hp", 10), ac: num("ac", 11), init: num("init", 0), actions }.tidy(), kind_id: None })
        })
        .collect()
}

/// Combat's slot and section on a kind (r3 §1): `combat.core` is this mod's
/// own sheet; a pack on combat adds its own section beside it.
pub const SLOT: &str = "combat";
pub const CORE: &str = "core";

/// A kind's combat sheet, folded through its variants; None if it has none yet.
pub fn kind_sheet(k: &crate::kinds::Kind) -> Option<CombatSheet> {
    crate::kinds::section(k, SLOT, CORE).and_then(|v| serde_json::from_value::<CombatSheet>(v.clone()).ok()).map(CombatSheet::tidy)
}

/// What the model is told about one of a kind: what it is and how it behaves.
fn kind_note(k: &crate::kinds::Kind) -> String {
    [k.words.what.trim(), k.words.behaves.trim()].iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join(" ")
}

const MONSTER_COLS: &str = "id, name, note, sheet, saved, session_id, kind_id";

fn insert_monster(conn: &Connection, m: &Monster) -> Result<(), String> {
    conn.execute(
        "INSERT INTO monster (id, session_id, name, note, sheet, saved, created_at, kind_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, datetime('now'), ?7)",
        params![m.id, m.session_id, m.name, m.note, serde_json::to_string(&m.sheet).map_err(|e| e.to_string())?, m.saved as i64, m.kind_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// A draft you accepted: a new kind (drafted in play, not on your roster yet)
/// and the one instance of it in this session.
pub fn keep_monster(conn: &Connection, session_id: Option<&str>, d: MonsterDraft) -> Result<Monster, String> {
    let sheet = d.sheet.tidy();
    // A stat block for a kind that had none: it goes onto that kind, then one is placed.
    if let (Some(k), Some(s)) = (d.kind_id.as_deref(), session_id) {
        let mut kind = crate::kinds::get(conn, k)?;
        if kind_sheet(&crate::kinds::resolved(conn, k)?).is_none() {
            let mut slot = kind.facets.get(SLOT).cloned().unwrap_or_else(|| serde_json::json!({}));
            slot[CORE] = serde_json::to_value(&sheet).map_err(|e| e.to_string())?;
            kind.facets[SLOT] = slot;
            crate::kinds::save(conn, &kind)?;
        }
        let mut m = place_kind(conn, s, k, 1)?.pop().ok_or_else(|| "Nothing was placed.".to_string())?;
        // Your edit to this one stays with this one; the kind keeps its own.
        if m.sheet != sheet {
            conn.execute("UPDATE monster SET sheet = ?2 WHERE id = ?1", params![m.id, serde_json::to_string(&sheet).map_err(|e| e.to_string())?]).map_err(|e| e.to_string())?;
            m.sheet = sheet;
        }
        return Ok(m);
    }
    let kind = crate::kinds::save(
        conn,
        &crate::kinds::Kind {
            name: d.name.trim().to_string(),
            words: crate::kinds::Words { what: d.note.trim().to_string(), ..Default::default() },
            facets: serde_json::json!({ SLOT: { CORE: sheet } }),
            source: "drafted".into(),
            ..Default::default()
        },
    )?;
    let m = Monster { id: uuid::Uuid::new_v4().to_string(), name: kind.name.clone(), note: d.note.trim().to_string(), sheet, saved: false, session_id: session_id.map(str::to_string), kind_id: Some(kind.id) };
    insert_monster(conn, &m)?;
    Ok(m)
}

/// Place `count` of a kind in a session (r1 §4.1): each instance takes the
/// kind's folded combat sheet and words, and is named "Goblin", "Goblin 2"…
/// counting the ones already here. A kind with no combat sheet can't fight
/// yet (M1 drafts one).
pub fn place_kind(conn: &Connection, session_id: &str, kind_id: &str, count: usize) -> Result<Vec<Monster>, String> {
    adopt_kinds(conn)?;
    let k = crate::kinds::resolved(conn, kind_id)?;
    let sheet = kind_sheet(&k).ok_or_else(|| format!("{} has no combat sheet yet.", k.name))?;
    let here: i64 = conn
        .query_row("SELECT COUNT(*) FROM monster WHERE session_id = ?1 AND kind_id = ?2", params![session_id, kind_id], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for i in 0..count.clamp(1, 12) {
        let n = here as usize + i + 1;
        let name = if n == 1 { k.name.clone() } else { format!("{} {n}", k.name) };
        let m = Monster { id: uuid::Uuid::new_v4().to_string(), name, note: kind_note(&k), sheet: sheet.clone(), saved: false, session_id: Some(session_id.to_string()), kind_id: Some(k.id.clone()) };
        insert_monster(conn, &m)?;
        out.push(m);
    }
    Ok(out)
}

/// Monsters made before kinds (library.db < v30) each become a kind of their
/// own, saved if the monster was, with its sheet as the kind's combat sheet.
pub fn adopt_kinds(conn: &Connection) -> Result<usize, String> {
    let mut st = conn.prepare(&format!("SELECT {MONSTER_COLS} FROM monster WHERE kind_id IS NULL")).map_err(|e| e.to_string())?;
    let orphans = st.query_map([], monster_row).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    for m in &orphans {
        let kind = crate::kinds::save(
            conn,
            &crate::kinds::Kind {
                name: m.name.clone(),
                words: crate::kinds::Words { what: m.note.clone(), ..Default::default() },
                facets: serde_json::json!({ SLOT: { CORE: m.sheet } }),
                source: if m.saved { "yours".into() } else { "drafted".into() },
                saved: m.saved,
                ..Default::default()
            },
        )?;
        conn.execute("UPDATE monster SET kind_id = ?2 WHERE id = ?1", params![m.id, kind.id]).map_err(|e| e.to_string())?;
    }
    Ok(orphans.len())
}

fn monster_row(r: &rusqlite::Row) -> rusqlite::Result<Monster> {
    let sheet: String = r.get(3)?;
    Ok(Monster {
        id: r.get(0)?,
        name: r.get(1)?,
        note: r.get(2)?,
        sheet: serde_json::from_str(&sheet).unwrap_or_default(),
        saved: r.get::<_, i64>(4)? != 0,
        session_id: r.get(5)?,
        kind_id: r.get(6)?,
    })
}

/// This session's monsters (kept even after they fall), and the saved roster.
pub fn monsters(conn: &Connection, session_id: &str) -> Result<(Vec<Monster>, Vec<Monster>), String> {
    adopt_kinds(conn)?;
    let q = |sql: &str, p: &[&dyn rusqlite::ToSql]| -> Result<Vec<Monster>, String> {
        conn.prepare(sql).map_err(|e| e.to_string())?.query_map(p, monster_row).map_err(|e| e.to_string())?.collect::<Result<_, _>>().map_err(|e| e.to_string())
    };
    let here = q(&format!("SELECT {MONSTER_COLS} FROM monster WHERE session_id = ?1 ORDER BY created_at, rowid"), &[&session_id])?;
    let saved = q(&format!("SELECT {MONSTER_COLS} FROM monster WHERE saved = 1 AND COALESCE(session_id, '') != ?1 ORDER BY name"), &[&session_id])?;
    Ok((here, saved))
}

pub fn monster(conn: &Connection, id: &str) -> Result<Monster, String> {
    conn.query_row(&format!("SELECT {MONSTER_COLS} FROM monster WHERE id = ?1"), params![id], monster_row).map_err(|_| "That monster isn't here any more.".to_string())
}

/// Save a monster to your roster, or take it off; its kind goes with it.
pub fn set_monster_saved(conn: &Connection, id: &str, saved: bool) -> Result<(), String> {
    conn.execute("UPDATE monster SET saved = ?2 WHERE id = ?1", params![id, saved as i64]).map_err(|e| e.to_string())?;
    if let Some(k) = monster(conn, id)?.kind_id {
        crate::kinds::set_saved(conn, &k, saved)?;
    }
    Ok(())
}

/// Forget a monster you didn't save. A saved one stays until you unsave it.
/// A drafted kind nothing else uses goes with it.
pub fn forget_monster(conn: &Connection, id: &str) -> Result<(), String> {
    let kind = monster(conn, id).ok().and_then(|m| m.kind_id);
    conn.execute("DELETE FROM monster WHERE id = ?1 AND saved = 0", params![id]).map_err(|e| e.to_string())?;
    if let Some(k) = kind {
        if crate::kinds::get(conn, &k).is_ok_and(|k| k.source == "drafted") {
            crate::kinds::forget(conn, &k)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: &str, side: Side, init: i32, hp: i32, ac: i32) -> Entrant {
        Entrant {
            id: id.into(),
            name: id.to_uppercase(),
            side,
            sheet: CombatSheet { hp, ac, init: 0, actions: vec![Action { name: "Strike".into(), bonus: 20, amount: 5, dice: String::new(), reach: Zone::Engaged, effect: None }] },
            zone: Zone::Engaged,
            initiative: init,
            note: String::new(),
            kyma: false,
            kind_id: None,
            hp: None,
        }
    }


    fn intent(actor: &str, kind: &str, action: &str, target: &str) -> Intent {
        Intent { actor: actor.into(), kind: kind.into(), action: action.into(), target: target.into(), line: format!("{action} {target}"), ..Default::default() }
    }

    /// Run the round the way `encounter_resolve` does: settle until the round turns, the fight ends or it pauses.
    fn play_round(ev: &mut Vec<Event>, player: &str) -> Vec<Event> {
        let round = fold(ev).round;
        let mut out = vec![];
        loop {
            let st = fold(ev);
            if !st.active || st.round != round {
                break;
            }
            let Some(x) = settle(&st, "s", ev.len(), player).unwrap() else { break };
            let stop = matches!(x, Event::Stale { .. });
            ev.push(x.clone());
            out.push(x);
            if stop {
                break;
            }
        }
        out
    }

    #[test]
    fn a_round_is_declared_then_resolved_in_initiative_order_with_no_turn_out_of_order() {
        // You (player) are slowest; the brute and the scout are quicker.
        let mut ev = vec![Event::Start { dm: false, entrants: vec![e("you", Side::Party, 3, 30, 10), e("brute", Side::Opposition, 15, 30, 10), e("scout", Side::Opposition, 10, 30, 10)] }];
        assert_eq!(fold(&ev).phase("you"), Some("declare"), "the others declare first");
        ev.push(Event::Declare { round: 1, intents: vec![intent("brute", "attack", "Strike", "you"), intent("scout", "social", "Taunt", "you")], chosen: false, ms: 900, calls: 1 });
        let st = fold(&ev);
        assert_eq!((st.phase("you"), st.undeclared("you", true)), (Some("choose"), vec!["you".to_string()]), "then the player, who sees their intents");
        assert!(settle(&st, "s", 1, "you").unwrap().is_none(), "nothing rolls before everyone has chosen");
        ev.push(Event::Declare { round: 1, intents: vec![intent("you", "attack", "Strike", "brute")], chosen: true, ms: 0, calls: 0 });
        assert_eq!(fold(&ev).phase("you"), Some("resolve"));
        let done = play_round(&mut ev, "you");
        let actors: Vec<&str> = done.iter().map(|x| match x { Event::Act { actor, .. } | Event::Social { actor, .. } => actor.as_str(), _ => "?" }).collect();
        assert_eq!(actors, ["brute", "scout", "you"], "initiative order, each once");
        let st = fold(&ev);
        assert_eq!((st.round, st.pending.len(), st.phase("you")), (2, 0, Some("declare")), "a new round starts undeclared");
    }

    #[test]
    fn a_stale_npc_turns_on_another_foe_but_your_own_stale_action_pauses_for_you() {
        let mut ev = vec![Event::Start { dm: false, entrants: vec![e("ally", Side::Party, 18, 30, 10), e("you", Side::Party, 15, 30, 10), e("rat", Side::Opposition, 12, 1, 5), e("wolf", Side::Opposition, 2, 30, 10)] }];
        // The ally fells the rat first; the wolf meant to bite the ally... and you meant to hit the rat.
        let mut kill = intent("ally", "attack", "Strike", "rat");
        kill.line = "goes for the rat".into();
        ev.push(Event::Declare { round: 1, intents: vec![kill, intent("rat", "attack", "Strike", "you"), intent("wolf", "attack", "Strike", "ally")], chosen: false, ms: 0, calls: 1 });
        ev.push(Event::Declare { round: 1, intents: vec![intent("you", "attack", "Strike", "rat")], chosen: true, ms: 0, calls: 0 });
        // Find a seed where the ally's first blow lands (bonus 20: anything but a 1).
        let mut n = 0;
        while !matches!(resolve(&fold(&ev), "s", n, "ally", "Strike", "rat", 0, "").unwrap(), Event::Act { delta, .. } if delta < 0) {
            n += 1;
        }
        ev.push(resolve(&fold(&ev), "s", n, "ally", "Strike", "rat", 0, "").unwrap());
        let st = fold(&ev);
        assert!(st.fighter("rat").unwrap().down);
        assert_eq!(st.active_id(), Some("you"));
        let Some(Event::Stale { actor, why }) = settle(&st, "s", 9, "you").unwrap() else { panic!("your stale action pauses the round") };
        assert_eq!(actor, "you");
        assert!(why.contains("RAT went down") && why.contains("Choose again"), "{why}");
        ev.push(Event::Stale { actor, why });
        let st = fold(&ev);
        assert_eq!((st.phase("you"), st.stale.is_some()), (Some("choose"), true));
        ev.push(Event::Declare { round: 1, intents: vec![intent("you", "attack", "Strike", "wolf")], chosen: true, ms: 0, calls: 0 });
        assert!(fold(&ev).stale.is_none(), "choosing again clears the pause");
        let rest = play_round(&mut ev, "you");
        assert!(matches!(&rest[0], Event::Act { actor, target, .. } if actor == "you" && target == "wolf"));
        assert!(matches!(&rest[1], Event::Act { actor, target, .. } if actor == "wolf" && target == "ally"));
    }

    #[test]
    fn hp_carries_into_the_next_fight_until_the_party_rests() {
        let hurt = Event::Act { actor: "orc".into(), action: "Strike".into(), target: "you".into(), die: 15, style: 0, why: String::new(), result: "hit".into(), delta: -12, effect: None, dmg: "12".into(), edge: 0, at: None };
        let mut ev = vec![Event::Start { dm: false, entrants: vec![e("you", Side::Party, 15, 30, 10), e("orc", Side::Opposition, 5, 30, 10)] }, hurt, Event::End { reason: "it ends".into() }];
        let last = fold(&ev);
        assert_eq!(last.fighter("you").unwrap().hp, 18);
        // The next fight: the same fighter, and a new monster that starts full.
        let mut next = vec![e("you", Side::Party, 15, 30, 10), e("mon:2", Side::Opposition, 5, 30, 10)];
        carry_over(&mut next, &last);
        assert_eq!(next.iter().map(|x| x.hp).collect::<Vec<_>>(), vec![Some(18), None]);
        ev.push(Event::Start { dm: false, entrants: next });
        let st = fold(&ev);
        assert_eq!((st.fighter("you").unwrap().hp, st.fighter("mon:2").unwrap().hp), (18, 30));
        // A fighter left at 0 comes in on 1 HP, never down before the first blow.
        let mut at_zero = vec![e("you", Side::Party, 15, 30, 10)];
        at_zero[0].hp = Some(0);
        assert_eq!(fold(&[Event::Start { dm: false, entrants: at_zero }]).fighter("you").unwrap().hp, 1);
    }

    #[test]
    fn a_bleed_costs_hp_in_a_fight_and_can_put_someone_down() {
        let mut ev = vec![Event::Start { dm: false, entrants: vec![e("you", Side::Party, 15, 3, 10), e("orc", Side::Opposition, 5, 30, 10)] }];
        ev.push(Event::Bleed { target: "you".into(), hp: 1, label: "left forearm".into() });
        assert_eq!(fold(&ev).fighter("you").unwrap().hp, 2);
        ev.push(Event::Bleed { target: "you".into(), hp: 2, label: "left forearm".into() });
        let st = fold(&ev);
        assert!(st.fighter("you").unwrap().down && st.beaten_side() == Some(Side::Party));
        assert!(words(&fold(&ev[..1]), &ev[1]).contains("bleeds"), "the narrator hears it");
        ev.push(Event::End { reason: "it ends".into() });
        ev.push(Event::Bleed { target: "orc".into(), hp: 5, label: "x".into() });
        assert_eq!(fold(&ev).fighter("orc").unwrap().hp, 30, "no bleeding outside a fight");
    }

    #[test]
    fn rest_mends_between_fights_only() {
        let hurt = Event::Act { actor: "orc".into(), action: "Strike".into(), target: "you".into(), die: 15, style: 0, why: String::new(), result: "hit".into(), delta: -20, effect: None, dmg: "20".into(), edge: 0, at: None };
        let mut ev = vec![Event::Start { dm: false, entrants: vec![e("you", Side::Party, 15, 30, 10), e("orc", Side::Opposition, 5, 30, 10)] }, hurt];
        ev.push(Event::Rest { ids: vec!["you".into()], hp: None, why: "too soon".into() });
        assert_eq!(fold(&ev).fighter("you").unwrap().hp, 10, "no resting mid-fight");
        ev.push(Event::End { reason: "it ends".into() });
        ev.push(Event::Rest { ids: vec!["you".into()], hp: Some(5), why: "first aid".into() });
        assert_eq!(fold(&ev).fighter("you").unwrap().hp, 15);
        ev.push(Event::Rest { ids: vec!["you".into()], hp: None, why: "a night's sleep".into() });
        assert_eq!(fold(&ev).fighter("you").unwrap().hp, 30);
    }

    #[test]
    fn a_weapon_move_out_of_hand_falls_back_to_another_move_or_bare_hands() {
        let knife = |name: &str| Action { name: name.into(), bonus: 3, amount: 4, dice: String::new(), reach: Zone::Engaged, effect: None };
        let mut thug = e("thug", Side::Opposition, 20, 30, 10);
        thug.sheet.actions = vec![knife("Knife")];
        let ev = vec![
            Event::Start { dm: false, entrants: vec![thug, e("you", Side::Party, 2, 30, 10)] },
            Event::Declare { round: 1, intents: vec![intent("thug", "attack", "Knife", "you"), intent("you", "hold", "Hold", "")], chosen: false, ms: 0, calls: 1 },
        ];
        let mut st = fold(&ev);
        assert_eq!(st.active_id(), Some("thug"));
        let Some(Event::Act { action, .. }) = settle(&st, "s", 2, "player").unwrap() else { panic!("the thug acts") };
        assert_eq!(action, "Knife", "knife in hand");
        st.barred = vec![("thug".into(), "Knife".into(), "THUG has no knife in hand".into())];
        let Some(Event::Act { action, why, .. }) = settle(&st, "s", 2, "player").unwrap() else { panic!("the thug acts") };
        assert_eq!(action, UNARMED, "the knife is gone and nothing else is on the sheet");
        assert!(why.contains("no knife in hand"), "{why}");
        st.fighters.iter_mut().find(|f| f.entrant.id == "thug").unwrap().entrant.sheet.actions.push(knife("Headbutt"));
        let Some(Event::Act { action, .. }) = settle(&st, "s", 2, "player").unwrap() else { panic!("the thug acts") };
        assert_eq!(action, "Headbutt", "another move on the sheet comes first");
    }

    #[test]
    fn an_npc_whose_target_fell_retargets_and_with_nobody_left_holds() {
        let mut ev = vec![Event::Start { dm: false, entrants: vec![e("a", Side::Party, 15, 30, 10), e("b", Side::Party, 14, 1, 10), e("orc", Side::Opposition, 2, 30, 10)] }];
        ev.push(Event::Declare { round: 1, intents: vec![intent("a", "hold", "Hold", ""), intent("b", "hold", "Hold", ""), intent("orc", "attack", "Strike", "b")], chosen: false, ms: 0, calls: 1 });
        ev.push(Event::Act { actor: "a".into(), action: "Strike".into(), target: "b".into(), die: 15, style: 0, why: String::new(), result: "hit".into(), delta: -1, effect: None, dmg: "1".into(), edge: 0, at: None });
        let st = fold(&ev);
        assert_eq!(st.active_id(), Some("orc"), "b is down, so its turn is skipped");
        let Some(Event::Act { target, .. }) = settle(&st, "s", 4, "player").unwrap() else { panic!("the orc acts") };
        assert_eq!(target, "a", "b fell, so the orc turns on a");
    }

    #[test]
    fn social_moves_do_no_damage_and_set_conditions_the_engine_holds_to() {
        let st = fold(&[Event::Start { dm: false, entrants: vec![e("bard", Side::Party, 15, 30, 10), e("wolf", Side::Opposition, 10, 30, 10), e("cub", Side::Opposition, 9, 30, 10)] }]);
        // A taunt that works leaves the wolf provoked by the bard: -2 on anyone else.
        let taunt = (0..500).map(|n| social(&st, "s", n, "bard", "Challenge", "wolf", 0, "").unwrap()).find(|x| matches!(x, Event::Social { condition: Some(_), .. })).unwrap();
        let Event::Social { action, condition, .. } = &taunt else { panic!() };
        assert_eq!((action.as_str(), condition.as_deref()), ("Taunt", Some("provoked:bard")));
        let mut ev = vec![Event::Start { dm: false, entrants: vec![e("bard", Side::Party, 15, 30, 10), e("wolf", Side::Opposition, 10, 30, 10), e("cub", Side::Opposition, 9, 30, 10)] }, taunt];
        let st = fold(&ev);
        assert_eq!(st.fighter("wolf").unwrap().hp, 30, "no damage");
        assert_eq!((edge_of(&st, "wolf", "bard"), edge_of(&st, "wolf", "cub")), (0, -2));
        assert!(words(&st, ev.last().unwrap()).contains("No one is hurt"));
        // A distract that works: hits on the wolf +2 until its next move.
        let d = (0..500).map(|n| social(&st, "s", n, "bard", "bark", "wolf", 0, "").unwrap()).find(|x| matches!(x, Event::Social { condition: Some(_), .. })).unwrap();
        ev.push(d);
        assert_eq!(edge_of(&fold(&ev), "bard", "wolf"), 2);
        // Its own move ends what lasted until it.
        ev.push(Event::Hold { actor: "wolf".into(), why: "x".into() });
        let st = fold(&ev);
        assert!(!st.has("wolf", "distracted") && st.has("wolf", "defending"));
        assert_eq!(edge_of(&st, "bard", "wolf"), -2, "a guarding target is harder to hit");
    }

    #[test]
    fn a_badly_hurt_foe_yields_to_a_demand_and_a_healthy_one_only_wavers() {
        let mut hurt = e("orc", Side::Opposition, 10, 30, 10);
        hurt.sheet.hp = 30;
        let mut ev = vec![Event::Start { dm: false, entrants: vec![e("you", Side::Party, 15, 30, 10), hurt, e("ogre", Side::Opposition, 5, 30, 10)] }];
        ev.push(Event::Act { actor: "ogre".into(), action: "Strike".into(), target: "orc".into(), die: 15, style: 0, why: String::new(), result: "hit".into(), delta: -20, effect: None, dmg: "20".into(), edge: 0, at: None });
        let st = fold(&ev);
        let won = |t: &str| (0..500).map(|n| social(&st, "s", n, "you", "Demand surrender", t, 0, "").unwrap()).find(|x| matches!(x, Event::Social { condition: Some(_), .. })).unwrap();
        let y = won("orc");
        assert!(matches!(&y, Event::Social { condition: Some(c), .. } if c == "yielded"));
        assert!(matches!(won("ogre"), Event::Social { condition: Some(c), .. } if c == "distracted"));
        ev.push(y);
        let st = fold(&ev);
        assert!(st.fighter("orc").unwrap().down && st.fighter("orc").unwrap().hp == 10, "out of the fight, not hurt further");
    }

    #[test]
    fn an_attempt_is_2d6_against_a_difficulty_and_hurts_no_one() {
        let x = attempt("s", 3, "you", "jump the gap", 1, 8);
        let Event::Attempt { dice, dc, result, style, .. } = &x else { panic!() };
        assert_eq!((dice.len(), *dc, *style), (2, 8, 1));
        assert!(dice.iter().all(|d| (1..=6).contains(d)));
        assert_eq!(result == "success", dice.iter().sum::<i32>() + 1 >= 8);
        assert_eq!(x, attempt("s", 3, "you", "jump the gap", 1, 8), "seeded: Rewind never rerolls");
        assert!(matches!(attempt("s", 3, "you", "x", 0, 0), Event::Attempt { dc: 8, .. }), "typical by default");
    }

    #[test]
    fn a_dm_hands_a_monster_to_kyma_and_it_declares_with_the_others() {
        let mut ev = vec![Event::Start { dm: true, entrants: vec![e("scarlett", Side::Party, 15, 16, 10), e("pack", Side::Opposition, 12, 10, 10), e("grey", Side::Opposition, 11, 10, 10)] }];
        let st = fold(&ev);
        assert_eq!((st.undeclared("player", false), st.undeclared("player", true)), (vec!["scarlett".to_string()], vec!["pack".to_string(), "grey".to_string()]));
        ev.push(Event::Hand { id: "grey".into(), kyma: true });
        let st = fold(&ev);
        assert!(!st.player_acts_for("grey", "player"));
        assert_eq!(st.undeclared("player", false), ["scarlett", "grey"]);
    }

    #[test]
    fn the_log_panel_reads_each_line_in_short_and_declares_are_never_narrated() {
        let mut ev = vec![Event::Start { dm: false, entrants: vec![e("you", Side::Party, 15, 30, 13), e("hob", Side::Opposition, 10, 30, 13)] }];
        let mut i = intent("hob", "attack", "Strike", "you");
        i.line = "lines up a throw at YOU".into();
        let declare = Event::Declare { round: 1, intents: vec![i], chosen: false, ms: 2300, calls: 1 };
        assert!(!told(&declare) && told(&ev[0]));
        ev.push(declare);
        ev.push(Event::Act { actor: "hob".into(), action: "Strike".into(), target: "you".into(), die: 14, style: 0, why: String::new(), result: "hit".into(), delta: -4, effect: None, dmg: "4".into(), edge: 2, at: None });
        let history: Vec<ChatMessage> = ev
            .iter()
            .enumerate()
            .map(|(k, x)| ChatMessage { id: format!("m{k}"), seq: k as i64, kind: "combat".into(), character_id: None, content: serde_json::to_string(&Logged { event: x.clone(), said: words(&fold(&ev[..k]), x) }).unwrap(), created_at: String::new(), event_seq: None, edited: false, beat: None, test: false, turn: None })
            .collect();
        let r = rows(&history);
        assert_eq!(r.len(), 3);
        assert!(r[0].text.starts_with("Fight begins") && r[0].text.contains("YOU 15 · HOB 10"), "{}", r[0].text);
        assert_eq!((r[1].text.as_str(), r[1].note.as_str()), ("Round 1 · 1 declared", "1 model call in 2.3s"));
        assert_eq!(r[2].text, "HOB → YOU · Strike · 14+20+2 vs AC 13 · hit −4 HP");
        assert_eq!((r[2].round, r[2].id.as_str()), (1, "m2"));
        let frame = turn_frame(&history[..2]).unwrap();
        assert!(frame.contains("1. Combat begins") && frame.contains("HOB means to lines up a throw at YOU") && frame.contains("not do it"), "{frame}");
        assert!(!frame.contains("declared"));
    }

    #[test]
    fn a_hit_is_told_by_its_size_for_that_target_not_by_its_number() {
        // Scarlett's werewolf scratch: 3 of 16 is small; the same 3 floors a 4 HP rat.
        assert_eq!(severity(-3, 16, 16), ("a scratch, nothing more (narrate it as small)", "barely hurt"));
        assert_eq!(severity(-8, 16, 16).0, "a terrible wound");
        assert_eq!(severity(-3, 4, 4), ("a terrible wound", "badly hurt"));
        assert_eq!(severity(-3, 5, 16).1, "barely standing");
        assert_eq!(severity(5, 6, 16).1, "hurt but steady", "a heal counts up");
        let mut sc = e("sc", Side::Party, 5, 16, 10);
        sc.name = "Scarlett".into();
        let mut wolf = e("w", Side::Opposition, 15, 20, 10);
        wolf.name = "Werewolf".into();
        let st = fold(&[Event::Start { dm: true, entrants: vec![sc, wolf] }]);
        let hit = Event::Act { actor: "w".into(), action: "Claw".into(), target: "sc".into(), die: 14, style: 0, why: String::new(), result: "hit".into(), delta: -3, effect: None, dmg: "3".into(), edge: 0, at: None };
        let said = words(&st, &hit);
        assert!(said.contains("a hit, a scratch, nothing more") && said.contains("Scarlett is now barely hurt"), "{said}");
        let felled = match hit {
            Event::Act { delta: _, actor, action, target, die, style, why, result, effect, dmg, edge, at } => Event::Act { delta: -16, actor, action, target, die, style, why, result, effect, dmg, edge, at },
            _ => unreachable!(),
        };
        assert!(words(&st, &felled).ends_with("Scarlett goes down."));
    }

    #[test]
    fn initiative_orders_and_the_party_wins_ties() {
        let s = fold(&[Event::Start { dm: false, entrants: vec![e("orc", Side::Opposition, 12, 10, 10), e("maud", Side::Party, 12, 10, 10), e("kyma", Side::Party, 15, 10, 10)] }]);
        assert_eq!(s.order, ["kyma", "maud", "orc"]);
        assert_eq!((s.round, s.turn, s.active), (1, 0, true));
    }

    #[test]
    fn the_initiative_line_names_the_order_and_who_goes_first() {
        let mut ada = e("ada", Side::Party, 16, 10, 10);
        ada.name = "Ada".into();
        let mut mor = e("mordecai", Side::Opposition, 12, 10, 10);
        mor.name = "Mordecai".into();
        let s = fold(&[Event::Start { dm: false, entrants: vec![mor, ada] }]);
        assert_eq!(initiative_line(&s, "ada"), "Initiative · Ada 16 · Mordecai 12 · you act first");
        assert_eq!(initiative_line(&s, "player"), "Initiative · Ada 16 · Mordecai 12 · Ada acts first");
        assert_eq!(initiative_line(&State::default(), "ada"), "Initiative · nobody is fighting");
    }

    #[test]
    fn initiative_is_agility_not_the_best_attack() {
        let quick = CombatSheet { init: 4, ..e("q", Side::Party, 0, 10, 10).sheet };
        let slow = CombatSheet { init: -2, ..quick.clone() };
        for n in 0..50 {
            let (hi, lo) = (initiative("s", n, 0, &quick), initiative("s", n, 0, &slow));
            assert!((5..=24).contains(&hi) && (-1..=18).contains(&lo), "d20 + init, got {hi} and {lo}");
            assert_eq!(hi - lo, 6, "same die, the init difference only");
        }
    }

    #[test]
    fn a_hit_takes_hp_the_turn_passes_and_a_lap_is_a_round() {
        let ents = vec![e("a", Side::Party, 15, 10, 10), e("b", Side::Opposition, 10, 10, 10)];
        let mut ev = vec![Event::Start { dm: false, entrants: ents }];
        let st = fold(&ev);
        // Bonus 20 means anything but a natural 1 hits.
        let mut n = 0;
        let hit = loop {
            let x = resolve(&st, "s", n, "a", "Strike", "b", 0, "").unwrap();
            if matches!(&x, Event::Act { result, .. } if result != "fumble") {
                break x;
            }
            n += 1;
        };
        ev.push(hit);
        let st = fold(&ev);
        assert!(st.fighter("b").unwrap().hp < 10);
        assert_eq!(st.active_id(), Some("b"));
        let x = resolve(&st, "s", n + 1, "b", "Strike", "a", 0, "").unwrap();
        ev.push(x);
        let st = fold(&ev);
        assert_eq!((st.round, st.active_id()), (2, Some("a")));
    }

    #[test]
    fn at_zero_hp_you_are_down_not_dead_and_the_fight_ends_when_a_side_is() {
        let ents = vec![e("a", Side::Party, 15, 10, 10), e("b", Side::Opposition, 10, 3, 10)];
        let mut ev = vec![Event::Start { dm: false, entrants: ents }];
        let st = fold(&ev);
        ev.push(Event::Act { actor: "a".into(), action: "Strike".into(), target: "b".into(), die: 15, style: 0, why: "".into(), result: "hit".into(), delta: -5, effect: None, dmg: "5".into(), edge: 0, at: None });
        let st2 = fold(&ev);
        assert!(st2.fighter("b").unwrap().down);
        assert_eq!(st2.fighter("b").unwrap().hp, 0);
        assert!(!st2.active);
        assert_eq!(st2.beaten_side(), Some(Side::Opposition));
        assert!(resolve(&st2, "s", 0, "a", "Strike", "b", 0, "").is_err());
        let _ = st;
    }

    #[test]
    fn rewinding_folds_the_state_back_and_dice_do_not_change() {
        let ents = vec![e("a", Side::Party, 15, 10, 10), e("b", Side::Opposition, 10, 10, 10)];
        let start = Event::Start { dm: false, entrants: ents };
        let st = fold(&[start.clone()]);
        let x1 = resolve(&st, "s", 0, "a", "Strike", "b", 0, "").unwrap();
        let x2 = resolve(&st, "s", 0, "a", "Strike", "b", 0, "").unwrap();
        assert_eq!(x1, x2);
        let after = fold(&[start.clone(), x1]);
        let back = fold(&[start]);
        assert_ne!(after, back);
        assert_eq!(back.fighter("b").unwrap().hp, 10);
    }

    #[test]
    fn a_drafted_monster_is_read_checked_kept_and_saved_for_later() {
        let reply = "Here you go:\n```json\n{\"name\":\"Huge spider\",\"hp\":30000,\"ac\":14,\"note\":\"Venom: its bite may poison.\",\"actions\":[{\"name\":\"Bite\",\"bonus\":5,\"damage\":6,\"reach\":\"engaged\"},{\"name\":\"\",\"bonus\":1}]}\n```";
        let d = parse_drafts(reply);
        assert_eq!(d.len(), 1);
        assert_eq!((d[0].sheet.hp, d[0].sheet.actions.len(), d[0].sheet.actions[0].amount), (200, 1, 6));
        assert!(parse_drafts("no monsters here").is_empty());
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        let m = keep_monster(&conn, Some("s1"), d[0].clone()).unwrap();
        let (here, saved) = monsters(&conn, "s1").unwrap();
        assert_eq!((here.len(), saved.len()), (1, 0));
        // It falls in the fight and is still listed; unsaved ones can be forgotten, saved ones can't.
        set_monster_saved(&conn, &m.id, true).unwrap();
        forget_monster(&conn, &m.id).unwrap();
        assert_eq!(monsters(&conn, "s2").unwrap().1.len(), 1, "a saved monster joins other sessions' roster");
        set_monster_saved(&conn, &m.id, false).unwrap();
        forget_monster(&conn, &m.id).unwrap();
        assert!(monster(&conn, &m.id).is_err());
        assert!(crate::kinds::get(&conn, m.kind_id.as_deref().unwrap()).is_err(), "its drafted kind goes with it");
    }

    #[test]
    fn a_kind_places_several_and_old_monsters_become_kinds() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        // A monster from before kinds.
        conn.execute("INSERT INTO monster (id, session_id, name, note, sheet, saved, created_at) VALUES ('old', 's0', 'Rat', 'A big rat.', '{\"hp\":4,\"ac\":10,\"init\":1,\"actions\":[]}', 1, datetime('now'))", []).unwrap();
        let (_, saved) = monsters(&conn, "s1").unwrap();
        let rat = crate::kinds::get(&conn, saved[0].kind_id.as_deref().unwrap()).unwrap();
        assert!(rat.saved && rat.words.what == "A big rat.");
        assert_eq!(kind_sheet(&rat).unwrap().hp, 4);
        // Three goblins: one kind, three instances.
        let gob = keep_monster(&conn, Some("s1"), MonsterDraft { name: "Goblin".into(), note: "Small, mean.".into(), sheet: CombatSheet { hp: 7, ..Default::default() }, kind_id: None }).unwrap();
        let more = place_kind(&conn, "s1", gob.kind_id.as_deref().unwrap(), 2).unwrap();
        let names: Vec<_> = more.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Goblin 2", "Goblin 3"]);
        assert!(more.iter().all(|m| m.kind_id == gob.kind_id && m.sheet.hp == 7));
        // A variant fights with its own numbers over the parent's.
        let big = crate::kinds::variant(&conn, gob.kind_id.as_deref().unwrap(), "Goblin boss").unwrap();
        let mut b = crate::kinds::get(&conn, &big.id).unwrap();
        b.facets = serde_json::json!({"combat": {"core": {"hp": 20}}});
        crate::kinds::save(&conn, &b).unwrap();
        let boss = place_kind(&conn, "s1", &big.id, 1).unwrap();
        assert_eq!((boss[0].name.as_str(), boss[0].sheet.hp, boss[0].note.as_str()), ("Goblin boss", 20, "Small, mean."));
        let none = crate::kinds::save(&conn, &crate::kinds::Kind { name: "Ghost".into(), words: crate::kinds::Words { what: "A cold shape.".into(), ..Default::default() }, ..Default::default() }).unwrap();
        assert!(place_kind(&conn, "s1", &none.id, 1).unwrap_err().contains("no combat sheet"));
        // Its drafted stat block, accepted, goes onto the kind and one is placed.
        let ghost = keep_monster(&conn, Some("s1"), MonsterDraft { name: "Ghost".into(), note: String::new(), sheet: CombatSheet { hp: 9, ..Default::default() }, kind_id: Some(none.id.clone()) }).unwrap();
        assert_eq!((ghost.kind_id.as_deref(), ghost.sheet.hp, ghost.note.as_str()), (Some(none.id.as_str()), 9, "A cold shape."));
        assert_eq!(kind_sheet(&crate::kinds::get(&conn, &none.id).unwrap()).unwrap().hp, 9);
        assert_eq!(crate::kinds::list(&conn, false).unwrap().iter().filter(|k| k.name == "Ghost").count(), 1, "no second Ghost kind");
    }

    #[test]
    fn mechanics_are_an_overlay_with_a_source_and_the_card_is_untouched() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::schemas::migrate(&conn).unwrap();
        assert_eq!((overlay_source(&conn, "c1"), has_sheet(&conn, "c1")), (None, false));
        assert_eq!(sheet_of(&conn, "c1").unwrap(), CombatSheet::default());
        let s = CombatSheet { hp: 18, ac: 14, init: 0, actions: vec![Action { name: "Haymaker".into(), bonus: 3, amount: 6, dice: String::new(), reach: Zone::Engaged, effect: None }] };
        set_overlay(&conn, "c1", s.clone(), "kyma", "A brawler with very high endurance.").unwrap();
        assert_eq!(overlay_source(&conn, "c1").as_deref(), Some("kyma"));
        set_overlay(&conn, "c1", CombatSheet { hp: 12, ..s }, "desk", "").unwrap();
        assert_eq!((overlay_source(&conn, "c1").as_deref(), sheet_of(&conn, "c1").unwrap().hp), (Some("desk"), 12));
    }

    #[test]
    fn when_the_player_is_the_dm_they_act_for_the_opposition() {
        let ents = vec![e("a", Side::Party, 15, 10, 10), e("b", Side::Opposition, 10, 10, 10)];
        let st = fold(&[Event::Start { dm: true, entrants: ents.clone() }]);
        assert!(st.player_acts_for("b", "player") && !st.player_acts_for("a", "player"));
        let st = fold(&[Event::Start { dm: false, entrants: ents }]);
        assert!(st.player_acts_for("a", "a") && !st.player_acts_for("b", "a"));
    }

    #[test]
    fn a_rider_takes_hold_on_a_hit_for_extra_damage_and_is_named() {
        let mut a = e("a", Side::Party, 15, 10, 10);
        a.sheet.actions[0].effect = Some(Effect { name: "Venom".into(), chance: 100, extra: 2 });
        let st = fold(&[Event::Start { dm: false, entrants: vec![a, e("b", Side::Opposition, 10, 30, 10)] }]);
        let Event::Act { result, delta, effect, .. } = resolve(&st, "s", 0, "a", "Strike", "b", 0, "").unwrap() else { panic!() };
        if result == "hit" {
            assert_eq!((delta, effect.as_deref()), (-7, Some("Venom")));
        } else if result == "critical" {
            assert_eq!(delta, -12);
        }
        let none = CombatSheet { hp: 5, ac: 10, init: 0, actions: vec![Action { name: "x".into(), bonus: 0, amount: 1, dice: String::new(), reach: Zone::Near, effect: Some(Effect { name: "".into(), chance: 50, extra: 2 }) }] }.tidy();
        assert!(none.actions[0].effect.is_none(), "an unnamed rider is dropped");
    }

    /// The first roll of this kind of result, found by trying successive combat dice.
    fn first_roll(st: &State, actor: &str, target: &str, want: &str) -> Event {
        (0..5000)
            .map(|n| resolve(st, "s", n, actor, "Strike", target, 0, "").unwrap())
            .find(|x| matches!(x, Event::Act { result, .. } if result == want))
            .expect("a roll of that kind")
    }

    #[test]
    fn damage_dice_parse_and_others_do_not() {
        assert_eq!(parse_dice("1d8+2"), Some((1, 8, 2)));
        assert_eq!(parse_dice(" 2D6 - 1 "), Some((2, 6, -1)));
        assert_eq!(parse_dice("d4"), Some((1, 4, 0)));
        assert_eq!(parse_dice("3d10"), Some((3, 10, 0)));
        assert_eq!(parse_dice("1d20+20"), Some((1, 20, 20)));
        for bad in ["", "d", "0d6", "11d6", "1d1", "1d21", "1d6+21", "1d6-11", "1d6+", "1d6+-2", "2x6", "1d6d6", "abc", "-1d6"] {
            assert_eq!(parse_dice(bad), None, "{bad:?} should not parse");
        }
    }

    #[test]
    fn a_hit_with_dice_rolls_them_and_says_how() {
        let mut a = e("a", Side::Party, 15, 10, 10);
        a.sheet.actions[0].dice = "1d6+2".into();
        let st = fold(&[Event::Start { dm: false, entrants: vec![a, e("b", Side::Opposition, 10, 30, 10)] }]);
        let Event::Act { result, delta, dmg, .. } = first_roll(&st, "a", "b", "hit") else { panic!() };
        assert_eq!(result, "hit");
        assert!((-8..=-3).contains(&delta), "1d6+2 is 3 to 8 damage, got {delta}");
        assert!(dmg.starts_with("1d6+2: ") && dmg.ends_with(&format!(" = {}", -delta)), "got {dmg:?}");
    }

    #[test]
    fn a_critical_doubles_the_dice_not_the_modifier() {
        let mut a = e("a", Side::Party, 15, 10, 10);
        a.sheet.actions[0].dice = "1d6+2".into();
        let st = fold(&[Event::Start { dm: false, entrants: vec![a, e("b", Side::Opposition, 10, 30, 10)] }]);
        let Event::Act { delta, dmg, .. } = first_roll(&st, "a", "b", "critical") else { panic!() };
        assert!((-14..=-6).contains(&delta), "2d6+2 is 4 to 14 damage, got {delta}");
        assert!(dmg.starts_with("2d6+2: ") && dmg.ends_with(&format!(" = {}", -delta)), "got {dmg:?}");
    }

    #[test]
    fn a_fixed_action_still_hits_for_its_number_and_says_so() {
        let st = fold(&[Event::Start { dm: false, entrants: vec![e("a", Side::Party, 15, 10, 10), e("b", Side::Opposition, 10, 30, 10)] }]);
        let Event::Act { delta, dmg, .. } = first_roll(&st, "a", "b", "hit") else { panic!() };
        assert_eq!((delta, dmg.as_str()), (-5, "5"));
        let Event::Act { delta, dmg, .. } = first_roll(&st, "a", "b", "critical") else { panic!() };
        assert_eq!((delta, dmg.as_str()), (-10, "10"));
        let Event::Act { delta, dmg, .. } = (0..5000).map(|n| resolve(&st, "s", n, "a", "Strike", "b", 0, "").unwrap()).find(|x| matches!(x, Event::Act { result, .. } if result == "miss" || result == "fumble")).unwrap() else { panic!() };
        assert_eq!((delta, dmg.as_str()), (0, ""), "no hit, no damage text");
    }

    #[test]
    fn a_heal_rolls_its_dice_as_healing() {
        let mut a = e("a", Side::Party, 15, 10, 10);
        a.sheet = CombatSheet { actions: vec![Action { name: "Mend".into(), bonus: 0, amount: -4, dice: "1d6+1".into(), reach: Zone::Engaged, effect: None }], ..a.sheet }.tidy();
        let st = fold(&[Event::Start { dm: false, entrants: vec![a, e("b", Side::Party, 10, 30, 10)] }]);
        let Event::Act { delta, dmg, .. } = resolve(&st, "s", 0, "a", "Mend", "b", 0, "").unwrap() else { panic!() };
        assert!((2..=7).contains(&delta), "1d6+1 heals 2 to 7, got {delta}");
        assert!(dmg.starts_with("1d6+1: "));
    }

    #[test]
    fn tidy_drops_bad_dice_and_sets_the_average_for_the_rest() {
        let act = |name: &str, amount: i32, dice: &str| Action { name: name.into(), bonus: 1, amount, dice: dice.into(), reach: Zone::Engaged, effect: None };
        let sheet = CombatSheet { hp: 10, ac: 10, init: 0, actions: vec![act("Bite", 0, "1d8+2"), act("Bad", 4, "3d1"), act("Mend", -1, "1d6+1")] }.tidy();
        assert_eq!((sheet.actions[0].dice.as_str(), sheet.actions[0].amount), ("1d8+2", 7), "average of 1d8+2 is 6.5, rounded up");
        assert_eq!((sheet.actions[1].dice.as_str(), sheet.actions[1].amount), ("", 4));
        assert_eq!((sheet.actions[2].dice.as_str(), sheet.actions[2].amount), ("1d6+1", -5), "a heal keeps its sign");
    }

    #[test]
    fn a_described_action_earns_a_bounded_style_and_a_sheet_is_kept_runnable() {
        let ents = vec![e("a", Side::Party, 15, 10, 30), e("b", Side::Opposition, 10, 10, 30)];
        let st = fold(&[Event::Start { dm: false, entrants: ents }]);
        let Event::Act { style, why, .. } = resolve(&st, "s", 0, "a", "Strike", "b", 9, "swings from the chandelier").unwrap() else { panic!() };
        assert_eq!((style, why.as_str()), (3, "swings from the chandelier"));
        let sheet = CombatSheet { hp: 9999, ac: 0, init: 9, actions: vec![] }.tidy();
        assert_eq!(sheet.init, 4, "initiative is kept within -2..+4");
        assert_eq!((sheet.hp, sheet.ac, sheet.actions.len()), (200, 5, 1));
    }
}
