// Lore in play (L1, L2, K1) and the books behind it (B1): typed wrappers over the Rust `lore_*` commands
// (src-tauri/src/commands/lore.rs). The engine pulls lorebook entries for the
// character about to speak; nothing here sends lore to a model.

import { invoke, isTauri } from '@tauri-apps/api/core';

export type LoreKind = 'lore' | 'place' | 'npc' | 'voice' | 'instruction';
export const LORE_KINDS: LoreKind[] = ['lore', 'place', 'npc', 'voice', 'instruction'];
export const KIND_WORDS: Record<LoreKind, string> = {
  lore: 'Lore',
  place: 'Place',
  npc: 'Someone else',
  voice: 'How they speak',
  instruction: 'Instruction to the model'
};

export interface LoreEntry {
  uid: string;
  source: string;
  source_name: string;
  title: string;
  keys: string[];
  secondary: string[];
  selective: boolean;
  constant: boolean;
  enabled: boolean;
  order: number;
  text: string;
  kind: LoreKind;
  /** `everyone`, `self`, `gm`, or group words. */
  known_to: string[];
  held: boolean;
  /** `cpu` (Kyma's quick read), `proposed` (Kyma's sort waits) or `accepted`. */
  sorted: 'cpu' | 'proposed' | 'accepted';
  why: string;
  /** What it is about (B1d): it comes into play when they're present. */
  about: About[];
}

/** An asset an entry is about. A character is named as they are now. */
export interface About {
  kind: string;
  id: string;
  name: string;
}

export interface Fired {
  uid: string;
  source: string;
  source_name: string;
  title: string;
  why: string;
}

export interface Pull {
  after_seq: number;
  speaker_id: string;
  fired: Fired[];
}

export interface KnownLine {
  text: string;
  how: string;
}

/** Something the chat log can mark, with what the player's character knows of it. */
export interface Known {
  terms: string[];
  title: string;
  lines: KnownLine[];
}

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject(new Error('Lorebooks are read in the Kyma app, not a plain browser tab.'));

/** Who owns a book (D-258): a character version or a world. A story's book is its canon. */
export interface Owner {
  kind: 'character' | 'world';
  id: string;
}

/** One entry as the Lore tab writes it into a character's book. */
export interface EntryEdit {
  title: string;
  keys: string[];
  text: string;
  constant: boolean;
}

/** A character's book after an edit, and the version that now holds it (D-266). */
export interface Edited {
  card_id: string;
  entries: LoreEntry[];
}

const own = (o: Owner) => ({ ownerKind: o.kind, ownerId: o.id });
export const loreBook = (o: Owner) => call<LoreEntry[]>('lore_book', own(o));
export const loreSet = (o: Owner, uid: string, kind: LoreKind, knownTo: string[], held: boolean) =>
  call<LoreEntry[]>('lore_set', { ...own(o), uid, kind, knownTo, held });
export const loreAccept = (o: Owner, uid: string | null) => call<LoreEntry[]>('lore_accept', { ...own(o), uid });
export const loreDismiss = (o: Owner, uid: string) => call<LoreEntry[]>('lore_dismiss', { ...own(o), uid });
export const loreAskSort = (o: Owner) => call<LoreEntry[]>('lore_ask_sort', own(o));
/** Add (`uid` null), change, or remove (`entry` null) an entry of a character's book. */
export const loreEditEntry = (cardId: string, uid: string | null, entry: EntryEdit | null) =>
  call<Edited>('lore_edit_entry', { cardId, uid, entry });
export const lorePulls = (sessionId: string) => call<Pull[]>('lore_pulls', { sessionId });
export const loreKnown = (sessionId: string) => call<Known[]>('lore_known', { sessionId });

/** Who knows an entry, in words. */
export function knownWords(known: string[]): string {
  if (!known.length || known.includes('everyone')) return 'Everyone';
  if (known.includes('gm')) return 'Nobody in the story (GM only)';
  return known.map((k) => (k === 'self' ? 'only the character' : k)).join(', ');
}

// ── A lorebook file in and out (B1c, D-258) ──

export interface BookDiff {
  book: string;
  new: string[];
  changed: string[];
  removed: string[];
  same: number;
}

export interface BookPreview {
  name: string;
  entries: number;
  titles: string[];
  /** The one library character every entry names: the book can join theirs. */
  about: { id: string; name: string } | null;
  /** Worlds already holding entries from a book of this name. */
  worlds: { id: string; name: string; diff: BookDiff }[];
}

export interface BookLanded {
  kind: 'world' | 'character';
  id: string;
}

export const previewBook = (path: string) => call<BookPreview>('lorebook_preview', { path });
/** `world`: a draft world; `character`: into that character's book; `update`: a newer copy into that world. */
export const importBook = (path: string, into: 'world' | 'character' | 'update', target: string | null) =>
  call<BookLanded>('lorebook_import', { path, into, target });
/** Write a story's accepted canon out as a SillyTavern chat lorebook; returns the entry count. */
export const exportStoryBook = (sessionId: string, path: string) => call<number>('lorebook_export_story', { sessionId, path });
/** Write a session digest (R2): `full`, or `witnessed` from one cast member's view. Returns its sha256. */
export const exportDigest = (sessionId: string, kind: 'full' | 'witnessed', witness: string | null, includeGated: boolean, path: string) =>
  call<string>('session_digest_export', { sessionId, kind, witness, includeGated, path });
/** The same digest as a read-only markdown note for a notes folder (MD3). */
export const exportDigestMarkdown = (sessionId: string, kind: 'full' | 'witnessed', witness: string | null, includeGated: boolean, path: string) =>
  call<string>('session_digest_markdown_export', { sessionId, kind, witness, includeGated, path });
export const digestFolderGet = () => call<string>('digest_folder_get');
export const digestFolderSet = (folder: string) => call<void>('digest_folder_set', { folder });
/** Write chapter digests on their own when a chapter ends (REVIEW-D 2c); off until you say so. */
export const digestAutoWriteGet = () => call<string>('digest_auto_write_get');
export const digestAutoWriteSet = (on: boolean) => call<void>('digest_auto_write_set', { on });

// ── What an entry is about (B1d) ──

/** One entry, in some book, that is about an asset. */
export interface LoreAbout {
  owner_kind: 'character' | 'world';
  owner_id: string;
  owner_name: string;
  entry: LoreEntry;
}

/** One book, offered for Link lore…. */
export interface BookIndex {
  owner_kind: 'character' | 'world';
  owner_id: string;
  owner_name: string;
  entries: LoreEntry[];
}

export interface LinkOptions {
  targets: About[];
  books: BookIndex[];
}

export const loreLink = (o: Owner, uid: string, kind: string, id: string) => call<LoreEntry[]>('lore_link', { ...own(o), uid, kind, id });
export const loreUnlink = (o: Owner, uid: string, kind: string, id: string) => call<LoreEntry[]>('lore_unlink', { ...own(o), uid, kind, id });
export const loreAbout = (kind: string, id: string) => call<LoreAbout[]>('lore_about', { kind, id });
export const loreLinkOptions = () => call<LinkOptions>('lore_link_options');

/** How a kind of asset reads in a list. */
export const ABOUT_WORDS: Record<string, string> = {
  character: 'Characters',
  item: 'Items',
  setting: 'Settings',
  scene: 'Scenes',
  monster: 'Monsters',
  world: 'Worlds'
};
