// Encounters (D-062): shapes of src-tauri/src/encounter.rs and wrappers over
// the encounter_* commands. The engine decides every number; the chat voices it.

import { invoke, isTauri } from '@tauri-apps/api/core';

export type Zone = 'engaged' | 'near' | 'far';
export type Side = 'party' | 'opposition';

export interface Action {
  name: string;
  /** Added to the d20. */
  bonus: number;
  /** Damage on a hit; negative heals an ally. The average when `dice` is set. */
  amount: number;
  /** Damage dice such as "1d8+2", rolled instead of `amount`. */
  dice?: string;
  reach: Zone;
  /** A rider on a hit (a poison): chance in percent, extra damage. */
  effect?: { name: string; chance: number; extra: number } | null;
}

export interface CombatSheet {
  hp: number;
  ac: number;
  init?: number;
  actions: Action[];
}

export interface Entrant {
  id: string;
  name: string;
  side: Side;
  sheet: CombatSheet;
  zone: Zone;
  initiative: number;
  note?: string;
  /** In DM mode, an opposition fighter the DM handed to Kyma (D-153). */
  kyma?: boolean;
}

export interface Fighter {
  entrant: Entrant;
  hp: number;
  down: boolean;
  /** distracted, defending, provoked:<id>, yielded. */
  conditions: string[];
}

/** What a fighter means to do this round (F1). */
export interface Intent {
  actor: string;
  kind: 'attack' | 'heal' | 'social' | 'attempt' | 'hold';
  action: string;
  target: string;
  line: string;
  reason?: string;
  style: number;
  why?: string;
  dc: number;
  pick?: boolean;
}

/** An intent as the screen shows it, telegraphed before you choose (D-144). */
export interface IntentView {
  actor: string;
  name: string;
  side: Side;
  kind: string;
  line: string;
  reason: string;
  /** You chose it. */
  yours: boolean;
  /** Kyma's engine picked it: the model gave nothing usable. */
  pick: boolean;
}

/** One line of the combat log panel (encounter.rs `Row`). */
export interface LogRow {
  /** The chat line it came from. */
  id: string;
  round: number;
  kind: 'start' | 'act' | 'social' | 'attempt' | 'hold' | 'stale' | 'move' | 'hand' | 'chosen' | 'declare' | 'end';
  text: string;
  note?: string;
}

/** Moves everyone has that do no damage (r4 §2.2). */
export const SOCIAL = ['Distract', 'Taunt', 'Trick', 'Demand surrender'] as const;

/** A condition in words for a card's chip. */
export function conditionWord(c: string): string {
  return c.startsWith('provoked:') ? 'provoked' : c === 'defending' ? 'guarding' : c === 'yielded' ? 'yielded' : c;
}

export interface EncounterState {
  active: boolean;
  /** The player is the dungeon master and acts for the opposition. */
  dm: boolean;
  round: number;
  order: string[];
  fighters: Fighter[];
  turn: number;
  pending: Intent[];
  stale: string | null;
}

export interface Candidate {
  id: string;
  name: string;
  has_sheet: boolean;
  /** kyma (read from the card), desk (you set it), or null on the plain default. */
  source: 'kyma' | 'desk' | null;
  sheet: CombatSheet;
}

export interface EncounterView {
  state: EncounterState;
  player_id: string;
  candidates: Candidate[];
  said: string[];
  /** It's the player's turn to choose (their fighter, or as DM a monster). */
  acting: boolean;
  /** What the people here hold to (D-065). */
  limits: Holds[];
  /** "Initiative · Ada 16 · Mordecai 12 · you act first" while a fight runs. */
  initiative: string;
  /** What the fight waits on: the others declaring, you choosing, or the engine resolving. */
  phase: 'declare' | 'choose' | 'resolve' | null;
  /** Whom you choose for now (your character, or as DM a monster). */
  choosing: string | null;
  intents: IntentView[];
  log: LogRow[];
  /** Why the round paused for you to choose again (D-145). */
  stale: string | null;
}

export interface Holds {
  id: string;
  name: string;
  /** False reads "No consent declared". */
  declared: boolean;
  wont_do: string[];
  never_goes: string[];
}

export interface MonsterIn {
  name: string;
  hp: number;
  ac: number;
  init?: number;
  actions: Action[];
  note?: string;
  /** The kind it is one of, when it came from one. */
  kind_id?: string | null;
}

/** A drafted or written monster before it's kept. With `kind_id`, a stat
 *  block for that kind (it had none): accepting writes it onto the kind. */
export interface MonsterDraft {
  name: string;
  note: string;
  sheet: CombatSheet;
  kind_id?: string | null;
}

export interface Monster extends MonsterDraft {
  id: string;
  saved: boolean;
  session_id: string | null;
}

export interface Monsters {
  /** Made in this session; kept after they fall. */
  here: Monster[];
  /** Saved from anywhere: the roster. */
  saved: Monster[];
}

/** What a `combat` log line holds (encounter.rs `Logged`). */
export interface CombatLine {
  event: 'start' | 'act' | 'move' | 'end' | 'declare' | 'social' | 'attempt' | 'hold' | 'stale' | 'hand';
  said: string;
  actor?: string;
  target?: string;
  action?: string;
  /** How the damage or heal was rolled: "1d8+2: 5+2 = 7". */
  dmg?: string;
  result?: string;
  die?: number;
  style?: number;
  why?: string;
  delta?: number;
  /** social: the target's d20; attempt: the 2d6 and difficulty. */
  against?: number;
  dice?: number[];
  dc?: number;
  what?: string;
  condition?: string | null;
  edge?: number;
  chosen?: boolean;
}

export function combatOf(content: string): CombatLine | null {
  try {
    return JSON.parse(content) as CombatLine;
  } catch {
    return null;
  }
}

export const activeId = (s: EncounterState): string | null => (s.active ? (s.order[s.turn] ?? null) : null);

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject('Fights run in the Kyma app.');

export const getEncounter = (sessionId: string) => call<EncounterView>('encounter_get', { sessionId });
export const startEncounter = (sessionId: string, monsters: MonsterIn[], dm = false) => call<EncounterView>('encounter_start', { sessionId, monsters, dm });
/** Your move in your own words; `acted` is false when the line was talk. */
export const sayInEncounter = (sessionId: string, text: string, action: string | null, target: string | null) =>
  call<{ view: EncounterView; acted: boolean }>('encounter_say', { sessionId, text, action, target });
/** Everyone you don't decide declares for the round. */
export const declareEncounter = (sessionId: string) => call<EncounterView>('encounter_declare', { sessionId });
/** The engine resolves the round in initiative order; `voice` when a reply should narrate it. */
export const resolveEncounter = (sessionId: string) => call<{ view: EncounterView; voice: boolean }>('encounter_resolve', { sessionId });
/** As DM, hand opposition fighters to Kyma or take them back. */
export const handEncounter = (sessionId: string, ids: string[], kyma: boolean) => call<EncounterView>('encounter_hand', { sessionId, ids, kyma });
/** An out-of-character line in a fight, to Kyma. */
export const asideInEncounter = (sessionId: string, text: string) => call<EncounterView>('encounter_aside', { sessionId, text });

/** Out of character in a fight: ((…)), or a line to Kyma by name. */
export function isAside(line: string): boolean {
  const t = line.trimStart();
  if (t.startsWith('((')) return true;
  return /^[*"]*kyma(?![\p{L}\p{N}])/iu.test(t);
}
export const restEncounter = (sessionId: string, hp: number | null = null, why: string | null = null) => call<EncounterView>('encounter_rest', { sessionId, hp, why });
export const endEncounter = (sessionId: string, reason: string | null = null) => call<EncounterView>('encounter_end', { sessionId, reason });
export const setSheet = (characterId: string, sheet: CombatSheet) => call<CombatSheet>('encounter_sheet_set', { characterId, sheet });

export const listMonsters = (sessionId: string) => call<Monsters>('monster_list', { sessionId });
export const keepMonster = (sessionId: string, draft: MonsterDraft) => call<Monsters>('monster_keep', { sessionId, draft });
export const saveMonster = (sessionId: string, id: string, saved: boolean) => call<Monsters>('monster_save', { sessionId, id, saved });
export const forgetMonster = (sessionId: string, id: string) => call<Monsters>('monster_forget', { sessionId, id });
/** Place `count` of one of your monster kinds in this session. */
export const placeMonsters = (sessionId: string, kindId: string, count = 1) => call<Monsters>('monster_place', { sessionId, kindId, count });
/** Kyma drafts monsters; with fromRoster it only picks among the saved ones. */
export const draftMonsters = (sessionId: string, text: string, fromRoster = false) =>
  call<MonsterDraft[]>('monster_draft', { sessionId, text, fromRoster });

/** Kyma's reading of a card as d20 numbers, before you accept it. */
export interface OverlayDraft {
  id: string;
  name: string;
  why: string;
  sheet: CombatSheet;
}
export const overlayDraft = (sessionId: string, ids: string[] | null = null) => call<OverlayDraft[]>('overlay_draft', { sessionId, ids });
export const overlayAccept = (characterId: string, sheet: CombatSheet, why: string, edited: boolean) =>
  call<CombatSheet>('overlay_accept', { characterId, sheet, why, edited });

/** What picked characters hold to, before a session exists (D-065). */
export const consentFor = (characterIds: string[]) => call<Holds[]>('consent_for', { characterIds });
