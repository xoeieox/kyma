<script lang="ts">
  // Handoff §6.5 card anatomy, the same for party and opposition: face, name,
  // sub-line, status chip; one row per pool; three stat boxes; one line.
  // Click = target (or open its numbers before a fight), double-click = sheet.
  import type { CardView } from '$lib/kyma/library';
  import Portrait from './Portrait.svelte';

  const {
    name,
    sub = '',
    card,
    hostile = false,
    you = false,
    turn = false,
    down = false,
    selected = false,
    targeted = false,
    hp,
    max,
    rough = null,
    stats,
    line = null,
    status = null,
    onclick,
    ondblclick,
    children
  }: {
    name: string;
    sub?: string;
    card?: CardView;
    hostile?: boolean;
    you?: boolean;
    turn?: boolean;
    down?: boolean;
    selected?: boolean;
    targeted?: boolean;
    hp: number;
    max: number;
    /** Shown instead of exact numbers (a foe's HP as the party judges it). */
    rough?: string | null;
    stats: { label: string; value: string }[];
    line?: { k: string; v: string } | null;
    status?: string | null;
    onclick?: () => void;
    ondblclick?: () => void;
    children?: import('svelte').Snippet;
  } = $props();

  const pct = $derived(Math.max(0, Math.min(100, (hp / (max || 1)) * 100)));
</script>

<div class="card" class:hostile class:turn class:down class:selected class:targeted>
  <button aria-label={name} class="head" {onclick} {ondblclick} aria-pressed={targeted || selected} title={`${name}${turn ? ' · their turn' : ''}`}>
    <span class="face" class:spiked={hostile}>
      {#if hostile}<span class="spike" aria-hidden="true"></span>{/if}
      {#if card}<Portrait {card} size={32} ring="1.5px solid var(--edge)" />{:else}<span class="initial">{name.trim()[0] ?? '?'}</span>{/if}
    </span>
    <span class="who">
      <b class="nm" class:you>{name}{#if turn}<span class="mark" aria-label="their turn"> ▼</span>{/if}</b>
      {#if sub}<span class="sub">{sub}</span>{/if}
    </span>
    {#if down}<span class="chip">down</span>{:else if status}<span class="chip">{status}</span>{/if}
  </button>
  <div class="pool">
    <span class="pk">HP</span>
    <span class="track" class:unknown={rough === '?'} role="meter" aria-label="{name} health" aria-valuemin={0} aria-valuemax={max} aria-valuenow={hp}>
      {#if rough !== '?'}<span class="fill" style:width="{pct}%"></span>{/if}
    </span>
    <span class="pv">{rough ?? `${hp}/${max}`}</span>
  </div>
  <div class="stats">
    {#each stats as s (s.label)}
      <span class="box"><span class="sk">{s.label}</span><b class="sv">{s.value}</b></span>
    {/each}
  </div>
  {#if line}<span class="line"><span class="lk">{line.k}</span> {line.v}</span>{/if}
  {@render children?.()}
</div>

<style>
  .card {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 10px 10px 9px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    transition: border-color var(--dur-state, 0.2s), opacity 0.4s;
  }
  .card.turn {
    border-color: var(--pc);
    box-shadow: 0 0 0 1px var(--pc);
  }
  .card.hostile.turn {
    border-color: var(--hostile);
    box-shadow: 0 0 0 1px var(--hostile);
  }
  .card.targeted {
    outline: 2px dashed var(--focus);
    outline-offset: 2px;
  }
  .card.selected {
    border-color: var(--ink2);
  }
  .card.down {
    opacity: 0.55;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 9px;
    background: none;
    border: none;
    padding: 0;
    cursor: pointer;
    text-align: left;
    color: inherit;
    width: 100%;
  }
  .face {
    position: relative;
    width: 32px;
    height: 32px;
    flex: none;
    display: grid;
    place-items: center;
  }
  .initial {
    width: 32px;
    height: 32px;
    border-radius: 50%;
    border: 1.5px solid var(--edge);
    display: grid;
    place-items: center;
    font: 600 13px var(--ui);
    background: var(--raise);
    color: var(--ink2);
  }
  .spike {
    position: absolute;
    inset: -6px;
    background: var(--hostile);
    clip-path: var(--spike);
  }
  .spiked :global(> :not(.spike)) {
    position: relative;
    box-shadow: 0 0 0 2px var(--bg);
    border-radius: 50%;
  }
  .who {
    display: flex;
    flex-direction: column;
    min-width: 0;
    flex: 1;
  }
  .nm {
    font: 600 14px var(--ui);
    color: var(--ink);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .nm.you {
    color: var(--pc);
  }
  .hostile .nm {
    color: var(--hostile);
  }
  .mark {
    font-size: 10px;
    color: var(--pc);
  }
  .hostile .mark {
    color: var(--hostile);
  }
  .sub {
    font: 11.5px var(--ui);
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chip {
    font: 9.5px var(--mono);
    border: 1.5px solid var(--edge);
    border-radius: 999px;
    padding: 1px 7px;
    color: var(--ink2);
    flex: none;
  }
  .pool {
    display: grid;
    grid-template-columns: 26px 1fr auto;
    align-items: center;
    gap: 8px;
  }
  .pk,
  .sk,
  .lk {
    font: 10px var(--mono);
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.06em;
  }
  .track {
    height: 6px;
    border-radius: 3px;
    background: var(--line);
    overflow: hidden;
  }
  .track.unknown {
    background: none;
    border: 1px dashed var(--edge);
  }
  .fill {
    display: block;
    height: 100%;
    background: var(--hp);
    transition: width 0.6s var(--ease-settle);
  }
  .pv {
    font: 11px var(--mono);
    color: var(--ink2);
    min-width: 34px;
    text-align: right;
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 6px;
  }
  .box {
    background: var(--bg);
    border: 1px solid var(--line);
    border-radius: 6px;
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 3px 0 4px;
  }
  .sk {
    font-size: 9.5px;
  }
  .sv {
    font: 700 16px var(--ui);
    color: var(--ink);
  }
  .line {
    font: 12px var(--ui);
    color: var(--ink2);
  }
</style>
