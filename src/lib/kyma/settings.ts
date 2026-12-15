// The settings registry's calls (engine/registry.rs, commands/settings.rs). Every
// setting is declared in the engine; the Settings page and the session menu draw
// from this list, and a value always comes with the level it came from.

import { invoke, isTauri } from '@tauri-apps/api/core';
import { prefs, setPref, type ReadingPrefs } from '$lib/kyma/prefs.svelte';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject(new Error('Settings run in the Kyma app, not a plain browser tab.'));

export type Level = 'app' | 'bundle' | 'world' | 'session';
export type Group = 'connect' | 'play' | 'content' | 'agents' | 'account' | 'advanced';

export interface Setting {
  id: string;
  label: string;
  help: string;
  group: Group;
  section: string;
  kind: 'bool' | 'choice' | 'int' | 'text';
  options: string[];
  lo: number | null;
  hi: number | null;
  scopes: Level[];
  /** `engine`: the engine keeps it. `client`: this window keeps it, per viewer. */
  store: 'engine' | 'client';
  gated: boolean;
  /** `generic`, or the name of the screen that draws it. */
  ui: string;
  default: string;
  value: string;
  /** `default`, `app`, `bundle:<id>`, `world:<id>`, `preset:<id>` or `session`. */
  source: string;
  /** The source in words where the id alone doesn't say it ("bundle Grounded duel"). */
  source_label: string;
  layers: { scope: Level; value: string }[];
}

export interface Path {
  sessionId?: string | null;
  worldId?: string | null;
  bundleId?: string | null;
}

export const GROUPS: { id: Group; label: string; blurb: string }[] = [
  { id: 'connect', label: 'Connect', blurb: 'Models and saved setups.' },
  { id: 'play', label: 'Play', blurb: 'How sessions read, who answers, rolls, canon and context.' },
  { id: 'content', label: 'Content', blurb: 'Mods, packs and bundles, and gated content.' },
  { id: 'agents', label: 'Agents & export', blurb: 'Linked agents and session digests.' },
  { id: 'account', label: 'Account', blurb: 'Your Seams identity and node.' },
  { id: 'advanced', label: 'Advanced & tester', blurb: 'Reply budget, drafts and test tools.' }
];

export const settingsGet = (p: Path = {}) =>
  call<Setting[]>('settings_get', { sessionId: p.sessionId ?? null, worldId: p.worldId ?? null, bundleId: p.bundleId ?? null });

/** Set (`value`) or clear (null) one setting at one level. */
export const settingsSet = (scope: Level, scopeId: string | null, id: string, value: string | null) =>
  call<Setting>('settings_set', { scope, scopeId, id, value });

export interface Profile {
  kyma_settings_profile: number;
  exported_at: string;
  app: Record<string, string>;
  bundles: Record<string, Record<string, string>>;
  worlds: Record<string, Record<string, string>>;
  client: Record<string, string>;
}
export interface Imported {
  applied: number;
  skipped: { scope: string; id: string; why: string }[];
  client: Record<string, string>;
}
export const settingsExport = (withWorlds: boolean) => call<Profile>('settings_export', { withWorlds });
export const settingsImport = (profile: Profile, dryRun: boolean) => call<Imported>('settings_import', { profile, dryRun });

export interface FirstRunStep {
  id: string;
  label: string;
  required: boolean;
  done: boolean;
  go: string;
}
export interface FirstRun {
  steps: FirstRunStep[];
  ready: boolean;
}
export const firstRunState = () => call<FirstRun>('first_run_state');

/** The prefs key a per-viewer registry id lives under in this window. */
export const CLIENT_KEYS: Record<string, keyof ReadingPrefs> = {
  'reading.text_size': 'textSize',
  'reading.measure': 'measure',
  'reading.long_replies': 'longReplies',
  'reading.reply_length': 'replyLength',
  'reading.skin': 'skin',
  'reading.voices': 'voices',
  'ctx.show_meter': 'showMeter',
  'create.suggest_drafts': 'suggestDrafts',
  'tester.on': 'tester',
  'tester.notes_dir': 'notesDir',
  'advanced.max_tokens': 'maxTokens'
};

const asText = (v: unknown): string => (v === null || v === undefined ? '' : typeof v === 'boolean' ? (v ? 'on' : 'off') : String(v));

/** A per-viewer setting as this window holds it. */
export function clientValue(s: Setting): string {
  const k = CLIENT_KEYS[s.id];
  if (!k) return s.default;
  const v = asText(prefs[k]);
  return v === '' ? s.default : v;
}

export function setClient(s: Setting, value: string | null) {
  const k = CLIENT_KEYS[s.id];
  if (!k) return;
  let v: unknown = value;
  if (s.kind === 'bool') v = value === 'on';
  else if (s.kind === 'int') v = value === null || value === '' ? null : Number(value);
  else if (s.kind === 'text') v = value === null || value === '' ? null : value;
  setPref(k, v as never);
}

/** Apply per-viewer entries from an imported profile. */
export function applyClient(entries: Record<string, string>, settings: Setting[]) {
  for (const [id, v] of Object.entries(entries)) {
    const s = settings.find((x) => x.id === id);
    if (s) setClient(s, v);
  }
}

/** The per-viewer entries for a profile: only those that differ from the default. */
export function clientEntries(settings: Setting[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (const s of settings) {
    if (s.store !== 'client' || s.ui !== 'generic' && !CLIENT_KEYS[s.id]) continue;
    const v = clientValue(s);
    if (v !== s.default && v !== '') out[s.id] = v;
  }
  return out;
}

/** "from the world", "your pick for this session" ... the words the screen shows for a source. */
export function sourceWords(source: string, worldName?: string | null, label?: string | null): string {
  if (source === 'default') return 'default';
  if (source === 'app') return 'your default';
  if (source === 'session') return 'your pick for this session';
  if (source.startsWith('preset:')) return `preset ${source.slice(7).replace(/-/g, ' ')}`;
  if (source.startsWith('world:')) return worldName ? `the world ${worldName}` : 'the world';
  if (source.startsWith('bundle:')) return label || 'a bundle';
  return source;
}

// What the session page reads at the start of each turn: the resolved values for the
// session, as the options the engine takes.
export interface PlayOptions {
  who: 'room' | 'last';
  rolls: boolean;
  thoughts: 'subtext' | 'hidden';
  readTurns: boolean;
  canon: 'hybrid' | 'strict' | 'off';
  ctxLines: number | null;
  ctxTokens: number | null;
  compaction: boolean;
  compactMin: number | null;
  compactMax: number | null;
  summaryTokens: number | null;
  /** Settings › Advanced › Speed (slice 6). */
  speedReading: 'after' | 'inline';
  speedOverlap: boolean;
  speedLean: boolean;
  speedLoreChars: number | null;
}

export function playOptions(list: Setting[]): PlayOptions {
  const get = (id: string) => list.find((s) => s.id === id)?.value ?? '';
  const num = (id: string) => {
    const v = get(id);
    return v === '' ? null : Number(v);
  };
  return {
    who: get('play.who_speaks') === 'last' ? 'last' : 'room',
    rolls: get('play.rolls') !== 'off',
    thoughts: get('play.thoughts') === 'hidden' ? 'hidden' : 'subtext',
    readTurns: get('play.read_turns') !== 'off',
    canon: (['strict', 'off'].includes(get('play.canon')) ? get('play.canon') : 'hybrid') as PlayOptions['canon'],
    ctxLines: num('ctx.lines'),
    ctxTokens: num('ctx.tokens'),
    compaction: get('ctx.compaction') !== 'off',
    compactMin: num('ctx.compact_min'),
    compactMax: num('ctx.compact_max'),
    summaryTokens: num('ctx.summary_tokens'),
    speedReading: get('speed.reply_reading') === 'inline' ? 'inline' : 'after',
    speedOverlap: get('speed.overlap') !== 'off',
    speedLean: get('speed.lean') !== 'off',
    speedLoreChars: num('speed.lore_chars')
  };
}
