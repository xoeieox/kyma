// Character library: typed wrappers over the Rust `library_*` commands.
// Shapes mirror src-tauri/src/library.rs. Outside Tauri (plain `pnpm dev` in a
// browser) calls go to an in-memory dev library so the UI can still be worked
// on; that path never runs in the app.

import { invoke, isTauri } from '@tauri-apps/api/core';
import { devLibrary } from './dev-library';

export interface LorebookSummary {
  name: string;
  entries: number;
}

/** Kyma's read view of a stored card (derived; the card itself is kept verbatim). */
export interface CardView {
  id: string;
  spec: string;
  name: string;
  creator: string;
  character_version: string;
  description: string;
  personality: string;
  scenario: string;
  first_mes: string;
  alternate_greetings: string[];
  mes_example: string;
  system_prompt: string;
  post_history_instructions: string;
  creator_notes: string;
  tags: string[];
  /** Kyma's tagline, for cards saved in Create. */
  tagline: string;
  lorebook: LorebookSummary | null;
  has_portrait: boolean;
  favorite: boolean;
  like_to_play: boolean;
  is_new: boolean;
  sessions_played: number;
  flags: string[];
  /** The reading's label: none | inherited | authored | assisted | unreviewed. */
  reading: 'none' | 'inherited' | 'authored' | 'assisted' | 'unreviewed';
  /** The session this character was met in, when the story brought them in (D-294); null for a card you made or imported. */
  met_in: string | null;
  /** The age in years this version states; null is "No age stated". */
  age: number | null;
  /** The outside agent this card was compiled from (D-312); null for other cards. */
  agent_source?: AgentSource | null;
  /** Where this version differs from its agent's source (a marked divergence, D-313); empty when it doesn't. */
  diverged?: string[];
}

/** The stamp an agent's compiler writes in `extensions.kyma.source`. */
export interface AgentSource {
  agent_id: string;
  rev: string;
  compiled_at?: string;
  compiler?: string;
  compiler_version?: string;
  package_sha256?: string;
}

/** What setting an age from the roster did (D-295). */
export interface AgeEdit {
  /** The version in the roster now. */
  id: string;
  /** Said to the person when the edit has a reach worth saying. */
  note: string | null;
}

export interface Flag {
  id: string;
  label: string;
  icon: string;
}

export interface NamedRef {
  id: string;
  name: string;
}

export interface ImportResult {
  added: NamedRef[];
  conflicts: { incoming: NamedRef; existing: NamedRef }[];
  unchanged: NamedRef[];
  failed: { file: string; reason: string }[];
  skipped: number;
  shelf: string | null;
  /** Namesakes of a character grown from a lorebook, now that character's first version (D-263). */
  followed?: NamedRef[];
  /** Agent recompiles with new material: the next version of that character (D-317). */
  recompiled?: {
    incoming: NamedRef;
    previous: NamedRef;
    changed: string[];
    set_aside: boolean;
    /** Kyma edits put back on top (the carry-over setting, D-313). */
    carried?: string[];
    /** Of those, the ones the recompile changed too: the Kyma edit was kept. */
    conflicts?: string[];
    /** The fields both sides changed, still waiting on the person's answer (REVIEW-D 4.3). */
    carry_ask?: string[];
  }[];
  /** Agent recompiles with nothing new: no version made. */
  rechecked?: NamedRef[];
}

export type Resolution = 'replace' | 'keep_both' | 'dismiss';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : devLibrary.call<T>(cmd, args);

export const listCards = () => call<CardView[]>('library_list');

/** Set a character's Age: a new version, and a raise from under 18 reaches the next session (D-295). */
export const setAge = (id: string, years: number) => call<AgeEdit>('character_set_age', { id, years });
export const listFlags = () => call<Flag[]>('library_flags');
export const createFlag = (label: string) => call<Flag>('library_create_flag', { label });
export const portrait = (id: string) => call<string | null>('library_portrait', { id });
export const markSeen = (id: string) => call<void>('library_mark_seen', { id });
export const importPaths = (paths: string[], shelf: string | null) =>
  call<ImportResult>('library_import_paths', { paths, shelf });
export const importText = (text: string, shelf: string | null) =>
  call<ImportResult>('library_import_text', { text, shelf });
export const resolveImports = (ids: string[], action: Resolution) =>
  call<void>('library_resolve', { ids, action });

/** Answer a contested recompile's carry-over fork (REVIEW-D 4.3). */
export const carryResolve = (sourceVersionId: string, carry: boolean) =>
  call<void>('library_carry_resolve', { sourceVersionId, carry });

/** A met-in-play generation still in the parts bin (F1), or one set aside. */
export interface PartView {
  id: string;
  name: string;
  /** The fact text the story recorded, as the part's description. */
  description: string;
  /** The session they were met in, and when (the origin row). */
  met_in: string | null;
  met_at: string | null;
  has_portrait: boolean;
  /** 'pending' (in the bin) or 'archived' (set aside, restorable). */
  status: 'pending' | 'archived';
  /** The lineage already has an active descendant: this part is finished elsewhere. */
  finished_elsewhere: boolean;
}

/** One version of a character's family (F2's Reader dropdown, F3's switch list). */
export interface VersionRef {
  id: string;
  name: string;
  /** Lineage depth: 1 for the root. Fork branches off one ancestor collide on the same number. */
  version: number;
  created_at: string;
  /** Where this version came from: "imported.json", "edited in Kyma", "met in play"… */
  source_name: string;
  /** The first 8 hex of the card's sha256 - the disambiguator when v-numbers collide. */
  hash8: string;
  /** The row's own status; 'active' is the head (or one of two, in a fork). */
  status: 'active' | 'superseded' | 'pending' | 'archived' | 'dismissed';
}

/** The parts bin (F1): every met-in-play generation still a part, or set aside. */
export const listParts = () => call<PartView[]>('library_list_parts');

/** The version family of a character (F2/F3): merged chains of every active row sharing the root, newest first. */
export const listVersions = (rootOrVersionId: string) => call<VersionRef[]>('character_versions', { rootOrVersionId });

/** Promote a version to be the character's head (F2). Undo = re-call with the previous head id. */
export const setHead = (versionId: string) => call<CardView>('character_set_head', { versionId });

/** Archive a character (F5): soft, reversible, whole. Refuses the shipped guide/partner. */
export const archiveCharacter = (rootOrVersionId: string) => call<NamedRef[]>('character_archive', { rootOrVersionId });

/** Restore an archived character (F5): back to what it was before it was set aside. */
export const restoreCharacter = (rootOrVersionId: string) => call<NamedRef[]>('character_restore', { rootOrVersionId });

export { isTauri };
