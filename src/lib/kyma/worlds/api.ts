// Worlds made in Create (D-205, D-206): shapes of src-tauri/src/engine/world.rs
// and typed wrappers over the world_* commands in src-tauri/src/commands/create.rs.
// They live in library.db, so outside Tauri (plain `pnpm dev`) there are none.

import { invoke, isTauri } from '@tauri-apps/api/core';
import type { DraftTurn } from '$lib/kyma/create/contracts';

export type Layer = 'above' | 'here' | 'below';
export type Step = 'seed' | Layer | 'wheel';
export type EntryKind = 'faction' | 'person' | 'place' | 'tension' | 'history' | 'theme' | 'item' | 'creature';

export interface Source {
  kind: string;
  id: string;
  name: string;
}

export interface Entry {
  id: string;
  kind: EntryKind;
  title: string;
  text: string;
  layer: Layer | null;
  spoke: string | null;
  /** desk (written here), assisted (accepted from Kyma), reroot (a new version of a library thing), play (sent back from a story). */
  origin: 'desk' | 'assisted' | 'reroot' | 'play';
  source: Source | null;
  pending: boolean;
  /** How it pulls away from the center; null when it doesn't. */
  diverges: string | null;
  /** For a pending entry: the accepted entry it would replace. */
  replaces?: string | null;
  /** The slot whose shelf it sits on, if the author put it there (D-276). */
  slot?: string | null;
}

export type SlotPlace = 'above' | 'here' | 'below' | 'wheel' | 'center';

/** A shape the world still wants filled. The frame ones come with every world; the world keeps only what the author changed about them and the slots they added. */
export interface Slot {
  id: string;
  label: string;
  place: SlotPlace;
  /** Library kinds that fit; empty means anything. */
  fits?: string[];
  note?: string;
  dismissed?: boolean;
}

/** A slot with the entries on its shelf. A shelf keeps holding after the first thing goes in. */
export interface SlotView extends Slot {
  custom: boolean;
  entries: string[];
}

export interface SpokeTie {
  how: 'generates' | 'overcomes';
  to: string;
}

export interface Spoke {
  id: string;
  name: string;
  nature: string;
  ties: SpokeTie[];
  /** Proposed by Kyma and not yet accepted. */
  pending?: boolean;
}

/** One load-bearing concept, derived when the world is sealed (W4). */
export interface Primitive {
  id: string;
  layer: 'tonal' | 'axis' | 'wheel';
  name: string;
  body: string;
  pending: boolean;
}

export interface World {
  id: string;
  name: string;
  center: string;
  provenance: Record<string, 'desk' | 'assisted'>;
  entries: Entry[];
  spokes: Spoke[];
  primitives: Primitive[];
  /** What the author changed about the frame slots, and slots they added. */
  slots: Slot[];
  /** The story this world was continued from. */
  from?: Source | null;
  step: Step;
  created_at: string;
  updated_at: string;
}

export interface VersionInfo {
  seq: number;
  hash: string;
  parent_hash: string | null;
  origin: 'desk' | 'assisted';
  note: string;
  created_at: string;
}

export interface WorldView {
  world: World;
  versions: VersionInfo[];
  slots: SlotView[];
}

export interface WorldSummary {
  id: string;
  name: string;
  center: string;
  entries: number;
  versions: number;
  updated_at: string;
}

export interface WorldAssistView {
  world: WorldView;
  turns: DraftTurn[];
}

/** A story played in a world: the version it reads. */
export interface Bound {
  world_id: string;
  name: string;
  version_seq: number;
  sealed: boolean;
  newer: boolean;
}

export const PRIMITIVE_LAYERS: { key: Primitive['layer']; label: string; sub: string }[] = [
  { key: 'tonal', label: 'Tonal', sub: 'what this world is at its center' },
  { key: 'axis', label: 'Axis', sub: 'what above, here and below mean here' },
  { key: 'wheel', label: 'Wheel', sub: 'the forces around the center' }
];

/** What "About" offers in Kyma's world conversation. */
export const ASSIST_LABELS: Record<string, string> = {
  center: 'Center (the seed)',
  above: 'Above',
  here: 'Here',
  below: 'Below',
  wheel: 'Wheel'
};

export const LAYERS: { key: Layer; label: string; sub: string }[] = [
  { key: 'above', label: 'Above', sub: 'sky, gods, what was lost' },
  { key: 'here', label: 'Here', sub: 'people, places, what they want' },
  { key: 'below', label: 'Below', sub: 'the dead, the deep, what is buried' }
];

export const ENTRY_KINDS: EntryKind[] = ['faction', 'person', 'place', 'tension', 'history', 'theme', 'item', 'creature'];

/** The interview, center first (D-205); the questions come from the April World Seed and its research. */
export const STEPS: { key: Step; label: string; ask: string; hint: string }[] = [
  {
    key: 'seed',
    label: 'Seed',
    ask: 'What is the one thing at the center of your world: the image, place, tension, or person that everything else exists because of?',
    hint: 'A temple built over a wound in the earth that won’t stop bleeding…'
  },
  {
    key: 'above',
    label: 'Above',
    ask: 'What powers, themes or cosmic forces govern this world from above? How do they bear on the center?',
    hint: 'One thing at a time. A first line ending in a colon becomes its title.'
  },
  {
    key: 'here',
    label: 'Here',
    ask: 'Who lives here now? What factions, places and daily realities define it, and what do they want?',
    hint: 'One thing at a time. A first line ending in a colon becomes its title.'
  },
  {
    key: 'below',
    label: 'Below',
    ask: 'What’s buried? What history, unresolved conflict or secret lies beneath, and what does the world try to forget?',
    hint: 'One thing at a time. A first line ending in a colon becomes its title.'
  },
  {
    key: 'wheel',
    label: 'Wheel',
    ask: 'What forces radiate out from the center? Name each spoke: a faction, a region, a way of life. Which one feeds another, and which holds another in check?',
    hint: 'One spoke at a time: “The Tide: the priests, the bells, the hours kept.”'
  }
];

/** What a layer's answer becomes by default. */
export const LAYER_KIND: Record<Layer, EntryKind> = { above: 'theme', here: 'faction', below: 'history' };

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject('Worlds are kept in the app’s library.');

export const listWorlds = () => (isTauri() ? invoke<WorldSummary[]>('world_list') : Promise.resolve([]));
export const newWorld = (name = '', center = '') => call<WorldView>('world_new', { name, center });
export const getWorld = (id: string) => call<WorldView>('world_get', { id });
export const saveWorld = (world: World) => call<WorldView>('world_save', { world });
export const deleteWorld = (id: string) => call<void>('world_delete', { id });
/** Cut a version if the accepted content changed since the last one. */
export const snapshotWorld = (id: string) => call<WorldView>('world_snapshot', { id });
export const resolveEntry = (id: string, entryId: string, accept: boolean) => call<WorldView>('world_resolve', { id, entryId, accept });
export const rerootInto = (id: string, kind: string, materialId: string) => call<WorldView>('world_reroot', { id, kind, materialId });
/** Drop a library thing onto a slot, or write a line there (D-276). */
export const fillSlot = (id: string, slotId: string, kind: string, materialId: string) => call<WorldView>('world_slot_fill', { id, slotId, kind, materialId });
export const writeInSlot = (id: string, slotId: string, title: string, text: string) => call<WorldView>('world_slot_write', { id, slotId, title, text });
export const exportWorld = (id: string, path: string) => call<void>('world_export', { id, path });

// A world as a folder of markdown notes (WORLD-MARKDOWN-EXPORT-AND-IMPORT).
export type VaultFields = { title: string; kind: string; layer: string | null; text: string; keys: string[]; secondary: string[]; selective: boolean; constant: boolean };
export type VaultChange = { key: string; kind: 'new' | 'changed' | 'conflict' | 'removed'; title: string; path: string; fields: string[]; file: VaultFields | null; kyma: VaultFields | null; take_file_default?: boolean };
export type VaultPlan = { diff: { changes: VaultChange[]; same: number; ignored: string[]; baseline: boolean }; skipped: string[] };
export type VaultApplied = { added: number; changed: number; removed: number; kept_kyma: number; version_seq: number | null };
export const exportVault = (id: string, dir: string) => call<{ dir: string; notes: number; foreign: number; version_seq: number }>('world_vault_export', { id, dir });
export const planVault = (id: string, dir: string) => call<VaultPlan>('world_vault_plan', { id, dir });
export const applyVault = (id: string, dir: string, accept: string[], takeFile: string[]) => call<VaultApplied>('world_vault_apply', { id, dir, accept, takeFile });
export const importVaultNew = (dir: string, split: boolean) => call<{ id: string; name: string; entries: number; skipped: string[] }>('world_vault_import_new', { dir, split });
export const vaultOwner = (id: string) => call<'kyma' | 'vault' | null>('world_vault_owner', { id });
export const setVaultOwner = (id: string, owner: 'kyma' | 'vault') => call<void>('world_vault_set_owner', { id, owner });

// Kyma's world conversation (W2, W3); centers are its suggestions, entries and spokes wait on the world.
export const worldAssist = (id: string, open = true) => call<WorldAssistView>('world_assist', { id, open });
export const worldAssistSend = (id: string, line: string, focus: string[] = []) => call<WorldAssistView>('world_assist_send', { id, line, focus });
export const worldAssistResolve = (id: string, proposalId: string, accept: boolean, value: unknown = null) =>
  call<WorldAssistView>('world_assist_resolve', { id, proposalId, accept, value });
export const importLorebook = (id: string, path: string) => call<WorldView>('world_import_lorebook', { id, path });
// The seal (W4).
export const deriveWorld = (id: string) => call<WorldView>('world_derive', { id });
export const sealWorld = (id: string) => call<WorldView>('world_seal', { id });
// Stories in a world (W5).
export const bindWorld = (sessionId: string, worldId: string | null) => call<Bound | null>('world_bind', { sessionId, worldId });
export const boundWorld = (sessionId: string) => (isTauri() ? invoke<Bound | null>('world_bound', { sessionId }) : Promise.resolve(null));
export const worldFromStory = (sessionId: string) => call<WorldView>('world_from_story', { sessionId });
export const sendCanon = (sessionId: string) => call<number>('world_send_canon', { sessionId });

/** "Title: the rest" → a title and its text; a long or colon-less answer is all text. */
export function splitAnswer(line: string): { title: string; text: string } {
  const t = line.trim();
  const m = t.match(/^([^:\n]{1,60}):\s*([\s\S]*)$/);
  if (m) return { title: m[1].trim(), text: m[2].trim() };
  const first = t.split('\n')[0];
  if (first.length <= 60 && t.includes('\n')) return { title: first.trim(), text: t.slice(first.length).trim() };
  return { title: '', text: t };
}

export const newId = () =>
  typeof globalThis.crypto?.randomUUID === 'function' ? crypto.randomUUID() : `${Date.now()}-${Math.random().toString(36).slice(2)}`;
