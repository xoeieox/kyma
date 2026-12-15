// SillyTavern chat import: typed wrappers over the Rust `st_chat_*`
// commands. Shapes mirror src-tauri/src/app/st_chat.rs.

import { invoke, isTauri } from '@tauri-apps/api/core';

export interface StSpeaker {
  name: string;
  is_user: boolean;
  /** Lines of theirs that will land in the log. */
  lines: number;
  /** The roster character with this name, if there is one. */
  suggested: string | null;
  avatar: string | null;
}

export interface StCounts {
  user: number;
  character: number;
  narrator: number;
  hidden: number;
  comment: number;
  system: number;
  empty: number;
  other_swipes: number;
  reasoning: number;
  undated: number;
}

export interface StPreview {
  source_name: string;
  sha256: string;
  user_name: string | null;
  character_name: string | null;
  first_at: string | null;
  last_at: string | null;
  counts: StCounts;
  speakers: StSpeaker[];
  group: boolean;
  author_note: string | null;
  chat_lorebook: string | null;
  branch_of: string | null;
  /** The session this same file already became. */
  already: string | null;
  notes: string[];
}

/** `to`: a roster character id, `you` or `narrator`. */
export interface StSpeakerMap {
  name: string;
  is_user: boolean;
  to: string;
}

export interface StImported {
  session_id: string;
  landed: number;
  parked: number;
}

export interface StScanStatus {
  session_id: string;
  canon_seq: number;
  read: number;
  total: number;
}

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject(new Error('Importing a chat needs the Kyma app.'));

export const previewChat = (path: string) => call<StPreview>('st_chat_preview', { path });
export const importChat = (path: string, sha256: string, speakers: StSpeakerMap[], playAs: string | null, userName: string) =>
  call<StImported>('st_chat_import', { path, sha256, speakers, playAs, userName });
export const scanStatus = (sessionId: string) => call<StScanStatus | null>('st_chat_scan_status', { sessionId });
/** Read the imported chat for canon; facts arrive as suggested in the Canon drawer. */
export const scanCanon = (sessionId: string) => call<StScanStatus>('st_chat_scan_canon', { sessionId });
export const SCAN_EVENT = 'st-chat-scan';
