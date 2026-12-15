<script lang="ts">
  // Session settings: how this session records canon, and the room behind the
  // stage. Both are per session (kept by the parent in SessionPrefs). Esc and
  // ✕ close the sheet; every change is reported at once through onchange.
  import SettingsList from '$lib/kyma/components/SettingsList.svelte';
  import type { BackstageTheme, ReadingPrefs, RecordingMode } from '$lib/kyma/prefs.svelte';

  interface Props {
    recording: RecordingMode;
    backstage: BackstageTheme;
    /** The app's skin: "Match my skin" shows Wings on dark, Work light on light. */
    skin: ReadingPrefs['skin'];
    /** The session these settings are for. */
    sessionId?: string;
    /** A table setting changed (the session re-reads the values it plays by). */
    onsettings?: () => void;
    onchange: (patch: { recording?: RecordingMode; backstage?: BackstageTheme }) => void;
    onclose: () => void;
  }

  let { recording, backstage, skin, sessionId, onsettings, onchange, onclose }: Props = $props();
  /** Where a table change lands: this session only (default), or your defaults for every session. */
  let target = $state<'session' | 'app'>('session');

  const STOPS: { id: RecordingMode; label: string; text: string; foot: string }[] = [
    {
      id: 'ask',
      label: 'Ask me each time',
      text: 'Each new fact waits for you in Canon. Nothing counts until you accept it.',
      foot: 'Nothing reaches a world until you send it.'
    },
    {
      id: 'keep',
      label: 'Keep, check later',
      text: "Facts are kept for this session as they happen. Settle them any time in Canon; you'll see them all at the wrap.",
      foot: 'Nothing reaches a world until you send it.'
    },
    {
      id: 'quiet',
      label: 'Just keep notes',
      text: "Facts are kept quietly, with no count on the tab. You'll see them at the wrap.",
      foot: 'Nothing reaches a world until you send it.'
    },
    {
      id: 'sandbox',
      label: 'Sandbox',
      text: 'Nothing is recorded. Play freely; this session leaves no canon behind.',
      foot: "Keepers still work. They're yours, not canon."
    }
  ];

  /** Backstage room choices. `layer` is the data-bs layer whose --bg is the swatch. */
  const autoLayer = $derived(skin === 'dark' ? 'wings' : 'worklight');
  const ROOMS: { id: BackstageTheme; label: string; layer: string }[] = $derived([
    { id: 'auto', label: `Match my skin · ${autoLayer === 'wings' ? 'Wings' : 'Work light'}`, layer: autoLayer },
    { id: 'wings', label: 'Wings', layer: 'wings' },
    { id: 'blackout', label: 'Blackout', layer: 'blackout' },
    { id: 'plum', label: 'Plum', layer: 'plum' },
    { id: 'worklight', label: 'Work light', layer: 'worklight' }
  ]);

  const current = $derived(STOPS.find((s) => s.id === recording) ?? STOPS[1]);

  // Focus moves into the sheet when it opens, so Esc works straight away.
  let sheetEl: HTMLDivElement | undefined = $state();
  $effect(() => {
    sheetEl?.focus();
  });

  // Esc closes the sheet from anywhere on it.
  function onkey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      onclose();
    }
  }
</script>

<svelte:window onkeydown={onkey} />

<div class="scrim">
  <div class="sheet" role="dialog" aria-modal="true" aria-labelledby="ss-title" tabindex="-1" bind:this={sheetEl}>
    <header class="top">
      <h2 id="ss-title" class="title">Session settings</h2>
      <button type="button" class="close" onclick={onclose} aria-label="Close session settings">✕</button>
    </header>

    <section class="block">
      <div class="head">
        <h3 class="k-label">Recording canon</h3>
        <span class="note">this session</span>
      </div>
      <div class="stops" role="group" aria-label="Recording canon">
        {#each STOPS as s (s.id)}
          <button aria-label="Recording: {s.label}"
            type="button"
            class="stop"
            class:on={recording === s.id}
            aria-pressed={recording === s.id}
            onclick={() => onchange({ recording: s.id })}
          >
            {s.label}
          </button>
        {/each}
      </div>
      <p class="text">{current.text}</p>
      <p class="foot">{current.foot}</p>
    </section>

    <section class="block rule">
      <div class="head">
        <h3 class="k-label">Backstage</h3>
        <span class="note">how the room behind the stage looks</span>
      </div>
      <div class="rooms" role="group" aria-label="Backstage">
        {#each ROOMS as r (r.id)}
          <button aria-label="Backstage: {r.label}"
            type="button"
            class="room"
            class:on={backstage === r.id}
            aria-pressed={backstage === r.id}
            onclick={() => onchange({ backstage: r.id })}
          >
            <span class="swatch" data-bs={r.layer} aria-hidden="true"></span>
            {r.label}
          </button>
        {/each}
      </div>
    </section>

    {#if sessionId}
      <section class="block">
        <div class="head">
          <h3 class="k-label">Table settings</h3>
        </div>
        <div class="k-seg" role="radiogroup" aria-label="Change for">
          <button aria-label="Change for this session only" type="button" role="radio" aria-checked={target === 'session'} onclick={() => (target = 'session')}>This session only</button>
          <button aria-label="Make it my default" type="button" role="radio" aria-checked={target === 'app'} onclick={() => (target = 'app')}>Make default</button>
        </div>
        <p class="foot">{target === 'session' ? 'Only this session (and sessions that continue from it) plays by the change.' : 'Your default for every session that has no choice of its own.'}</p>
        <SettingsList level={target} levelId={target === 'session' ? sessionId : null} {sessionId} groups={['play']} sections={['Group sessions', 'Rolls', 'Your turns', 'Context', 'Table rules']} onchange={() => onsettings?.()} />
      </section>
    {/if}

    <div class="done">
      <button aria-label="Done with session settings" type="button" class="k-primary done-btn" onclick={onclose}>Done</button>
    </div>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 40;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
    background: color-mix(in srgb, var(--bg) 60%, transparent);
  }
  .sheet {
    width: 620px;
    max-width: 100%;
    max-height: 100%;
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: 20px;
    padding: 22px 24px;
    box-sizing: border-box;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 16px;
    box-shadow: 0 24px 60px var(--shadow);
    color: var(--ink);
  }
  .sheet:focus {
    outline: none;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .title {
    margin: 0;
    flex: 1;
    font: 700 18px var(--ui);
    color: var(--ink);
  }
  .close {
    width: 30px;
    height: 30px;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 8px;
    color: var(--muted);
  }
  .block {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .rule {
    border-top: 1px solid var(--line);
    padding-top: 18px;
  }
  .head {
    display: flex;
    align-items: baseline;
    gap: 10px;
  }
  .head .k-label {
    margin: 0;
    font: 700 15px var(--ui);
    letter-spacing: 0;
    text-transform: none;
    color: var(--ink);
  }
  .note {
    font: 400 12.5px var(--ui);
    color: var(--muted);
  }
  .stops {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    border: 1.5px solid var(--edge);
    border-radius: 10px;
    overflow: hidden;
  }
  .stop {
    padding: 8px 4px;
    font: 700 13px var(--ui);
    color: var(--ink);
    background: var(--raise);
  }
  .stop + .stop {
    border-left: 1px solid var(--edge);
  }
  .stop.on {
    background: var(--ink);
    color: var(--bg);
  }
  .text {
    margin: 0;
    min-height: 42px;
    font: 400 14px/1.5 var(--ui);
    color: var(--ink2);
  }
  .foot {
    margin: 0;
    font: 400 12.5px var(--ui);
    color: var(--muted);
  }
  .rooms {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .room {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 5px 12px 5px 6px;
    border: 1px solid var(--edge);
    border-radius: 999px;
    font: 400 13px var(--ui);
    color: var(--ink);
    background: var(--raise);
  }
  .room.on {
    border: 2px solid var(--pc);
    padding: 4px 11px 4px 5px;
  }
  .swatch {
    width: 20px;
    height: 20px;
    flex: none;
    border-radius: 50%;
    border: 1px solid var(--edge);
    box-sizing: border-box;
    background: var(--bg);
  }
  .done {
    display: flex;
    justify-content: flex-end;
  }
  .done-btn {
    padding: 6px 18px;
    font: 700 13.5px var(--ui);
    border-radius: 8px;
  }
  button:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
</style>
