import type { CanonControl } from '$lib/kyma/chat';
import { readDraft, writeDraft } from './drafts';

// Reading prefs (the Aa menu) and skin. Defaults are the ones agreed in the
// chat-vertical handoff. Kept per viewer in localStorage; nothing here is
// game state.

export interface ReadingPrefs {
  textSize: 'smaller' | 'book' | 'larger';
  measure: 'narrow' | 'book' | 'wide';
  longReplies: 'short' | 'preview' | 'all';
  replyLength: 'brief' | 'measured' | 'long';
  skin: 'light' | 'dark';
  /** Colour quoted speech and *emotes* apart from narration (ST style). */
  voices: 'colour' | 'plain';
  /** Reply budget in tokens (Settings → Advanced); null uses the lane's .env value. */
  maxTokens: number | null;
  /** Settings shows its Advanced section. */
  advanced: boolean;
  /** Settings › Create: "Suggest my drafts on the front page" (off by default). */
  suggestDrafts: boolean;
  /** Settings › Group sessions: with nobody targeted or named, whoever the line
   *  stirs most answers ('room', scene engine P1), or whoever spoke last. */
  whoSpeaks: 'room' | 'last';
  /** Settings › Rolls: characters may stop at a risky attempt and ask Kyma to roll. */
  rolls: boolean;
  /** Settings › Canon: 'hybrid' records as we play and keeps it for this session;
   *  'strict' waits for you to accept what the characters establish; 'off' records nothing. */
  canon: 'hybrid' | 'strict' | 'off';
  /** Settings › Your turns: Kyma reads writing you didn't mark into said, done and thought. */
  readTurns: boolean;
  /** Settings › Your turns: the characters can sense your thoughts as subtext, or not at all. */
  thoughts: 'subtext' | 'hidden';
  /** Settings › Context. null keeps the default (shown in the field). */
  ctxLines: number | null;
  /** Tokens the prompt may use; the meter's line. Four characters each. */
  ctxTokens: number | null;
  /** Summarize lines that fall out of the characters' view. */
  compaction: boolean;
  /** Out-of-view lines waiting before a summary is written. */
  compactMin: number | null;
  /** Most lines one summary covers. */
  compactMax: number | null;
  /** Tokens of summaries the characters are told. */
  summaryTokens: number | null;
  /** Show the meter beside the model's name. */
  showMeter: boolean;
  /** Settings › Tester tools: Test what's new on Play, and ⚑ Report on lines. */
  tester: boolean;
  /** Where bug notes are written; null uses the app's own folder. */
  notesDir: string | null;
}

export const defaultReadingPrefs: ReadingPrefs = {
  textSize: 'smaller',
  measure: 'wide',
  longReplies: 'all',
  replyLength: 'measured',
  skin: 'light',
  voices: 'colour',
  maxTokens: null,
  advanced: false,
  suggestDrafts: false,
  whoSpeaks: 'room',
  rolls: true,
  canon: 'hybrid',
  readTurns: true,
  thoughts: 'subtext',
  ctxLines: null,
  ctxTokens: null,
  compaction: true,
  compactMin: null,
  compactMax: null,
  summaryTokens: null,
  showMeter: true,
  tester: false,
  notesDir: null
};

/** What each Context setting is when left blank (the engine's own defaults). */
export const CTX_DEFAULTS = { lines: 60, tokens: 24000, min: 6, max: 30, summary: 750 };

const KEY = 'kyma.prefs';

function loadPrefs(): ReadingPrefs {
  try {
    const raw = localStorage.getItem(KEY);
    if (raw) return { ...defaultReadingPrefs, ...JSON.parse(raw) };
  } catch {
    // Storage unavailable: defaults.
  }
  return { ...defaultReadingPrefs };
}

export const prefs = $state<ReadingPrefs>(loadPrefs());

/** Tester tools are on: the switch, or always while running from the repo
 *  (`pnpm tauri dev`), so a build under test never hides its own test pack. */
export const testerOn = () => prefs.tester || import.meta.env.DEV;

export function savePrefs() {
  try {
    localStorage.setItem(KEY, JSON.stringify(prefs));
  } catch {
    // Not persisted; still applied for this run.
  }
}

/** Set one pref and keep it. */
export function setPref<K extends keyof ReadingPrefs>(key: K, value: ReadingPrefs[K]) {
  prefs[key] = value;
  savePrefs();
}

/** What Kyma records from a session: ask = each fact waits for you, keep = kept
 *  for the session (default), quiet = kept with no count, sandbox = nothing recorded. */
export type RecordingMode = 'ask' | 'keep' | 'quiet' | 'sandbox';
/** The room behind the stage: auto follows the skin. */
export type BackstageTheme = 'auto' | 'wings' | 'blackout' | 'plum' | 'worklight';

/** Per-session choices from the session screen and its settings sheet. Kept per
 *  viewer, keyed by session id. */
export interface SessionPrefs {
  model: string | null;
  length: ReadingPrefs['replyLength'];
  recording: RecordingMode;
  backstage: BackstageTheme;
  /** Designer view: the Beats tab and test fires. */
  designer: boolean;
}

/** The recording mode the app's Settings › Canon implies: hybrid → keep, strict → ask, off → sandbox. */
function recordingFromCanon(canon: ReadingPrefs['canon']): RecordingMode {
  return canon === 'strict' ? 'ask' : canon === 'off' ? 'sandbox' : 'keep';
}

/** The engine's canon setting for a recording mode (TurnOptions.canon). */
export function canonControlOf(recording: RecordingMode): CanonControl {
  return recording === 'ask' ? 'strict' : recording === 'sandbox' ? 'off' : 'hybrid';
}

function sessionDefaults(): SessionPrefs {
  return {
    model: null,
    length: prefs.replyLength,
    recording: recordingFromCanon(prefs.canon),
    backstage: 'auto',
    designer: false
  };
}

export function loadSessionPrefs(id: string): SessionPrefs {
  try {
    const raw = localStorage.getItem(`kyma.session.${id}`);
    if (raw) return { ...sessionDefaults(), ...JSON.parse(raw) };
  } catch {
    // Storage unavailable: defaults.
  }
  return sessionDefaults();
}

export function saveSessionPrefs(id: string, p: SessionPrefs) {
  try {
    localStorage.setItem(`kyma.session.${id}`, JSON.stringify(p));
  } catch {
    // Not persisted.
  }
}

/** The unsent composer text for one session. Plain string, kept until it is
 *  sent or cleared; separate from the session prefs above. On disk with every
 *  other box's draft (`drafts.ts`). */
export function loadDraft(id: string): string {
  return readDraft(`composer:${id}`) ?? '';
}

/** Store the draft, or remove it when the composer is empty. */
export function saveDraft(id: string, text: string) {
  writeDraft(`composer:${id}`, text);
}
