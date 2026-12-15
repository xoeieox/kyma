// The Images plugin's calls (Final VM Run slice 4). Shapes mirror
// src-tauri/src/commands/render.rs and plugins/render/refine.rs. The plugin
// reads what Kyma recorded and makes pictures; what it makes comes back only as
// input through the same gate as a player's file. A refusal arrives as
// `{ code, words }`: show the words, branch on the code.

import { invoke, isTauri } from '@tauri-apps/api/core';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject({ code: 'not-in-app', words: 'Pictures are made in the Kyma app, not a plain browser tab.' });

export interface Refusal {
  code: string;
  words: string;
}
/** A refusal as a sentence, whatever shape it arrived in. */
export const words = (e: unknown): string =>
  e && typeof e === 'object' && 'words' in e ? String((e as Refusal).words) : String(e);
export const codeOf = (e: unknown): string => (e && typeof e === 'object' && 'code' in e ? String((e as Refusal).code) : '');

export interface Look {
  age: number;
  noun: string;
  tail: string;
  expression: string;
  clothing: string;
  pose: string;
  details: string;
  environment: string;
  lighting: string;
  camera: string;
  style: string;
  avoid: string;
}
export interface Tile {
  sha256: string;
  seed: number;
  resolved_hash: string;
}
export interface Round {
  n: number;
  parent: number | null;
  look: Look;
  seeds: number[];
  /** What the person said that made this round. */
  feedback: string;
  /** What Kyma said back about it. */
  says: string;
  job_id: string | null;
  /** queued, running, done, refused, failed, or none. */
  state: string;
  refusal: Refusal | null;
  tiles: Tile[];
}
export interface Session {
  id: string;
  subject_key: string;
  name: string;
  /** open or accepted. */
  state: string;
  current: number;
  rounds: Round[];
  accepted_sha: string | null;
  gated_dropped: number;
}
export interface PortraitState {
  made: boolean;
  stale: boolean;
  session: string | null;
  backend: boolean;
}
export interface Slot {
  id: string;
  kind: 'stub' | 'comfyui';
  url: string;
  raisable: boolean;
  checkpoint: string;
}
export interface SlotView {
  slot: Slot | null;
  validation: { state: string; reason: string; at: string } | null;
  status: string;
  fresh: boolean;
  plugin: { id: string; name: string; version: string; about: string };
}

/** `card:<id>` or `draft:<id>`. */
export const portraitStart = (key: string, session?: string) => call<Session>('render_portrait_start', { key, session: session ?? null });
export const portraitGet = (sessionId: string) => call<Session>('render_portrait_get', { sessionId });
export const portraitLatest = (key: string) => call<string | null>('render_portrait_latest', { key });
export const portraitSay = (sessionId: string, text: string) => call<Session>('render_portrait_say', { sessionId, text });
export const portraitVary = (sessionId: string, sha: string) => call<Session>('render_portrait_vary', { sessionId, sha });
export const portraitBack = (sessionId: string, round: number) => call<Session>('render_portrait_back', { sessionId, round });
export const portraitAccept = (sessionId: string, round: number, sha: string, replace: boolean) =>
  call<Session>('render_portrait_accept', { sessionId, round, sha, replace });
export const portraitState = (key: string) => call<PortraitState>('render_portrait_state', { key });
export const artifactUrl = (sha: string) => call<string | null>('render_artifact_get', { sha });

export const slotGet = () => call<SlotView>('render_slot_get');
export const slotSave = (kind: string, url: string, raisable: boolean, checkpoint: string) => call<SlotView>('render_slot_save', { kind, url, raisable, checkpoint });
export const slotValidate = () => call<SlotView>('render_slot_validate');
export const slotAck = () => call<SlotView>('render_slot_ack');
export const slotRaise = () => call<void>('render_slot_raise');
