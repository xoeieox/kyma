// Items and settings (D-059): shapes of src-tauri/src/things.rs and typed
// wrappers over the thing_* commands in src-tauri/src/commands/create.rs.
// They live in library.db, so outside Tauri (plain `pnpm dev`) there are none.

import { invoke, isTauri } from '@tauri-apps/api/core';
import type { DraftTurn } from '../create/contracts';

export type ThingKind = 'item' | 'setting';

export interface FieldDef {
  key: string;
  label: string;
  hint: string;
  list: boolean;
  gm_only: boolean;
}

export interface Thing {
  id: string;
  kind: ThingKind;
  /** Field key → text, or a list of strings for list fields (tags). */
  fields: Record<string, string | string[]>;
  /** Field key → who last wrote it: desk (by hand) or assisted (from Kyma). */
  provenance: Record<string, 'desk' | 'assisted'>;
  /** open until the author saves it, then saved. */
  status?: 'open' | 'saved';
  created_at: string;
  updated_at: string;
}

export interface VersionInfo {
  seq: number;
  hash: string;
  parent_hash: string | null;
  origin: 'desk' | 'assisted';
  created_at: string;
}

export interface ThingView {
  thing: Thing;
  fields: FieldDef[];
  versions: VersionInfo[];
}

export interface ThingSummary {
  id: string;
  kind: ThingKind;
  name: string;
  blurb: string;
  status: 'open' | 'saved';
  versions: number;
  updated_at: string;
}

export interface ThingAssistView {
  thing: ThingView;
  turns: DraftTurn[];
}

export const NOUN: Record<ThingKind, { one: string; many: string; empty: string }> = {
  item: { one: 'item', many: 'Items', empty: 'Untitled item' },
  setting: { one: 'setting', many: 'Settings', empty: 'Untitled place' }
};

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject('Items and settings are kept in the app’s library.');

export const listThings = (kind: ThingKind) => (isTauri() ? invoke<ThingSummary[]>('thing_list', { kind }) : Promise.resolve([]));
export const newThing = (kind: ThingKind, name = '') => call<ThingView>('thing_new', { kind, name });
export const getThing = (id: string) => call<ThingView>('thing_get', { id });
export const saveThing = (thing: Thing) => call<ThingView>('thing_save', { thing });
export const deleteThing = (id: string) => call<void>('thing_delete', { id });
/** Cut a version if it changed since the last one. */
export const snapshotThing = (id: string) => call<ThingView>('thing_snapshot', { id });
/** Write these as SillyTavern world info (one lorebook entry each). */
export const exportThings = (ids: string[], path: string) => call<void>('thing_export', { ids, path });

export const thingAssist = (id: string, open = true) => call<ThingAssistView>('thing_assist', { id, open });
export const thingAssistSend = (id: string, line: string, focus: string[] = []) => call<ThingAssistView>('thing_assist_send', { id, line, focus });
export const thingAssistResolve = (id: string, proposalId: string, accept: boolean, value: unknown = null) =>
  call<ThingAssistView>('thing_assist_resolve', { id, proposalId, accept, value });
