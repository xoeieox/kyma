// Typed wrappers over the Rust cast and reading commands
// (src-tauri/src/commands/cast.rs). Outside Tauri (plain `pnpm dev`) calls go
// to an in-memory dev stand-in, like the library.

import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { CastMatrix, Catalog, HoldsTo, MemberRef, QueueView, Reading, SampleCharacter, Suggestion, Want, Weighted } from './contracts';
import { devCast } from './dev-cast';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : devCast.call<T>(cmd, args);

export const catalog = () => call<Catalog>('archetypes_catalog');
export const sampleCast = () => call<SampleCharacter[]>('archetypes_sample_cast');
export const getReading = (characterId: string) => call<Reading | null>('reading_get', { characterId });
/** Save a reading someone wrote or reviewed (reviewing Kyma's accepts it). */
export const saveReading = (characterId: string, primary: Weighted[], shadow: Weighted[], holdsTo?: HoldsTo[]) =>
  call<Reading>('reading_save', { characterId, primary, shadow, holdsTo: holdsTo ?? null });
export const clearReading = (characterId: string) => call<void>('reading_clear', { characterId });
export const matrix = (members: MemberRef[]) => call<CastMatrix>('cast_matrix', { members });
export const suggest = (members: MemberRef[], want: Want) => call<Suggestion[]>('cast_suggest', { members, want });
export const readingsStatus = () => call<QueueView>('readings_status');
/** Ask Kyma to read these characters (null: everyone without a reading). */
export const requestReading = (characterIds: string[] | null, again = false) =>
  call<QueueView>('reading_request', { characterIds, again });
/** Background reading moved on (a read started or finished). */
export function onReadingsChanged(cb: (q: QueueView) => void): () => void {
  if (!isTauri()) return devCast.onChanged(cb);
  let off: (() => void) | undefined;
  let gone = false;
  listen<QueueView>('readings-changed', (e) => cb(e.payload)).then((u) => (gone ? u() : (off = u)));
  return () => {
    gone = true;
    off?.();
  };
}
