// Unsent text from every box the person types into: the composer, Ask Kyma,
// Create fields, notes, wishes. Kept on disk (src-tauri `app/drafts.rs`,
// drafts.json in the app-data folder) so a crash or a quit does not lose it,
// and in memory so a box put back on screen reads it at once.
//
// Use the `draft` action on a box:
//   <textarea bind:value={text} use:draft={{ key: `ask:${id}`, value: text }}>
// A box that edits a saved value passes it as `base`: the draft is only kept
// while it differs from that, and only put back while the box still starts
// from it. Sending or saving needs nothing extra: the box going back to empty
// (or to its saved value) removes the draft.
//
// Outside Tauri (plain `pnpm dev`) drafts live in localStorage instead.

import { getContext, setContext } from 'svelte';
import { invoke, isTauri } from '@tauri-apps/api/core';

interface Stored {
  text: string;
  base: string;
}

/** One change on its way to disk: `text: null` removes the draft. */
interface Change {
  key: string;
  text: string | null;
  base: string;
}

const cache = new Map<string, Stored>();
const pending = new Map<string, Change>();
let timer: ReturnType<typeof setTimeout> | undefined;
let ready: Promise<void> | null = null;

/** Disk writes wait this long after the last keystroke. */
const WRITE_MS = 400;
/** Browser-only store (no Tauri). */
const LS_KEY = 'kyma.drafts';
/** The composer's drafts before this store: `kyma.draft.<session id>`. */
const LEGACY_PREFIX = 'kyma.draft.';

/** Load every draft once, before the first screen (root `+layout.ts`). */
export function initDrafts(): Promise<void> {
  ready ??= load();
  return ready;
}

async function load() {
  try {
    const all = isTauri()
      ? await invoke<Record<string, Stored>>('drafts_all')
      : (JSON.parse(localStorage.getItem(LS_KEY) ?? '{}') as Record<string, Stored>);
    for (const [k, d] of Object.entries(all)) cache.set(k, { text: d.text, base: d.base ?? '' });
  } catch (e) {
    console.warn('[drafts] not loaded', e);
  }
  // Composer drafts from before: move them over once.
  try {
    for (const k of Object.keys(localStorage)) {
      if (!k.startsWith(LEGACY_PREFIX)) continue;
      const key = `composer:${k.slice(LEGACY_PREFIX.length)}`;
      const text = localStorage.getItem(k) ?? '';
      if (text && !cache.has(key)) writeDraft(key, text);
      localStorage.removeItem(k);
    }
  } catch {
    // Storage unavailable: nothing to move.
  }
}

/** The draft for `key`, or null when there is none or it was typed over a
 *  different saved value than `base`. */
export function readDraft(key: string, base = ''): string | null {
  const d = cache.get(key);
  return d && d.base === base ? d.text : null;
}

/** Keep `text` as the draft for `key`; empty, or equal to `base`, removes it. */
export function writeDraft(key: string, text: string, base = '') {
  const keep = text !== '' && text !== base;
  if (keep) cache.set(key, { text, base });
  else if (!cache.has(key) && !pending.has(key)) return;
  else cache.delete(key);
  pending.set(key, { key, text: keep ? text : null, base });
  clearTimeout(timer);
  timer = setTimeout(flushDrafts, WRITE_MS);
}

export function clearDraft(key: string) {
  writeDraft(key, '');
}

/** Write what is waiting now (also run when the window hides or closes). */
export async function flushDrafts() {
  clearTimeout(timer);
  if (!pending.size) return;
  const changes = [...pending.values()];
  pending.clear();
  try {
    if (isTauri()) {
      await invoke('drafts_put', { changes });
    } else {
      localStorage.setItem(LS_KEY, JSON.stringify(Object.fromEntries(cache)));
    }
  } catch (e) {
    // Put them back for the next write unless newer text has replaced them.
    for (const c of changes) if (!pending.has(c.key)) pending.set(c.key, c);
    console.warn('[drafts] not written', e);
  }
}

if (typeof window !== 'undefined') {
  window.addEventListener('pagehide', () => void flushDrafts());
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'hidden') void flushDrafts();
  });
}

export interface DraftParams {
  /** Where the draft is kept; null turns autosave off for now. */
  key: string | null;
  /** The text the box holds (its bound value). */
  value: string;
  /** The saved value the box starts from; '' for a new-entry box. */
  base?: string;
}

/** Svelte action: put a kept draft back into the box, and keep what is typed.
 *  Writes start only once the person types (or a draft is put back), so a box
 *  still loading its saved value never wipes a draft. */
export function draft(node: HTMLInputElement | HTMLTextAreaElement, params: DraftParams) {
  let p = params;
  let touched = false;

  /** Put the kept draft back, through an input event so `bind:value` and
   *  `oninput` handlers see it. True when it did. */
  function restore(): boolean {
    if (touched || !p.key) return false;
    const text = readDraft(p.key, p.base ?? '');
    if (text === null || text === p.value) return false;
    touched = true;
    node.value = text;
    node.dispatchEvent(new Event('input', { bubbles: true }));
    return true;
  }

  const onInput = () => {
    touched = true;
  };
  node.addEventListener('input', onInput);
  restore();

  return {
    update(next: DraftParams) {
      if (next.key !== p.key) touched = false;
      p = next;
      // A saved value that arrives late can make a kept draft fit now.
      if (restore()) return;
      if (touched && p.key) writeDraft(p.key, p.value ?? '', p.base ?? '');
    },
    destroy() {
      node.removeEventListener('input', onInput);
    }
  };
}

const SCOPE = Symbol('draft scope');

/** A Create page names what it is making (`scene:<id>`), so the fields on it
 *  (InPlace) keep their drafts per thing without each one passing a key. */
export function setDraftScope(scope: () => string | null) {
  setContext(SCOPE, scope);
}

export function getDraftScope(): (() => string | null) | undefined {
  return getContext(SCOPE);
}
