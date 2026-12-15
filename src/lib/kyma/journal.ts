// The Journal and sittings: typed wrappers over the Rust `journal_*` and
// `sitting_*` commands (src-tauri/src/commands/journal.rs). Every write returns
// the whole view, so the UI replaces its state from the reply.
// The Journal is yours: it is never sent to the model.

import { invoke, isTauri } from '@tauri-apps/api/core';

export type JournalMark = 'clue' | 'liked';
export type ClueStatus = 'open' | 'answered';
/** Where a kept phrase went in Create. */
export type UseAs = 'voice-example' | 'seed' | 'scene-note';

/** An offset inside one line's rendered text. */
export interface JournalRange {
  message_id: string;
  start: number;
  end: number;
}

export interface JournalUse {
  as: UseAs;
  target_id: string;
  at: string;
}

/** A phrase kept from a highlight, or a whole line. `turns` is omitted for hidden lines. */
export interface JournalEntry {
  id: string;
  sitting: number;
  message_ids: string[];
  turns?: number[];
  speaker: string;
  quote: string;
  ranges: JournalRange[];
  mark: JournalMark;
  clue_status: ClueStatus | null;
  answered_by: string | null;
  used_in: JournalUse[];
  created_at: string;
}

/** A note links to a session (sitting) and, optionally, to lines. */
export interface NoteLink {
  sitting: number;
  message_ids?: string[];
}

export interface JournalNote {
  id: string;
  session_id: string | null;
  story_title: string;
  text: string;
  quote: string | null;
  link: NoteLink | null;
  created_at: string;
}

export interface SittingSummary {
  n: number;
  /** Kept phrases in this session. */
  entries: number;
  /** Notes linked to this session. */
  notes_linked: number;
}

export interface JournalView {
  story_title: string;
  /** The session the story is in now. */
  sitting: number;
  sittings: SittingSummary[];
  /** Every kept phrase in this story, all sessions. */
  entries: JournalEntry[];
  /** This story's notes. */
  notes: JournalNote[];
  /** Notes across every story. */
  all_notes: number;
}

export interface Sitting {
  n: number;
  ended: boolean;
}

/** What Create's "My journals" source sees. */
export interface JournalRef {
  id: string;
  kind: 'liked' | 'clue' | 'note';
  text: string;
  story_name: string;
  speaker: string | null;
  source: { session_id: string; sitting: number; turns: number[] } | null;
}

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri()
    ? invoke<T>(cmd, args)
    : Promise.reject(new Error('Sessions run in the Kyma app, not a plain browser tab.'));

// ── sittings (sessions within the story) ────────────────────────────────

export const sittingGet = (sessionId: string) => call<Sitting>('sitting_get', { sessionId });
/** End the current session. */
export const sittingEnd = (sessionId: string) => call<Sitting>('sitting_end', { sessionId });
/** Undo an end. */
export const sittingReopen = (sessionId: string) => call<Sitting>('sitting_reopen', { sessionId });
/** Start the next session, from the current end of the log. */
export const sittingNext = (sessionId: string) => call<Sitting>('sitting_next', { sessionId });

// ── journal ─────────────────────────────────────────────────────────────

export const journalGet = (sessionId: string) => call<JournalView>('journal_get', { sessionId });

/** Keep words or a whole line. Clues start open; the sitting is that of the first message. */
export const journalKeep = (
  sessionId: string,
  messageIds: string[],
  speaker: string,
  quote: string,
  ranges: JournalRange[],
  mark: JournalMark
) => call<JournalView>('journal_keep', { sessionId, messageIds, speaker, quote, ranges, mark });

export const journalSetClue = (sessionId: string, id: string, status: ClueStatus) =>
  call<JournalView>('journal_set_clue', { sessionId, id, status });

export const journalRemove = (sessionId: string, id: string) => call<JournalView>('journal_remove', { sessionId, id });

/** Write a note. `quote` and `link` are optional; a null link leaves the note unlinked. */
export const journalNote = (sessionId: string, text: string, quote: string | null, link: NoteLink | null) =>
  call<JournalView>('journal_note', { sessionId, text, quote, link });

export const journalNoteRemove = (sessionId: string, id: string) =>
  call<JournalView>('journal_note_remove', { sessionId, id });

/** Every story's notes, newest first. */
export const journalAllNotes = () => call<JournalNote[]>('journal_all_notes');

/** Record that a kept phrase went into Create. Tauri passes the Rust `as_` argument as `as`. */
export const journalUse = (sessionId: string, id: string, as: UseAs, targetId: string) =>
  call<JournalView>('journal_use', { sessionId, id, as, targetId });

/** Kept phrases and notes for Create's "My journals" column. */
export const journalRefs = () => call<JournalRef[]>('journal_refs');
