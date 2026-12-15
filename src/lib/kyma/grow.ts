// Grow from a lorebook (B2): typed wrappers over the Rust `grow_*` commands
// (src-tauri/src/commands/grow.rs). This could be…, Link / Grow / Leave as
// lore, a card that takes a grown character as its version, and Grow a world
// from this.

import { invoke, isTauri } from '@tauri-apps/api/core';
import type { About, Owner } from './lore';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject(new Error('Growing from a book happens in the Kyma app, not a plain browser tab.'));

export type GrowKind = 'character' | 'setting' | 'item' | 'monster';

/** One thing a book could be about. */
export interface CouldBe {
  name: string;
  kind: GrowKind;
  /** The entries it came from. */
  uids: string[];
  titles: string[];
  state: 'offered' | 'linked' | 'grown' | 'left';
  /** `cpu` (Kyma's quick read) or `kyma` (Ask Kyma). */
  by: 'cpu' | 'kyma';
  /** A library asset by this name: Link is the default. */
  looks_like: About | null;
  /** What it was linked to or grew into. */
  asset: About | null;
  /** A grown character still in Create. */
  draft_id: string | null;
}

/** Where Grow opened Create. */
export interface Grown {
  kind: GrowKind;
  id: string;
}

const own = (o: Owner) => ({ ownerKind: o.kind, ownerId: o.id });
export const couldBe = (o: Owner) => call<CouldBe[]>('grow_could_be', own(o));
export const growLink = (o: Owner, name: string, kind: string, id: string) => call<CouldBe[]>('grow_link', { ...own(o), name, kind, id });
export const growLeave = (o: Owner, name: string, left: boolean) => call<CouldBe[]>('grow_leave', { ...own(o), name, left });
export const growStart = (o: Owner, name: string) => call<Grown>('grow_start', { ...own(o), name });
export const growAsk = (o: Owner) => call<CouldBe[]>('grow_ask', own(o));
export const growUnfollow = (cardId: string) => call<void>('grow_unfollow', { cardId });
export const growWorldFrom = (kind: string, id: string) => call<string>('grow_world_from', { kind, id });

/** Create's screen for what Grow made. */
export function growHref(g: Grown): string {
  const id = encodeURIComponent(g.id);
  if (g.kind === 'character') return `/create/workbench?draft=${id}`;
  if (g.kind === 'monster') return `/create/monster?id=${id}`;
  return `/create/thing?kind=${g.kind}&id=${id}`;
}

export const GROW_WORDS: Record<GrowKind, string> = {
  character: 'Characters',
  setting: 'Places',
  item: 'Items',
  monster: 'Monsters'
};
