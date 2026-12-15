// Typed wrappers over the Rust `create_*`, `library_export*` and
// `import_check_*` commands (src-tauri/src/commands/create.rs). Outside Tauri
// (plain `pnpm dev`) calls go to an in-memory dev stand-in, like the library.

import { invoke, isTauri } from '@tauri-apps/api/core';
import type { NamedRef } from '../library';
import type { AssistView, CharacterFields, CheckedCard, Draft, DraftSummary, FieldDefs, Provenance, FieldKey, CheckId } from './contracts';
import { devCreate } from './dev-create';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : devCreate.call<T>(cmd, args);

export const listDrafts = () => call<DraftSummary[]>('create_drafts');
export const getDraft = (id: string) => call<Draft>('create_draft_get', { id });
export const newDraft = (line: string) => call<Draft>('create_draft_new', { line });
export const editCharacter = (characterId: string) => call<Draft>('create_draft_edit', { characterId });
/** Make a twin (F4, the head-branch case): a new active version child of the version in use, WITHOUT superseding it - the twin is its own character. */
export const makeTwin = (versionId: string) => call<NamedRef>('character_make_twin', { versionId });
export const updateDraft = (id: string, fields: CharacterFields, provenance: Partial<Record<FieldKey, Provenance>>) =>
  call<void>('create_draft_update', { id, fields, provenance });
export const abandonDraft = (id: string) => call<void>('create_draft_abandon', { id });
export const setDraftPortrait = (id: string, path: string) => call<void>('create_draft_portrait', { id, path });
export const draftPortrait = (id: string) => call<string | null>('create_draft_portrait_url', { id });
export const saveDraft = (id: string) => call<NamedRef>('create_draft_save', { id });
export const fieldDefs = () => call<FieldDefs>('create_field_defs');

/** The Kyma assistant on a draft: opens the conversation the first time. */
export const assist = (draftId: string, open = true) => call<AssistView>('create_assist', { draftId, open });
export const assistSend = (draftId: string, line: string, focus: string[] = []) =>
  call<AssistView>('create_assist_send', { draftId, line, focus });
export const assistResolve = (draftId: string, proposalId: string, accept: boolean, value: unknown = null) =>
  call<AssistView>('create_assist_resolve', { draftId, proposalId, accept, value });

export const exportExt = (id: string) => call<'png' | 'json'>('library_export_ext', { id });
export const exportCard = (id: string, path: string) => call<void>('library_export', { id, path });
/** The source version of an agent's character, as its compiler wrote it (R1.5). */
export const exportSource = (id: string, path: string) => call<void>('library_export_source', { id, path });

/** Whether an agent's character carries its Kyma edits over a recompile (D-313). No agent id: the Settings default. */
export interface CarryOver {
  own: boolean | null;
  default: boolean;
  on: boolean;
}
export const carryGet = (agentId: string | null) => call<CarryOver>('agent_carry_get', { agentId });
export const carrySet = (agentId: string | null, on: boolean | null) => call<void>('agent_carry_set', { agentId, on });

/** What a character is left holding, verbatim, until released (R6). */
export interface Held {
  id: number;
  text: string;
  session_id: string | null;
  source: string;
  set_at: string;
}
export const held = (characterId: string) => call<Held | null>('character_held', { characterId });
export const hold = (characterId: string, text: string, sessionId: string | null = null) =>
  call<Held>('character_hold', { characterId, text, sessionId });
export const release = (characterId: string) => call<boolean>('character_release', { characterId });

export const checkCards = (ids: string[]) => call<CheckedCard[]>('import_check_cards', { ids });
export const needsALook = (ids: string[]) => call<string[]>('import_check_needs_look', { ids });
export const setFix = (originalId: string, check: CheckId, fix: Record<string, unknown> | null) =>
  call<CheckedCard>('import_check_fix', { originalId, check, fix });

export { isTauri };
