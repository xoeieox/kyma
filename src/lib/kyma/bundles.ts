// Mods, packs and bundles (Final VM Run slice 2): the calls behind the Content screen.
// A mod is rules and their switches, compiled in; a pack is content for a mod, loaded
// from a folder; a bundle is mods, packs and settings shipped together. Formats and
// rules live in engine/bundles.rs; the app side is app/content.rs.

import { invoke, isTauri } from '@tauri-apps/api/core';
import type { PacksLoaded } from '$lib/kyma/body';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject(new Error('Content runs in the Kyma app, not a plain browser tab.'));

export interface ModRow {
  id: string;
  about: string;
  needs: string[];
  /** Setting ids of the table rules it declares. */
  rules: string[];
  packs: string[];
  bundles: string[];
}

export interface PackRef {
  name: string;
  version: string;
  off?: boolean;
}
export interface Asset {
  kind: 'character' | 'world' | string;
  file: string;
  name: string;
  center?: string;
  off?: boolean;
}
export interface Parent {
  name: string;
  version: string;
  hash: string;
}
export interface Manifest {
  name: string;
  version: string;
  description?: string;
  provenance: string;
  mods: string[];
  packs: PackRef[];
  settings: Record<string, string>;
  assets?: Asset[];
  parent?: Parent | null;
}
export interface Problem {
  /** `mod:combat`, `pack:wwn`, `setting:combat.wounds`, `asset:cards/a.json`. */
  part: string;
  kind: 'missing' | 'off' | 'held back' | 'broken' | 'note';
  why: string;
}
export interface Health {
  problems: Problem[];
  /** Installed packs the bundle uses that are switched off in this app. */
  needs_on: string[];
}
export interface BundleRow extends Manifest {
  hash: string;
  place: string;
  builtin: boolean;
  lineage: string;
  health: Health;
}
export interface Placement {
  kind: 'session' | 'world';
  id: string;
  name: string;
}
export interface AppliedRow {
  id: string;
  origin: Parent | null;
  manifest: Manifest;
  changed: boolean;
  health: Health;
  placed: Placement[];
  lineage: string;
}
export interface ContentView {
  dir: string;
  mods: ModRow[];
  packs: PacksLoaded;
  bundles: BundleRow[];
  broken: { place: string; why: string }[];
  applied: AppliedRow[];
}
export interface Applying {
  copy: string;
  name: string;
  health: Health;
  line: string;
}
export interface Saved {
  manifest: Manifest;
  folder: string;
  lineage: string;
}
export interface AssetsDone {
  characters: string[];
  worlds: string[];
  problems: string[];
}

export const contentGet = () => call<ContentView>('content_get');
/** Run a bundle in a session or a world. A broken part never blocks it. */
export const bundleApply = (kind: 'session' | 'world', targetId: string, which: string, discardEdits = false) =>
  call<Applying>('bundle_apply', { kind, targetId, which, discardEdits });
export const bundleRemove = (kind: 'session' | 'world', targetId: string, discardEdits = false) =>
  call<string>('bundle_remove', { kind, targetId, discardEdits });
export type PartOp = 'on' | 'off' | 'remove' | 'add' | 'swap';
export const bundleEdit = (copy: string, part: 'pack' | 'asset' | 'mod', name: string, op: PartOp, withName?: string, version?: string) =>
  call<AppliedRow>('bundle_edit', { copy, part, name, op, with: withName ?? null, version: version ?? null });
export const bundleSaveAs = (copy: string, name: string) => call<Saved>('bundle_save_as', { copy, name });
export const bundleExport = (which: string, dest: string) => call<string>('bundle_export', { which, dest });
export const bundleImport = (src: string) => call<Manifest>('bundle_import', { src });
export const bundleAssets = (copy: string) => call<AssetsDone>('bundle_assets', { copy });
