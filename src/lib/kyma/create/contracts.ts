// Create vertical contracts, ported from the Claude Design handoff's
// `src/lib/kyma-create-contracts.js` (JSDoc) to TypeScript.
//
// Wired: the character draft, provenance, limits and the import check mirror
// src-tauri/src/create.rs. WIRED LOCALLY (shapes the later slices need, not
// backed by Rust yet): Proposal, MaterialUse, CompiledEntry, Pack and blocks,
// KymaMessage. Field names follow the handoff, except the draft's card fields,
// which keep SillyTavern's names (first_mes, mes_example…) like CardView does.

import type { LorebookSummary } from '../library';

/** item and setting are stubs ("soon"): type chips and results only, never drafts. */
export type EntityKind = 'character' | 'scene' | 'world' | 'pack' | 'lore' | 'item' | 'setting' | 'monster';

/** authored ✎ typed by you · assisted ◇ Kyma proposed, you accepted · played ▸ came out
 *  of a session · imported ↧ verbatim from a file. */
export type Provenance = 'authored' | 'assisted' | 'played' | 'imported';

export const PROVENANCE_MARK: Record<Provenance, string> = {
  authored: '✎ authored',
  assisted: '◇ assisted',
  played: '▸ played',
  imported: '↧ imported'
};

/** One half of the limits question: phrases, or the explicit answer "nothing". */
export type LimitAnswer = string[] | 'nothing' | null;

/** Two optional fields. "Nothing" is a valid explicit answer. Never inferred
 *  from tags or text (D-024). `by: 'suggested'` marks a player's settings for a
 *  card whose author declared none (D-033). */
export interface Limits {
  wontDo: LimitAnswer;
  neverGoes: LimitAnswer;
  declared: boolean;
  by?: 'author' | 'suggested';
}

/** A character's fields: the SillyTavern card plus Kyma's own (exported under
 *  extensions.kyma, never in the card fields). */
export interface CharacterFields {
  name: string;
  description: string;
  personality: string;
  scenario: string;
  first_mes: string;
  alternate_greetings: string[];
  mes_example: string;
  system_prompt: string;
  post_history_instructions: string;
  creator: string;
  creator_notes: string;
  character_version: string;
  tags: string[];
  tagline: string;
  history: string;
  limits: Limits | null;
  ties: unknown[];
  /** Material pulled in; Inspire uses are recorded too. */
  uses: { materialId: string; verb: MaterialVerb; name: string; kind?: string }[];
  /** The card's details (D-189): canonical, pack and your own fields, in your words. Age is required. */
  details: Detail[];
}

/** One answered field (src-tauri/src/engine/fields.rs `Detail`). */
export interface Detail {
  id: string;
  label: string;
  value: string;
  family?: string | null;
  gated?: boolean;
  part?: string | null;
  attr?: string | null;
}

/** One field a card can fill in (`FieldDef`). `source` is `kyma` or a pack's name. */
export interface FieldDef {
  id: string;
  label: string;
  kind: 'number' | 'word' | 'text' | string;
  unit: string | null;
  values: string[];
  help: string | null;
  required: boolean;
  family: string | null;
  gated: boolean;
  part: string | null;
  attr: string | null;
  /** Parts the field is about: it shows only on a card that has one of them. */
  requires?: string[];
  source: string;
}

/** The parts a card's answers put on its body (fields.rs `parts_present`). */
export function partsPresent(defs: FieldDef[], details: Detail[]): string[] {
  const none = (v: string) => ['', '0', 'no', 'none', 'absent'].includes(v.trim().toLowerCase());
  return defs
    .filter((f) => !f.attr && f.part && details.some((d) => d.id === f.id && !none(d.value)))
    .map((f) => f.part as string);
}

/** Whether a field applies to a body with these parts (fields.rs `applies`). */
export function applies(f: FieldDef, present: string[]): boolean {
  const req = f.requires ?? [];
  return (!f.attr || !f.part || present.includes(f.part)) && (req.length === 0 || req.some((p) => present.includes(p)));
}

/** What Create offers: Kyma's canonical fields, then each loaded pack's. */
export interface FieldDefs {
  canonical: FieldDef[];
  packs: FieldDef[];
  adult_ok: boolean;
}

/** The years an Age answer states: one number in it, else none. */
export function ageYears(details: Detail[]): number | null {
  const d = details.find((x) => x.id === 'age' && x.value.trim());
  const nums = d ? d.value.match(/\d{1,4}/g) ?? [] : [];
  return nums.length === 1 ? Number(nums[0]) : null;
}

export const emptyFields = (): CharacterFields => ({
  name: '',
  description: '',
  personality: '',
  scenario: '',
  first_mes: '',
  alternate_greetings: [],
  mes_example: '',
  system_prompt: '',
  post_history_instructions: '',
  creator: '',
  creator_notes: '',
  character_version: '',
  tags: [],
  tagline: '',
  history: '',
  limits: null,
  ties: [],
  uses: [],
  details: []
});

export type FieldKey = keyof CharacterFields;

export interface Draft {
  id: string;
  kind: EntityKind;
  fields: CharacterFields;
  /** Per field key. */
  provenance: Partial<Record<FieldKey, Provenance>>;
  /** The version this draft edits; saving writes a child of it. */
  parent_id: string | null;
  parent_name: string | null;
  has_portrait: boolean;
  /** From the parent card; travels verbatim. */
  lorebook: LorebookSummary | null;
  /** Author-declared limits on the parent: shown and locked (tighten only). */
  author_limits: Limits | null;
  /** Card keys kept verbatim that no form field shows. */
  kept_keys: string[];
  status: 'open' | 'saved' | 'abandoned';
  updated_at: string;
  /** Handoff field: false until Save to roster. Drafts are invisible in Play. */
  inRoster?: false;
  /** WIRED LOCALLY until C4. */
  pending?: Proposal[];
  uses?: MaterialUse[];
}

export interface DraftSummary {
  id: string;
  name: string;
  description: string;
  parent_id: string | null;
  updated_at: string;
}

/** WIRED LOCALLY (C4). A change the model proposed and Kyma validated; never
 *  applied until you accept it. */
export interface Proposal {
  id: string;
  field: string;
  op: 'replace' | 'add' | 'new-field' | 'link' | 're-root';
  before: unknown;
  after: unknown;
  shapedBy: string | null;
  turnId: string;
  state: 'waiting' | 'accepted' | 'rejected' | 'edited';
}

/** inspire (default) = mood and style only · link = this exact object, pinned ·
 *  re-root = worlds only, a new local version with the original as parent. */
export type MaterialVerb = 'inspire' | 'link' | 're-root';

/** WIRED LOCALLY (C4). */
export interface MaterialUse {
  materialId: string;
  verb: MaterialVerb;
  role?: string;
  pinnedVersion?: string;
}

export type CheckId = 'first-message' | 'tags' | 'limits' | 'lorebook' | 'creator';

/** look = △ a fix · optional = ○ · info = shown, no action · ok = ✓. */
export interface ImportCheck {
  id: CheckId;
  level: 'look' | 'optional' | 'info' | 'ok';
  message: string;
  /** The recorded fix: {use: n} · {split: true} · {suggested: Limits} · {leave: true} · {later: true}. */
  resolution: Record<string, unknown> | null;
  detail: Record<string, unknown>;
}

/** One imported card in the queue. `open` = 0 skips itself. */
export interface CheckedCard {
  original_id: string;
  current_id: string;
  name: string;
  file: string;
  checks: ImportCheck[];
  open: number;
}

export interface ImportQueue {
  items: CheckedCard[];
  index: number;
}

/** WIRED LOCALLY (C6). Compile is re-runnable; the original entry is never modified. */
export interface CompiledEntry {
  sourceIndex: number;
  kind: string;
  name: string;
  is: string;
  rumour?: string;
  secret?: string;
  wakesOn: string[];
  ties: string[];
  flag: string | null;
  sure: boolean;
  state: 'proposed' | 'accepted' | 'rejected';
}

/** WIRED LOCALLY (C7). Packs are composed only from engine blocks. */
export type BlockKind = 'track' | 'check' | 'trigger' | 'clock' | 'condition';
export type Visibility = 'watched' | 'sheet' | 'fires';
export interface Block {
  id: string;
  kind: BlockKind;
  name: string;
  params: Record<string, unknown>;
  visibility: Visibility;
  provenance: Provenance;
  borrowedFrom: { pack: string; author: string } | null;
}
export interface Pack {
  id: string;
  name: string;
  tagline: string;
  blocks: Block[];
}
export interface PackApplication {
  characterId: string;
  apply: boolean;
  starts: { param: string; value: unknown; reason: string }[];
}

/** WIRED LOCALLY (C4). Kyma's messages in Create; tag renders after "KYMA ·". */
export interface KymaMessage {
  tag: 'ask' | 'reply' | 'checked' | 'no-reply' | 'declined' | 'cant';
  text: string;
  modelVerbatim: string | null;
}

/** Kind glyphs: the shape carries the kind. Drafts get a dashed border. */
export const KIND_GLYPH: Record<EntityKind, { g: string; round: boolean; label: string }> = {
  character: { g: '◉', round: true, label: 'person' },
  scene: { g: '▤', round: false, label: 'scene' },
  world: { g: '◍', round: true, label: 'world' },
  lore: { g: '¶', round: false, label: 'lore' },
  pack: { g: '⚙', round: false, label: 'pack' },
  item: { g: '◆', round: false, label: 'item' },
  setting: { g: '⌂', round: false, label: 'setting' },
  monster: { g: '✷', round: false, label: 'monster' }
};

/** The Kyma assistant in Create (C4 first slice): one suggestion on a draft field. */
export interface AssistProposal {
  id: string;
  field: string;
  /** replace sets the field; add appends to a list field (tags, other openings). A text field
   *  also takes append, prepend, edit (change the passage `find`) and insert_after / insert_before. */
  op: 'replace' | 'add' | 'update' | 'append' | 'prepend' | 'edit' | 'insert_after' | 'insert_before';
  /** The passage an edit or insert is about, as it stood in the draft. */
  find?: string | null;
  before: unknown;
  after: unknown;
  state: 'waiting' | 'accepted' | 'rejected' | 'edited';
  /** A detail's label, verbatim (`details.*` suggestions only). */
  label?: string | null;
}

export interface DraftTurn {
  id: string;
  role: 'you' | 'kyma';
  content: string;
  proposals: AssistProposal[];
  /** Kyma's ideas for what you might say next (its turns only). */
  next: string[];
  created_at: string;
  /** Which model voiced Kyma's turn (D-126); absent for yours. */
  voice?: import('../chat').Voice | null;
}

export interface AssistView {
  draft: Draft;
  turns: DraftTurn[];
}

/** Where a With Kyma conversation lives (a character draft, a scene…). */
export interface AssistOps {
  load: (open: boolean) => Promise<{ turns: DraftTurn[] }>;
  send: (line: string, focus: string[]) => Promise<{ turns: DraftTurn[] }>;
  resolve: (proposalId: string, accept: boolean, value: unknown) => Promise<{ turns: DraftTurn[] }>;
}

/** Character fields Kyma can suggest (src-tauri/src/assist.rs FIELDS, plus limits). */
export const CHARACTER_ASSIST_LABELS: Record<string, string> = {
  name: 'Name',
  tagline: 'Tagline',
  description: 'Description',
  personality: 'Personality',
  scenario: 'Scenario',
  first_mes: 'First message',
  alternate_greetings: 'Other openings',
  mes_example: 'Example dialogue',
  history: 'History',
  tags: 'Tags',
  creator_notes: 'Notes for players',
  system_prompt: 'System prompt',
  post_history_instructions: 'Post-history instructions',
  details: 'Details',
  limits: 'Limits'
};
