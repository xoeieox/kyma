// Monster kinds (r3): shapes of src-tauri/src/engine/kinds.rs and typed
// wrappers over the kind_* commands in src-tauri/src/commands/kinds.rs.
// They live in library.db, so outside Tauri (plain `pnpm dev`) there are none.

import { invoke, isTauri } from '@tauri-apps/api/core';
import type { DraftTurn, FieldDef } from '../create/contracts';

export interface Words {
  what: string;
  looks: string;
  behaves: string;
  found: string;
}

/** A stage of a life: years, and how the creature is then (D-298). */
export interface Stage {
  name: string;
  from_years: number;
  to_years: number | null;
  behavior_note: string;
}

/** A form a specialised species passes through. Notes only: no rig changes. */
export interface Phase {
  name: string;
  from_years: number;
  to_years: number | null;
  note: string;
}

export interface Life {
  lifespan: number | null;
  stages: Stage[];
  phases: Phase[];
}

/** A pointer to a culture, which is written in a world or lorebook, not here. `open`: named, not written yet. */
export interface CulturePointer {
  target: 'lorebook' | 'world' | 'open';
  id: string;
  name: string;
}

/** `facets`: `{ slot: { section: { field: value } } }`; each mod reads only its slot. */
export interface Kind {
  id: string;
  name: string;
  extends: string | null;
  words: Words;
  facets: Record<string, Record<string, Record<string, unknown>>>;
  source: string;
  saved: boolean;
  hash: string;
  /** Mindless unless said otherwise; a character made from it may break from it (D-297). */
  mindless: boolean;
  life: Life;
  cultures: CulturePointer[];
  /** The youngest age one of it counts as an adult. Never below 18 (D-188); none: 18. */
  adult_from: number | null;
}

export interface Became {
  character_id: string;
  name: string;
  made: boolean;
}

export interface Section {
  id: string;
  label: string;
  help: string;
  fields: FieldDef[];
  /** Kyma drafts it: the editor offers to. */
  drafted: boolean;
}

export interface Facet {
  slot: string;
  label: string;
  sections: Section[];
}

export interface KindView {
  kind: Kind;
  /** As play reads it: folded through its variants. */
  resolved: Kind;
  /** The slots of the mods loaded now. */
  facets: Facet[];
  parent_name: string | null;
  /** [id, name] of kinds that vary this one. */
  variants: [string, string][];
  placed: number;
}

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject('Monsters are kept in the app’s library.');

export const listKinds = () => (isTauri() ? invoke<Kind[]>('kind_list') : Promise.resolve([] as Kind[]));
export const getKind = (id: string) => call<KindView>('kind_get', { id });
export const newKind = (name = '') => call<KindView>('kind_new', { name });
export const saveKind = (kind: Kind) => call<KindView>('kind_save', { kind });
export const variantOf = (parent: string, name = '') => call<KindView>('kind_variant', { parent, name });
export const setSaved = (id: string, saved: boolean) => call<KindView>('kind_set_saved', { id, saved });
export const forgetKind = (id: string) => call<boolean>('kind_forget', { id });
export const draftFacet = (id: string, slot: string, section: string) => call<Record<string, unknown>>('kind_draft_facet', { id, slot, section });

/** A creature that speaks or is named becomes a character that records its kind (D-222). Null: it stays a monster. */
export const becomeCharacter = (kindId: string, name: string, speaks = false, sessionId: string | null = null) =>
  call<Became | null>('kind_become_character', { kindId, name, speaks, sessionId });
export const nameMonster = (sessionId: string, id: string, name: string, speaks = false) =>
  call<{ monsters: unknown; character: Became | null }>('monster_name', { sessionId, id, name, speaks });

export const WORDS: { key: keyof Words; label: string; hint: string }[] = [
  { key: 'what', label: 'What it is', hint: 'A sentence or two: what kind of thing this is.' },
  { key: 'looks', label: 'How it looks', hint: 'What you see, hear and smell when it’s near.' },
  { key: 'behaves', label: 'How it behaves', hint: 'Its instincts and habits, how it fights, any tricks. The narrator plays it from this.' },
  { key: 'found', label: 'Where it’s found', hint: 'Places, times, company.' }
];

export interface KindAssistView {
  kind: KindView;
  turns: DraftTurn[];
}

/** The editor's labels for what Kyma may suggest (src-tauri/src/app/kind_assist.rs). */
export const KIND_ASSIST_LABELS: Record<string, string> = {
  name: 'Name',
  what: 'What it is',
  looks: 'How it looks',
  behaves: 'How it behaves and fights',
  found: 'Where it’s found'
};

export const kindAssist = (id: string, open = true) => call<KindAssistView>('kind_assist', { id, open });
export const kindAssistSend = (id: string, line: string, focus: string[] = []) => call<KindAssistView>('kind_assist_send', { id, line, focus });
export const kindAssistResolve = (id: string, proposalId: string, accept: boolean, value: unknown = null) =>
  call<KindAssistView>('kind_assist_resolve', { id, proposalId, accept, value });
