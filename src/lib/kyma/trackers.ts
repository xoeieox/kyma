// The trackers mod's calls (Final VM Run slice 3). Shapes mirror
// src-tauri/src/commands/trackers.rs and mods/trackers/view.rs. A tracker is a
// number the story leans on (a treasury, how two people stand, hunger); a pack
// declares which exist, and every change goes through the same gate as a
// character's claim: a refusal comes back in words, never silently.

import { invoke, isTauri } from '@tauri-apps/api/core';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject(new Error('Trackers run in the Kyma app, not a plain browser tab.'));

export type Shape = 'number' | 'stock' | 'steps';
export type Owner = 'character' | 'pair' | 'faction' | 'place' | 'world' | 'party';
export type Shown = 'player' | 'gm' | 'hidden';

export interface HistoryLine {
  n: number;
  turn: number;
  kind: 'move' | 'caused' | 'cross' | 'refused';
  by: string;
  text: string;
  why: string;
}

export interface TrackerRow {
  id: string;
  label: string;
  /** The owner's key; empty for a world or party tracker. */
  owner: string;
  /** The owner as written ("Mara & Bram"); empty for a world or party tracker. */
  who: string;
  shape: Shape;
  value: number;
  /** The value in words: "35 of 100", "120 loads", "wary". */
  show: string;
  band: string | null;
  lo: number;
  hi: number | null;
  steps: string[];
  unit: string;
  shown: Shown;
  meaning: string;
  /** The player may move it by a click (the gate still checks). */
  player_may: boolean;
  history: HistoryLine[];
}

export interface TrackerType {
  id: string;
  label: string;
  shape: Shape;
  owner: Owner;
  shown: Shown;
  meaning: string;
  in_play: boolean;
  thresholds: number;
  steps: string[];
  unit: string;
  lo: number;
  hi: number | null;
  start: string;
}

export interface TrackersView {
  on: boolean;
  /** Every tracker in play (the GM's view). The player's strip is the rows shown to the player. */
  rows: TrackerRow[];
  types: TrackerType[];
  warnings: string[];
}

export interface MoveResult {
  view: TrackersView;
  refusal: { reason: string; say: string } | null;
}

export const trackersView = (sessionId: string) => call<TrackersView>('trackers_view', { sessionId });
/** A change as a claim line ("Iselin: raise(taxes, 10, why=...)"); `force` is the seat's table authority. */
export const trackerMove = (sessionId: string, claim: string, force = false) => call<MoveResult>('tracker_move', { sessionId, claim, force });
/** Which tracker types this session keeps: ids separated by commas, or "all", or "" for none. */
export const trackersUse = (sessionId: string, ids: string) => call<TrackersView>('trackers_use', { sessionId, ids });
/** Save a tracker type the person defined, as JSON, to their own tracker pack. */
export const trackerTypeSave = (type: object) => call<TrackerType[]>('tracker_type_save', { typeJson: JSON.stringify(type) });
export const trackerTypeRemove = (id: string) => call<TrackerType[]>('tracker_type_remove', { id });

/** The strip: what the player sees in the fixed spot. */
export const strip = (v: TrackersView) => v.rows.filter((r) => r.shown === 'player');

/** A row's name with its owner: "Hunger (Mara)". */
export const rowName = (r: TrackerRow) => (r.who ? `${r.label} (${r.who})` : r.label);

/** How far along a number or steps tracker is, 0 to 1; a stock with no ceiling has no bar. */
export function fill(r: TrackerRow): number | null {
  if (r.hi === null) return null;
  const span = r.hi - r.lo;
  return span <= 0 ? null : Math.max(0, Math.min(1, (r.value - r.lo) / span));
}

/** The claim a click makes: up or down by one step, or by `by` for a number or stock. */
export function nudge(actor: string, r: TrackerRow, dir: 1 | -1, by: number): string {
  const spec = r.who ? `${r.id}@${r.who.replace(/ & /g, '+')}` : r.id;
  const verb = dir > 0 ? 'raise' : 'lower';
  const amount = r.shape === 'steps' ? 1 : by;
  return `${actor || 'Player'}: ${verb}(${spec}, ${amount})`;
}
