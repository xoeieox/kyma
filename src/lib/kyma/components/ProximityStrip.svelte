<script lang="ts" module>
  import type { CardView } from '$lib/kyma/library';

  export interface StripActor {
    id: string;
    name: string;
    card: CardView | undefined;
    /** Opposition in a fight: spikes. Allegiance never comes from position. */
    hostile?: boolean;
    down?: boolean;
    /** In a fight: health left, 0 to 1, and a condition to tag (encounter frames). */
    hp?: number;
    tag?: string;
  }
</script>

<script lang="ts">
  // Proximity strip (handoff "the novel primitive"): distance only. You sit
  // in the centre; others stand left or right in rank order by closeness,
  // x = centre + side × rank × 70px. Side means nothing. Click = target,
  // double-click = their card in the party panel. With no engine yet, each
  // cast member keeps the side and rank their place in the cast gives them.
  import Portrait from './Portrait.svelte';

  const {
    you,
    others,
    target,
    speaking,
    turn = null,
    mine = null,
    ontarget,
    onsheet
  }: {
    you: string;
    others: StripActor[];
    target: string | null;
    /** Whoever is replying right now gets the turn marker. */
    speaking: string | null;
    /** In a fight, whose turn it is: an id, or 'you'. The ▼ sits over them. */
    turn?: string | null;
    /** In a fight, your own health bar and condition. */
    mine?: { hp: number; tag?: string } | null;
    ontarget: (id: string | null) => void;
    onsheet: (id: string) => void;
  } = $props();

  const W = 560;
  const C = W / 2;

  const placed = $derived(
    others.map((a, i) => {
      const side = i % 2 === 0 ? 1 : -1;
      const rank = Math.floor(i / 2) + 1;
      return { ...a, x: C + side * rank * 70 - 32, d: rank === 1 ? 32 : 26 };
    })
  );
</script>

<div class="strip" style:width="{W}px" role="group" aria-label="Who's here, by distance">
  <button
    class="actor you"
    style:left="{C - 32}px"
    onclick={() => ontarget(null)}
    aria-label="{you} (you)"
  >
    <span class="turn" aria-hidden="true" style:opacity={turn === 'you' ? 1 : 0}>▼</span>
    <span class="face" style:width="42px" style:height="42px">
      <span class="initial" style:font-size="16px">{you.trim()[0] ?? '?'}</span>
    </span>
    <span class="name">You</span>
    {#if mine}{@render vitals(mine.hp, mine.tag, false)}{/if}
  </button>
  {#each placed as a (a.id)}
    <button
      class="actor"
      class:targeted={target === a.id}
      class:down={a.down}
      style:left="{a.x}px"
      onclick={() => ontarget(target === a.id ? null : a.id)}
      ondblclick={() => onsheet(a.id)}
      aria-pressed={target === a.id}
      aria-label={a.name}
      title={target === a.id
        ? `Talking to ${a.name}. Click to stop`
        : `Click to speak to ${a.name}. Double-click for their card`}
    >
      <span class="turn" class:hostile={a.hostile} aria-hidden="true" style:opacity={(turn ? turn === a.id : speaking === a.id) ? 1 : 0}>▼</span>
      <span class="face" class:spiked={a.hostile} style:width="{a.d}px" style:height="{a.d}px">
        {#if a.hostile}<span class="spike" aria-hidden="true"></span>{/if}
        {#if a.card}
          <Portrait card={a.card} size={a.d} ring="1px solid var(--edge)" />
        {:else}
          <span class="initial">{a.name.trim()[0] ?? '?'}</span>
        {/if}
      </span>
      <span class="name">{a.name}</span>
      {#if a.hp !== undefined}{@render vitals(a.hp, a.tag, !!a.hostile)}{/if}
    </button>
  {/each}
</div>

{#snippet vitals(hp: number, tag: string | undefined, hostile: boolean)}
  <span class="hp" class:hostile aria-hidden="true"><span style:width="{Math.round(Math.max(0, Math.min(1, hp)) * 100)}%"></span></span>
  {#if tag}<span class="tag">{tag}</span>{/if}
{/snippet}

<style>
  .turn.hostile {
    color: var(--hostile);
  }
  .face.spiked {
    position: relative;
  }
  .spike {
    position: absolute;
    inset: -5px;
    background: var(--hostile);
    clip-path: var(--spike);
  }
  .spiked > :global(:not(.spike)) {
    position: relative;
    box-shadow: 0 0 0 2px var(--bg);
    border-radius: 50%;
  }
  .spiked > .initial {
    width: 100%;
    height: 100%;
    display: grid;
    place-items: center;
    background: var(--raise);
  }
  .actor.down {
    opacity: 0.45;
  }
  .hp {
    width: 26px;
    height: 3px;
    border-radius: 2px;
    background: var(--line);
    overflow: hidden;
  }
  .hp > span {
    display: block;
    height: 100%;
    background: var(--hp);
  }
  .tag {
    font: 10px var(--mono);
    color: var(--muted);
    border: 1px solid var(--edge);
    border-radius: 999px;
    padding: 0 5px;
    line-height: 14px;
    white-space: nowrap;
  }
  .strip {
    position: relative;
    height: 112px;
    flex: none;
    margin: 4px 0 6px;
    max-width: 100%;
  }
  .actor {
    position: absolute;
    bottom: 2px;
    width: 64px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 3px;
    transition: left var(--dur-strip) var(--ease-settle), opacity 0.7s ease-out;
    text-align: center !important;
  }
  .turn {
    font-size: 10px;
    line-height: 1;
    color: var(--pc);
    transition: opacity 0.4s;
  }
  .face {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 50%;
    transition: width var(--dur-strip) var(--ease-settle), height var(--dur-strip) var(--ease-settle);
  }
  .you .face {
    border: 2.5px solid var(--pc);
    background: var(--raise);
  }
  .initial {
    font-family: var(--prose);
    color: var(--muted);
  }
  .actor:not(.you) .face:has(.initial) {
    border: 1px solid var(--edge);
    background: var(--raise);
  }
  .targeted .face {
    outline: 2px dashed var(--focus);
    outline-offset: 3px;
  }
  .name {
    font-size: 11.5px;
    color: var(--muted);
    white-space: nowrap;
    max-width: 64px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .you .name {
    color: var(--pc);
    font-weight: 700;
  }
  .targeted .name {
    color: var(--ink);
    font-weight: 700;
  }
  @media (prefers-reduced-motion: reduce) {
    .actor,
    .face {
      transition: none;
    }
  }
</style>
