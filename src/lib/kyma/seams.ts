// The Seams plugin's calls (Final VM Run slice 7). Shapes mirror
// src-tauri/src/commands/seams.rs and plugins/seams/. Kyma signs on this device and
// asks a Seams node on this machine; nothing here computes a hash or holds a key. An
// error arrives as `{ code, words }`: show the words, branch on the code.

import { invoke, isTauri } from '@tauri-apps/api/core';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject({ code: 'not-in-app', words: 'Seams is part of the Kyma app, not a plain browser tab.' });

export interface SeamsError {
  code: string;
  words: string;
}
export const words = (e: unknown): string =>
  e && typeof e === 'object' && 'words' in e ? String((e as SeamsError).words) : String(e);

export interface Public {
  node_key: string;
  fingerprint: string;
  display_name: string;
  created_at: string;
  key_file: string;
}
export type Compat = { state: 'match' } | { state: 'drift'; note: string } | { state: 'refused'; note: string };
export interface Hello {
  node: string;
  wire: string;
  format: string;
  kinds: string[];
  integrity: string;
  max_text: number;
  compat: Compat;
  /** "test fork, not Seams" when the node says it is the VM-only copy. */
  test_fork?: string | null;
}
export interface Row {
  id: number;
  at: string;
  asset_kind: string;
  asset_ref: string;
  asset_label: string;
  kyma_hash: string;
  parents: string[];
  wire_kind: string;
  status: 'deposited' | 'refused' | 'unreachable';
  http: number;
  code: string;
  words: string;
  receipt: string | null;
  deposit_hash: string | null;
  content_hash: string | null;
  payload_hash: string | null;
  creator_verified: boolean | null;
  duplicate: boolean;
  node: string;
}
export interface UseRow {
  id: number;
  at: string;
  work: string;
  label: string;
  capability: string;
  verdict: string;
  http: number;
  code: string;
  words: string;
  allowed: boolean;
}
export interface Status {
  identity: Public | null;
  node_url: string;
  hello: Hello | null;
  problem: SeamsError | null;
  registered: Row | null;
  auto_wrap: boolean;
  wire_pin: string;
}
export interface Outcome {
  status: 'deposited' | 'refused' | 'unreachable';
  wire_kind: string;
  http: number;
  code: string;
  words: string;
  receipt: string | null;
  creator_verified: boolean | null;
  duplicate: boolean;
}
export interface Use {
  verdict: 'permitted' | 'denied' | 'undeclared';
  capability: string;
  http: number;
  code: string;
  words: string;
  allowed: boolean;
}
export interface Line {
  state: 'local' | 'deposited' | 'refused' | 'notchecked';
  text: string;
  detail: string;
  receipt: string | null;
  code: string | null;
  verified: boolean | null;
  /** Where this copy came from, when it was taken from the node. */
  taken?: string | null;
}
export interface Held {
  v: number;
  kind: string;
  deposit_hash: string;
  content_hash: string;
  creator_ref: string;
  creator_verified: boolean;
  fingerprint: string | null;
  parents: string[];
  derivation: string;
  ts: string;
  payload_hash: string | null;
}
export interface KymaStep {
  id: string;
  label: string;
  hash: string;
  parent_hash: string | null;
  at: string;
  current: boolean;
}
export interface Side {
  state: 'local' | 'deposited' | 'refused' | 'notchecked';
  attempt: Row | null;
  held: Held | null;
  rechecked: boolean | null;
}
export interface View {
  kind: string;
  asset: string;
  title: string;
  steps: { kyma: KymaStep; seams: Side }[];
  notes: { level: 'differ' | 'info' | 'warn'; text: string }[];
  node: { reachable: boolean; wire: string; entries: number; error: string };
}
export interface Log {
  emits: Row[];
  uses: UseRow[];
}
export interface Rechecked {
  entries: number;
  signed: number;
  verified_here: number;
  failed: number[];
  node_said_verified: number;
}

export const seamsStatus = () => call<Status>('seams_status');
export const seamsMint = (name: string) => call<Public>('seams_mint', { name });
export const seamsRename = (name: string) => call<Public>('seams_rename', { name });
export const seamsRegister = () => call<Outcome>('seams_register');
export const seamsBackup = (path: string) => call<string>('seams_backup', { path });
export const seamsImport = (path: string, replace: boolean) => call<Public>('seams_import', { path, replace });
export const seamsEmit = (kind: string, id: string) => call<Outcome>('seams_emit', { kind, id });
export const seamsLines = (items: { kind: string; id: string }[]) => call<Line[]>('seams_lines', { items });
export const seamsLineage = (kind: string, id: string) => call<View>('seams_lineage', { kind, id });
export const seamsCheckUse = (work: string, label: string, capability: string) => call<Use>('seams_check_use', { work, label, capability });
export const seamsLog = () => call<Log>('seams_log');
export const seamsRaw = (id: number) => call<[string, string]>('seams_raw', { id });
export const seamsRecheck = () => call<Rechecked>('seams_recheck');

// ---- Community (slice 8): share, discover, take, publish a changed version ----

export interface Person {
  name: string;
  fingerprint: string;
  verified: boolean;
}
export interface LineStep {
  label: string;
  by: string;
  on_node: boolean;
  kyma_hash: string;
}
export interface ChangedBy {
  who: Person;
  deposit_hash: string;
  label: string;
  changes: string;
}
export interface Listing {
  deposit_hash: string;
  content_hash: string;
  v: number;
  kind: 'character' | 'world' | 'bundle';
  name: string;
  label: string;
  kyma_hash: string;
  parents: string[];
  derivation: string;
  origin: string;
  session_ref: string | null;
  by: Person;
  creator_ref: string;
  mine: boolean;
  ts: string;
  bytes: number;
  changes: string | null;
  picked_up_by: Person[];
  changed_by: ChangedBy[];
  taken_here: boolean;
  came_from: LineStep[];
}
export interface Community {
  node: string;
  test_fork: boolean;
  wire: string;
  works: Listing[];
  unreadable: string[];
  other: number;
}
export interface Change {
  path: string;
  before: unknown;
  after: unknown;
}
export interface Detail {
  listing: Listing;
  summary: string[];
  rechecked: boolean | null;
  files: [string, number][];
  changes: Change[];
}
export interface Preview {
  kind: string;
  label: string;
  fork: boolean;
  taken_from: string | null;
  delta: string | null;
  changes: Change[];
  origin: string;
  session_ref: string | null;
  bytes: number;
}
export interface ShareOut {
  state: 'shared' | 'refused' | 'blocked';
  fork: boolean;
  kind: string;
  label: string;
  node: string;
  origin: string;
  session_ref: string | null;
  delta: string | null;
  taken_from: string | null;
  verdict: Use | null;
  blocked: string | null;
  outcome: Outcome | null;
}
export interface Installed {
  kind: string;
  name: string;
  local_ref: string;
  local_hash: string;
  notes: string[];
}
export interface TakeOut {
  state: 'taken' | 'blocked';
  node: string;
  verdict: Use | null;
  installed: Installed | null;
  announced: Outcome | null;
  blocked: string | null;
  listing: Listing;
}
export interface HookPass {
  id: number;
  at: string;
  hook: string;
  kind: string;
  work: string;
  label: string;
  capability: string;
  verdict: string;
  http: number;
  code: string;
  words: string;
  allowed: boolean | null;
  note: string;
}

export const communityList = () => call<Community>('community_list');
export const communityDetail = (depositHash: string) => call<Detail>('community_detail', { depositHash });
export const communityPreview = (kind: string, id: string) => call<Preview>('community_preview', { kind, id });
export const communityShare = (kind: string, id: string) => call<ShareOut>('community_share', { kind, id });
export const communityTake = (depositHash: string, announce: boolean) => call<TakeOut>('community_take', { depositHash, announce });
export const communityHooks = () => call<{ passes: HookPass[]; taken: unknown[] }>('community_hooks');
