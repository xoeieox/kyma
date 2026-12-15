// The powers mod's calls (Final VM Run slice 5). Shapes mirror
// src-tauri/src/commands/powers.rs and mods/powers/view.rs. An ability is
// something a person can do (a skill, a spell, a miracle, a technique) with
// what it needs, what it costs and how often; a pack says which exist. Using
// one is a claim through the same gate as everything else: out of what it
// needs or costs, it comes back with the reason in words.

import { invoke, isTauri } from '@tauri-apps/api/core';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject(new Error('Powers run in the Kyma app, not a plain browser tab.'));

export interface Progress {
  rule: string;
  words: string;
  have: number;
  count: number;
}

export interface AbilityRow {
  id: string;
  label: string;
  kind: string;
  rated: boolean;
  rank: number;
  top: number;
  /** "trained (2 of 4)"; empty for an unrated ability. */
  rank_text: string;
  meaning: string;
  needs: string[];
  costs: string[];
  limit: string;
  /** Uses left under its limit; null when it has none. */
  left: number | null;
  card_rank: number | null;
  /** Grew, was learned or fell in this story. */
  grew: boolean;
  learned_here: boolean;
  progress: Progress[];
  usable: boolean;
  why_not: string;
}

export interface PersonRow {
  key: string;
  name: string;
  abilities: AbilityRow[];
  lost: string[];
}

export interface HistoryLine {
  n: number;
  turn: number;
  kind: 'use' | 'counted' | 'grew' | 'fell' | 'learned' | 'lost' | 'rest' | 'refused';
  text: string;
  why: string;
}

export interface PowersView {
  on: boolean;
  people: PersonRow[];
  history: HistoryLine[];
  problems: string[];
}

export interface Sheet {
  view: PowersView;
  /** People whose abilities changed in this story and are not yet saved to a card. */
  pending: string[];
}

export interface Refusal {
  reason: string;
  say: string;
}

export interface UseResult {
  view: PowersView;
  refusal: Refusal | null;
  effect_refusals: Refusal[];
}

export interface Wrapped {
  name: string;
  from: string;
  to: string;
  changes: string[];
}

export interface WrapResult {
  saved: Wrapped[];
  unsaved: string[];
}

export interface CardAbility {
  id: string;
  label: string;
  kind: string;
  rank: number;
  rank_text: string;
  meaning: string;
  needs: string[];
  costs: string[];
  limit: string;
  /** The pack that holds it is not loaded; the card still carries it. */
  known: boolean;
}

export interface CatalogEntry {
  id: string;
  label: string;
  kind: string;
  rated: boolean;
  top: number;
  steps: string[];
  meaning: string;
}

export interface CardSheet {
  id: string;
  abilities: CardAbility[];
  catalog: CatalogEntry[];
}

export interface Suggestion {
  id: string;
  label: string;
  kind: string;
  meaning: string;
  because: string;
}

export const powersView = (sessionId: string) => call<Sheet>('powers_view', { sessionId });
/** A use (or train, reward, milestone, lose) as a claim line ("Mara: use(tapper-warmth, target=Bram)"); `force` is the seat's table authority. */
export const powerClaim = (sessionId: string, claim: string, force = false) => call<UseResult>('power_claim', { sessionId, claim, force });
/** Which abilities this story lets people use: ids separated by commas, or "all", or "" for none. */
export const powersUse = (sessionId: string, ids: string) => call<Sheet>('powers_use', { sessionId, ids });
/** Save what this story changed into each character's next version. */
export const powersWrap = (sessionId: string) => call<WrapResult>('powers_wrap', { sessionId });

export const powerCardGet = (characterId: string) => call<CardSheet>('power_card_get', { characterId });
/** Give a card an ability at a rank, or take it off (rank null). Makes the card's next version. */
export const powerCardSet = (characterId: string, ability: string, rank: number | null) => call<CardSheet>('power_card_set', { characterId, ability, rank });
export const powerSuggest = (characterId: string) => call<Suggestion[]>('power_suggest', { characterId });

/** The claim line for using an ability. */
export const useClaim = (who: string, ability: string, target = '') => `${who}: use(${ability}${target.trim() ? `, target=${target.trim()}` : ''})`;
