// The body mod's calls (D-171). Shapes mirror src-tauri/src/commands/body.rs.
// Every edit is a claim line ("Mara: assume(kneeling)") through the same gate
// the cast and the player's reader use; the GM may do a refused one anyway.

import { invoke, isTauri } from '@tauri-apps/api/core';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri()
    ? invoke<T>(cmd, args)
    : Promise.reject(new Error('Sessions run in the Kyma app, not a plain browser tab.'));

export type Range = 'contact' | 'adjacent' | 'near' | 'far';
export type ContactKind = 'holds' | 'hand_on' | 'foot_on' | 'rests_on' | 'inside';

export interface Worn {
  item: string;
  label: string;
  region: string;
  weird: boolean;
  /** Every region it covers (both feet for boots); empty means just `region`. */
  covers?: string[];
  /** Clothes and armour layer, 1 (socks) to 6 (a cloak): higher sits over lower. */
  layer?: number | null;
}

export interface HeldView {
  item: string;
  label: string;
  hands: string[];
  profile: string;
}

export interface BodyCard {
  id: string;
  name: string;
  posture: string;
  posture_label: string;
  base: string;
  custom: string | null;
  lifted: string[];
  support: string[];
  face: string | null;
  back_to: string | null;
  worn: Worn[];
  held: HeldView[];
  load_kg: number;
  capacity_kg: number;
  tier: 'light' | 'burdened' | 'overloaded';
  pinned_by: string | null;
  /** Its own parts past the rig; gated ones only when Kyma's settings allow them. */
  parts: PartView[];
  /** 18 or over by its stated age; with no age stated, nothing in a gated family touches this body. */
  adult: boolean;
  /** The stated age (the table's, else the card's). */
  age: number | null;
  /** Why there's no age: "not stated", "no card", or the card states more than one. */
  age_note: string | null;
  /** Kept out of the gated families this scene. */
  out: boolean;
  /** What it feels, in its ladders' words; empty at rest or with no ladders loaded. */
  sensing: string;
}

export interface PartView {
  id: string;
  /** The definition it is an instance of (what Remove takes off). */
  def: string;
  label: string;
  family: string;
  gated: boolean;
  /** Shown to the cast and usable in claims here. */
  in_play: boolean;
  attrs: Record<string, string>;
  /** The card's own words for it. */
  card: string | null;
}

export interface FamilyView {
  id: string;
  label: string;
  gated: boolean;
  declared: boolean;
  parts: string[];
}

export interface Scene {
  families: string[];
  out: string[];
}

/** A row of a body's parts, as the card's list writes them. */
export interface PartRow {
  part: string;
  count?: number | null;
  attrs?: Record<string, string>;
  text?: string | null;
}

export interface ContactView {
  from: string;
  limb: string;
  kind: ContactKind;
  to: string;
  region: string | null;
  pin: boolean;
  words: string;
}

export interface Waiting {
  n: number;
  actor: string;
  claim: string;
  reason: string;
  say: string;
  source: string;
}

export interface LogLine {
  n: number;
  source: string;
  claim: string;
  words: string;
  refused: boolean;
}

export interface TieView {
  words: string;
  bodies: string[];
  by: string;
  /** The claim that undoes it. */
  untie: string;
}

export interface BodyView {
  on: boolean;
  bodies: BodyCard[];
  anchors: string[];
  contacts: ContactView[];
  /** What is tied to what. */
  ties: TieView[];
  distances: { a: string; b: string; range: Range }[];
  waiting: Waiting[];
  log: LogLine[];
  block: string;
  /** Kyma's settings allow gated families. */
  adult_ok: boolean;
  families: FamilyView[];
  scene: Scene;
  /** Claims the table forced past the rules, and whose seat (table authority, D-177). Newest first. */
  overrides: Overridden[];
  /** Items the story named that no pack has: each is a "new item?" chip (slice 2b). */
  new_items: NewItem[];
  /** What became of earlier ones, newest first. */
  item_notes: { slug: string; label: string; state: 'added' | 'declined'; n: number }[];
}

export interface NewItem {
  slug: string;
  label: string;
  guess: { kg: number; hands: string; usual: string; small: boolean; basis: string };
  /** The claims held for it; one entry per item however often it is named. */
  claims: { n: number; who: string; claim: string }[];
}

export interface Overridden {
  n: number;
  message_id: string | null;
  by: string;
  by_name: string;
  mod_id: string;
  claim: string;
  /** What the gate had said; empty when the claim would have stood. */
  reason: string;
  say: string;
  created_at: string;
}

export interface PostureView {
  slug: string;
  label: string;
  base: string;
  method: string;
  guard: boolean;
}

export interface ItemView {
  slug: string;
  label: string;
  usual: string;
  allowed: string[];
  tags: string[];
  kg: number;
  weapon: boolean;
  profile: string;
}

export interface PackView {
  name: string;
  version: string;
  provenance: string;
  regions: string[];
  postures: PostureView[];
  items: ItemView[];
  verbs: string;
}

export interface DoResult {
  view: BodyView;
  refusal: { reason: string; say: string } | null;
}

export const bodyView = (sessionId: string) => call<BodyView>('body_view', { sessionId });
export const bodyPack = () => call<PackView>('body_pack');
export const bodyTrack = (sessionId: string, on: boolean) => call<BodyView>('body_track', { sessionId, on });
export const bodyDo = (sessionId: string, claim: string, force = false) => call<DoResult>('body_do', { sessionId, claim, force });
export const bodyItemAccept = (sessionId: string, slug: string) => call<BodyView>('body_item_accept', { sessionId, slug });
export const bodyItemDecline = (sessionId: string, slug: string) => call<BodyView>('body_item_decline', { sessionId, slug });
export const bodySettle = (sessionId: string, n: number, allow: boolean) => call<BodyView>('body_settle', { sessionId, n, allow });

/** "hand_r" → "right hand"; "hand_l2" → "left hand (2)". */
export function regionWords(r: string): string {
  const m = r.match(/^(.*)_([lr])(\d*)$/) ?? r.match(/^(.*)_()(\d+)$/);
  if (!m) return r.replace(/_/g, ' ');
  const side = m[2] === 'l' ? 'left ' : m[2] === 'r' ? 'right ' : '';
  return side + m[1].replace(/_/g, ' ') + (m[3] ? ` (${m[3]})` : '');
}

export const bodyScene = (sessionId: string, families: string[], out: string[]) => call<BodyView>('body_scene', { sessionId, families, out });
export const bodyAge = (sessionId: string, id: string, age: number | null) => call<BodyView>('body_age', { sessionId, id, age });
export const bodyParts = (sessionId: string, id: string, rows: PartRow[]) => call<BodyView>('body_parts', { sessionId, id, rows });
export const bodyPartAdd = (sessionId: string, id: string, row: PartRow) => call<BodyView>('body_part_add', { sessionId, id, row });
export const bodyPartRemove = (sessionId: string, id: string, def: string) => call<BodyView>('body_part_remove', { sessionId, id, def });
export const bodyAttr = (sessionId: string, id: string, part: string, key: string, value: string | null) =>
  call<BodyView>('body_attr', { sessionId, id, part, key, value });
export const bodyEase = (sessionId: string, id: string, part: string | null = null) => call<BodyView>('body_ease', { sessionId, id, part });
export const bodyPort = (sessionId: string, id: string) => call<BodyView>('body_port', { sessionId, id });

export interface AdultSetting {
  on: boolean;
  attested_at: string | null;
}
/** One pack as the loader saw it (D-178). */
export interface PackRow {
  name: string;
  version: string;
  /** The mod that reads it; "" for data no loaded mod reads yet. */
  for_mod: string;
  place: string;
  builtin: boolean;
  /** Its mod can't run without it, so it can't be switched off. */
  required: boolean;
  state: 'loaded' | 'off' | 'held back' | 'problem' | 'unread';
  /** The pack it builds on, the mods it needs besides its own, and where it says it came from. */
  extends: string;
  needs: string[];
  provenance: string;
  /** Why it isn't loaded, in words. */
  why: string;
}
export interface PacksLoaded {
  loaded: string[];
  held_back: string[];
  /** Names a pack leans on another pack for (never an error). */
  warnings: string[];
  errors: string[];
  /** Switched off in Settings. */
  off: string[];
  packs: PackRow[];
}
export const settingsAdultGet = () => call<AdultSetting>('settings_adult_get');
export const settingsAdultSet = (on: boolean, attest: boolean) => call<AdultSetting>('settings_adult_set', { on, attest });
export const bodyPacksReload = () => call<PacksLoaded>('body_packs_reload');
/** Switch a pack on or off for this app; the packs are read again. */
export const packsSetOn = (name: string, on: boolean) => call<PacksLoaded>('packs_set_on', { name, on });

/** Where packs are read from: the folder chosen in Settings, else Kyma's own. */
export interface PacksFolder {
  dir: string;
  default_dir: string;
  chosen: boolean;
}
export const settingsPacksGet = () => call<PacksFolder>('settings_packs_get');
/** Choose the packs folder; null goes back to Kyma's own. */
export const settingsPacksSet = (dir: string | null) => call<PacksFolder>('settings_packs_set', { dir });

export const covering = (w: Worn): string[] => (w.covers && w.covers.length ? w.covers : [w.region]);

/** What a body wears on one region, outermost first. */
export function wornOn(worn: Worn[], region: string): Worn[] {
  return worn.filter((w) => covering(w).includes(region)).sort((a, b) => (b.layer ?? 0) - (a.layer ?? 0));
}

/** The piece right under this one, if any (the gambeson under the mail). */
export function wornUnder(worn: Worn[], w: Worn): Worn | undefined {
  const l = w.layer;
  if (l == null) return undefined;
  const mine = covering(w);
  return worn
    .filter((o) => o.item !== w.item && o.layer != null && o.layer < l && covering(o).some((r) => mine.includes(r)))
    .sort((a, b) => (b.layer ?? 0) - (a.layer ?? 0) || shared(b, mine) - shared(a, mine))[0];
}

const shared = (w: Worn, regions: string[]) => covering(w).filter((r) => regions.includes(r)).length;

/** "foot_l, foot_r, ankle_l" → "feet, left ankle". */
export function coverWords(regions: string[]): string {
  const plural: Record<string, string> = { foot: 'feet', calf: 'calves', fingers: 'fingers' };
  const out: string[] = [];
  for (const r of regions) {
    const stem = r.replace(/_[lr]$/, '');
    const other = r.endsWith('_l') ? `${stem}_r` : `${stem}_l`;
    const word = stem !== r && regions.includes(other) ? (plural[stem] ?? `${stem.replace(/_/g, ' ')}s`) : regionWords(r);
    if (!out.includes(word)) out.push(word);
  }
  return out.join(', ');
}

export const RANGE_WORDS: Record<Range, string> = {
  contact: 'touching',
  adjacent: "arm's reach",
  near: 'near',
  far: 'far'
};

export const SOURCE_WORDS: Record<string, string> = {
  gm: 'you, in the panel',
  pc: 'your line',
  npc: 'a reply',
  engine: 'Kyma'
};

export const bodyAnchor = (sessionId: string, name: string) => call<BodyView>('body_anchor', { sessionId, name });
