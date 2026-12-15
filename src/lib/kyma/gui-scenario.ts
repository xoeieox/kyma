// KYMA_GUI_SCENARIO boot (src-tauri `app/gui_scenario.rs`): the app opens
// straight onto one screen for the computer-use lane, then says it is ready.
// The hook only; the lane that drives the screens lives outside the app.

import { invoke, isTauri } from '@tauri-apps/api/core';
import { goto } from '$app/navigation';
import { tick } from 'svelte';

export interface GuiScenario {
  surface: string;
  route: string;
}

let booted = false;

/** On the first screen of a scenario boot: go to its route, mark the page
 *  (`data-gui-scenario` on <html>), and send the ready line. */
export async function bootGuiScenario() {
  if (booted || !isTauri()) return;
  booted = true;
  let s: GuiScenario | null = null;
  try {
    s = await invoke<GuiScenario | null>('gui_scenario');
  } catch (e) {
    console.warn('[gui-scenario] not read', e);
  }
  if (!s) return;
  document.documentElement.dataset.guiScenario = s.surface;
  if (location.pathname + location.search !== s.route) await goto(s.route, { replaceState: true });
  await tick();
  await invoke('gui_scenario_ready', { route: location.pathname + location.search });
}
