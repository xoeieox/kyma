// Table rules: the switches a session's mods declare, and presets that set several at once.
// Backend: src-tauri/src/engine/rules.rs. Source is "default", "preset:<id>" or "session".
import { invoke, isTauri } from '@tauri-apps/api/core';

export type TableRule = { id: string; label: string; options: string[]; value: string; source: string };
export type RulePreset = { id: string; label: string; sets: [string, string][] };
export type TableRules = { rules: TableRule[]; presets: RulePreset[] };
export type RuleChange = { rule: string; from: string; to: string; replaced: string | null };

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri() ? invoke<T>(cmd, args) : Promise.reject('Table rules live in the Kyma app.');

export const getRules = (sessionId: string) => call<TableRules>('rules_get', { sessionId });
/** A null value clears the session's own choice. */
export const setRule = (sessionId: string, rule: string, value: string | null) => call<TableRules>('rules_set', { sessionId, rule, value });
export const applyPreset = (sessionId: string, preset: string) => call<{ changed: RuleChange[]; rules: TableRules }>('rules_preset', { sessionId, preset });
