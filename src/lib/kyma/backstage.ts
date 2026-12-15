// Backstage: typed wrappers over the Rust `backstage_*` commands
// (src-tauri/src/commands/backstage.rs). Backstage pauses the scene. What is
// set there is not in play yet: the model hears it only through the people who
// know it, until the story reveals it. Nothing said here enters the log.

import { invoke, isTauri } from '@tauri-apps/api/core';
import type { CanonFact } from './chat';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri()
    ? invoke<T>(cmd, args)
    : Promise.reject(new Error('Sessions run in the Kyma app, not a plain browser tab.'));

/** What a card in the chat or a material row is. */
export type CardKind = 'person' | 'item' | 'setting' | 'scene' | 'journal';

/** A fact Kyma proposes. `knows` holds character ids, or 'pc' for the player. */
export interface ProposedFact {
  kind: CanonFact['kind'];
  subject: string;
  text: string;
  knows: string[];
}

/** A character who comes on deck for the scene, and the cue that brings them on. */
export interface ProposedEntrance {
  character_id: string;
  what: string;
  cue: string;
}

export interface Proposal {
  facts: ProposedFact[];
  entrance: ProposedEntrance | null;
}

/** One turn of the backstage conversation. `content` of a 'card' turn is a JSON CardRef. */
export interface BackstageTurn {
  id: string;
  role: 'kyma' | 'you' | 'card';
  content: string;
  proposal: Proposal | null;
  state: 'pending' | 'accepted' | 'set-aside' | null;
  created_at: string;
}

/** The material a 'card' turn carries, as its JSON `content` holds it. */
export interface CardRef {
  kind: CardKind;
  id: string;
  name: string;
  sub: string;
}

/** A fact set backstage: accepted, not in play yet. */
export interface SetFact {
  id: string;
  kind: CanonFact['kind'];
  subject: string;
  text: string;
  knows: { id: string; name: string }[];
}

/** An entrance on deck for a cue. */
export interface StagedEntrance {
  id: string;
  character_id: string;
  name: string;
  what: string;
  cue: string;
  state: 'waiting' | 'due';
}

export interface BackstageCast {
  id: string;
  name: string;
  where: 'on stage' | 'on deck' | 'library';
}

export interface BackstageProp {
  id: string;
  name: string;
  /** Who has it, or null when nobody does. */
  holder: string | null;
}

export interface BackstageSetting {
  id: string;
  name: string;
  where: string;
}

export interface BackstageScene {
  id: string;
  name: string;
}

export interface BackstageJournal {
  story_id: string;
  name: string;
  /** Kept lines in this journal. */
  kept: number;
}

/** Everything the backstage screen shows, read in one go. */
export interface BackstageView {
  turns: BackstageTurn[];
  set: SetFact[];
  staged: StagedEntrance[];
  /** Who the scene is paused on, and their last sentence (≤ 90 chars). */
  paused_at: { name: string; line: string } | null;
  cast: BackstageCast[];
  props: BackstageProp[];
  settings: BackstageSetting[];
  scenes: BackstageScene[];
  journals: BackstageJournal[];
  /** Canon subjects named in the last few lines. */
  following: string[];
}

/** Reads the backstage view. The first call with no turns stores Kyma's opener. */
export const backstageGet = (sessionId: string) => call<BackstageView>('backstage_get', { sessionId });

/** The player says something to Kyma; Kyma answers, maybe with a proposal. */
export const backstageSend = (sessionId: string, text: string) =>
  call<BackstageView>('backstage_send', { sessionId, text });

/** Drop a material item (or a library person) into the chat. */
export const backstageBring = (sessionId: string, kind: CardKind, id: string) =>
  call<BackstageView>('backstage_bring', { sessionId, kind, id });

/**
 * Settle a Kyma proposal. `knowsOverride` is per fact, in the proposal's order;
 * `edits` replaces the proposal's texts and cue when the player changed them.
 */
export const backstageResolve = (
  sessionId: string,
  turnId: string,
  accept: boolean,
  knowsOverride: string[][] | null = null,
  edits: Proposal | null = null
) => call<BackstageView>('backstage_resolve', { sessionId, turnId, accept, knowsOverride, edits });

/** Take a set fact back out. */
export const backstageUnset = (sessionId: string, factId: string) =>
  call<BackstageView>('backstage_unset', { sessionId, factId });

/** Take a staged entrance off deck. */
export const backstageWithdraw = (sessionId: string, entranceId: string) =>
  call<BackstageView>('backstage_withdraw', { sessionId, entranceId });

/** The card a 'card' turn holds, or null when its content does not parse. */
export function cardOf(turn: BackstageTurn): CardRef | null {
  if (turn.role !== 'card') return null;
  try {
    const c = JSON.parse(turn.content) as Partial<CardRef>;
    if (!c || typeof c.id !== 'string' || typeof c.name !== 'string') return null;
    return { kind: (c.kind ?? 'person') as CardKind, id: c.id, name: c.name, sub: c.sub ?? '' };
  } catch {
    return null;
  }
}

/** The labels a proposal's kind tags show, as the handoff writes them. */
export const KIND_TAG: Record<CanonFact['kind'], string> = {
  person: 'PERSON',
  place: 'PLACE',
  thing: 'THING',
  event: 'EVENT',
  rule: 'RULE'
};
