// The budget view's call (engine/budget.rs, commands/budget.rs): what each turn cost the
// player's wait, read from the model-call log.

import { invoke, isTauri } from '@tauri-apps/api/core';

export interface StageRow {
  stage: string;
  kind: string;
  /** Ran after the turn ended, not in the player's wait. */
  background: boolean;
  calls: number;
  median_ms: number;
  total_ms: number;
  chars_in: number;
  /** The largest reply budget asked, in tokens, and the longest reply it got, in characters. */
  max_tokens: number;
  chars_out: number;
}

export interface TurnRow {
  turn: string;
  session: string;
  kind: string;
  at: string;
  wall_ms: number;
  calls: number;
  call_ms: number;
  background_calls: number;
  background_ms: number;
  chars_in: number;
  chars_out: number;
  retries: number;
  stages: StageRow[];
}

export interface Budget {
  turns: TurnRow[];
  stages: StageRow[];
  median_wall_ms: number;
  median_calls: number;
}

export const budgetGet = (sessionId: string | null = null, last = 20): Promise<Budget> =>
  isTauri() ? invoke<Budget>('budget_get', { sessionId, last }) : Promise.reject(new Error('The budget view runs in the Kyma app, not a plain browser tab.'));
