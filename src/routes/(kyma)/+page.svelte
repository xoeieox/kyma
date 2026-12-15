<script lang="ts">
  // Launch: two doors, Play and Create. Nothing else (handoff screen 1).
  import { goto } from '$app/navigation';

  let playDoor: HTMLButtonElement;

  $effect(() => {
    playDoor.focus();
  });

  function onKey(e: KeyboardEvent) {
    if (e.target instanceof HTMLInputElement) return;
    if (e.key === 'Enter' && document.activeElement === document.body) goto('/play');
    if (e.key === 'c' || e.key === 'C') goto('/create');
  }
</script>

<svelte:window onkeydown={onKey} />

<main class="launch">
  <span class="wordmark">kyma</span>
  <div class="doors">
    <button aria-label="Play" class="door play" bind:this={playDoor} onclick={() => goto('/play')}>
      <span class="glyph" aria-hidden="true">▸</span>
      <span class="title">Play</span>
      <span class="sub">Pick up a story, or start one.</span>
    </button>
    <button aria-label="Create" class="door create" onclick={() => goto('/create')}>
      <span class="glyph" aria-hidden="true">✎</span>
      <span class="title">Create</span>
      <span class="sub">Make characters, rules, and worlds</span>
    </button>
  </div>
  <span class="hint">↵ Play · C Create</span>
</main>

<style>
  .launch {
    flex: 1;
    display: flex;
    flex-direction: column;
    position: relative;
  }
  .wordmark {
    position: absolute;
    top: 22px;
    left: 28px;
    font-family: var(--prose);
    font-style: italic;
    font-size: 24px;
  }
  .doors {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 36px;
  }
  .door {
    width: 300px;
    height: 340px;
    border-radius: var(--r-door);
    background: var(--panel);
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    padding: 32px;
    gap: 8px;
  }
  .door:focus-visible {
    outline-offset: 4px;
  }
  .play {
    border: 2px solid var(--pc);
  }
  .create {
    border: 1.5px solid var(--edge);
  }
  .glyph {
    font-size: 30px;
    line-height: 1;
  }
  .play .glyph {
    color: var(--pc);
  }
  .create .glyph {
    font-size: 28px;
    color: var(--ink2);
  }
  .title {
    font-family: var(--prose);
    font-size: 48px;
    line-height: 1;
  }
  .sub {
    font-size: 15px;
    color: var(--ink2);
  }
  .hint {
    position: absolute;
    bottom: 22px;
    left: 0;
    right: 0;
    text-align: center;
    font: 11px var(--mono);
    color: var(--muted);
  }
</style>
