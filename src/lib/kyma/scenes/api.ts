// Scenes (Scene engine S3): shapes of src-tauri/src/scenes.rs and typed
// wrappers over src-tauri/src/commands/scenes.rs. Scenes live in library.db,
// so outside Tauri (plain `pnpm dev`) there are none.

import { invoke, isTauri } from '@tauri-apps/api/core';
import type { CastMatrix, MemberRef } from '../cast/contracts';
import type { SessionView } from '../chat';

export type RoleKind = 'pc' | 'npc' | 'hand-of-fate' | 'gm';
export type Shape = 'acute' | 'building' | 'slow-burn' | 'cyclical';

export interface Role {
  name: string;
  kind: RoleKind;
  note: string;
  /** GM-tier: never emitted. */
  knows: string;
  wants: string[];
  bound: MemberRef | null;
}

export interface Trigger {
  kind: 'turn' | 'band' | '';
  turn: number | null;
  track: string | null;
  band: 'high' | 'low' | 'empty' | null;
}

export interface Beat {
  name: string;
  text: string;
  trigger: Trigger;
  changes: { track: string; delta: number }[];
  repeatable: boolean;
}

export interface Track {
  id: string;
  name: string;
  note: string;
  start: number;
  min: number;
  max: number;
  high_above: number | null;
  low_below: number | null;
  empty_below: number | null;
  drift: number;
}

export interface Scene {
  id: string;
  title: string;
  logline: string;
  roles: Role[];
  context: { place: string; time: string; mood: string; setting: string; tags: string[] };
  tension: { stakes: string; situations: string[]; unlisted: string[]; secret: string };
  charge: { intent: string; targets: { between: string[]; want: string }[] };
  opener: { text: string; alternates: string[] };
  beats: Beat[];
  tracks: Track[];
  clock: { turns: number | null; shape: Shape | null };
  ends: string[];
  origin: 'authored' | 'imported' | 'greeting' | 'derived';
  source: string;
  created_at: string;
  updated_at: string;
}

export interface SceneSummary {
  id: string;
  title: string;
  logline: string;
  roles: number;
  origin: Scene['origin'];
  updated_at: string;
}

export interface ClockShape {
  shape: Shape;
  from: 'author' | 'situation' | 'none';
  situation: string | null;
  intensity: string;
  curve: number[];
}

export interface SceneView {
  scene: Scene;
  clock: ClockShape;
  charge: CastMatrix | null;
  role_of: [string, string][];
}

export interface SituationInfo {
  id: string;
  name: string;
  category: string;
  essence: string;
  intensity: string;
  escalation_pattern: Shape;
}

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject('Scenes are kept in the app’s library.');

export const listScenes = () => (isTauri() ? invoke<SceneSummary[]>('scene_list') : Promise.resolve([]));
export const newScene = (title: string) => call<SceneView>('scene_new', { title });
export const getScene = (id: string) => call<SceneView>('scene_get', { id });
export const saveScene = (scene: Scene) => call<SceneView>('scene_save', { scene });
export const deleteScene = (id: string) => call<void>('scene_delete', { id });
export const importScenario = (path: string) => call<SceneView>('scene_import', { path });
/** Scenes with Kyma: the conversation on a scene, and its suggestions. */
export interface SceneAssistView {
  scene: SceneView;
  turns: import('../create/contracts').DraftTurn[];
}
export const sceneAssist = (sceneId: string, open = true) => call<SceneAssistView>('scene_assist', { sceneId, open });
export const sceneAssistSend = (sceneId: string, line: string, focus: string[] = []) =>
  call<SceneAssistView>('scene_assist_send', { sceneId, line, focus });
export const sceneAssistResolve = (sceneId: string, proposalId: string, accept: boolean, value: unknown = null) =>
  call<SceneAssistView>('scene_assist_resolve', { sceneId, proposalId, accept, value });
export const SCENE_ASSIST_LABELS: Record<string, string> = {
  title: 'Title',
  logline: 'Logline',
  'context.place': 'Place',
  'context.time': 'Time',
  'context.mood': 'Mood',
  'context.setting': 'The room',
  'tension.stakes': 'Stakes',
  'tension.situations': 'Situations',
  'tension.secret': 'Secret (GM only)',
  'charge.intent': 'Charge',
  'opener.text': 'Opener',
  'opener.alternates': 'Other openers',
  ends: 'Endings',
  roles: 'Role',
  beats: 'Beat',
  tracks: 'Track'
};

export const situations = () => (isTauri() ? invoke<SituationInfo[]>('scene_situations') : Promise.resolve([]));
/** Start a chat session from this scene: its library seats are the cast. */
export const playScene = (id: string, userName: string) => call<SessionView>('scene_play', { id, userName });
export interface TrackNow {
  id: string;
  name: string;
  value: number;
  min: number;
  max: number;
  band: 'high' | 'low' | 'empty' | null;
}

/** A scene in play, as it stands. */
export interface SceneNow {
  scene_id: string;
  title: string;
  logline: string;
  place: string;
  time: string;
  mood: string;
  /** Characters' replies so far. */
  turn: number;
  turns: number;
  pressure: number;
  /** How hard the situations press, in words. */
  pressing: string;
  situations: string[];
  tracks: TrackNow[];
}

export const sessionNow = (sessionId: string) => call<SceneNow | null>('scene_session_now', { sessionId });
/** The clock this scene would have, for previewing edits before a save. */
export const previewClock = (scene: Scene) => call<ClockShape>('scene_clock', { scene });

export const blankRole = (): Role => ({ name: '', kind: 'npc', note: '', knows: '', wants: [], bound: null });
export const blankBeat = (): Beat => ({
  name: '',
  text: '',
  trigger: { kind: 'turn', turn: null, track: null, band: null },
  changes: [],
  repeatable: false
});
export const blankTrack = (): Track => ({
  id: '',
  name: '',
  note: '',
  start: 50,
  min: 0,
  max: 100,
  high_above: null,
  low_below: null,
  empty_below: null,
  drift: 0
});
