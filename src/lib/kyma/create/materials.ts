// Materials for anything made in Create (D-060, D-191): what can be pulled in,
// and what an item, setting, scene, monster or world has pulled in. A character's
// materials travel with its draft (`fields.uses`).
import { invoke, isTauri } from '@tauri-apps/api/core';

export type MaterialOwner = 'item' | 'setting' | 'scene' | 'monster' | 'world';
export type MaterialOption = { id: string; kind: string; name: string };
export type Use = { materialId: string; verb: 'inspire' | 'link' | 're-root'; name: string; kind?: string };

export const listMaterials = () => (isTauri() ? invoke<MaterialOption[]>('create_materials') : Promise.resolve([]));
export const usesOf = (owner: MaterialOwner, id: string) => (isTauri() ? invoke<Use[]>('create_uses', { owner, id }) : Promise.resolve([]));
export const setUses = (owner: MaterialOwner, id: string, uses: Use[]) =>
  isTauri() ? invoke<Use[]>('create_uses_set', { owner, id, uses }) : Promise.resolve(uses);
