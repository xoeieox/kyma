<script lang="ts">
  // The combat log (r1 §5, D-155): left column, under the party. What
  // everyone means to do this round, then one line per action, newest round
  // first, so you don't have to read the chat to follow the fight. Click a
  // line to find its roll card in the chat.
  import type { Fight } from '$lib/kyma/fight.svelte';
  import type { LogRow } from '$lib/kyma/encounter';

  const { fight, onjump }: { fight: Fight; onjump: (id: string) => void } = $props();

  const rounds = $derived.by(() => {
    const by = new Map<number, LogRow[]>();
    for (const r of fight.view?.log ?? []) by.set(r.round, [...(by.get(r.round) ?? []), r]);
    return [...by.entries()].sort((a, b) => b[0] - a[0]);
  });
  const intents = $derived(fight.view?.intents ?? []);
  const MARK: Record<string, string> = { act: '⚔', social: '✦', attempt: '⚄', hold: '⛨', stale: '⏸', start: '▶', end: '■', hand: '⇄', chosen: '›', declare: '·', move: '→' };
</script>

<section class="clog" aria-label="Combat log">
  <span class="k-label">Combat log</span>
  {#if fight.active && intents.length}
    <div class="intents" aria-label="This round's intents">
      <span class="rh">Round {fight.st?.round} · what they mean to do</span>
      {#each intents as i (i.actor)}
        <p class="intent" class:hostile={i.side === 'opposition'} class:yours={i.yours}>
          <b>{i.yours ? `${i.name} (you)` : i.name}</b> {i.line || i.kind}{#if i.reason}<span class="why">&nbsp;· {i.reason}</span>{/if}{#if i.pick}<span class="why">&nbsp;· engine pick</span>{/if}
        </p>
      {/each}
      {#if fight.view?.stale}<p class="stale" role="status">⏸ {fight.view.stale}</p>{/if}
    </div>
  {/if}
  {#each rounds as [round, rows] (round)}
    <div class="round">
      <span class="rh">Round {round}</span>
      {#each rows as r, k (r.id + k)}
        <button aria-label="Show in the chat: {r.text}" type="button" class="row {r.kind}" onclick={() => onjump(r.id)} title={r.note || 'Show it in the chat'}>
          <span class="mk" aria-hidden="true">{MARK[r.kind] ?? '·'}</span>
          <span class="tx">{r.text}{#if r.note}<span class="note">{r.note}</span>{/if}</span>
        </button>
      {/each}
    </div>
  {:else}
    <p class="empty">Each action shows here as it settles.</p>
  {/each}
</section>

<style>
  .clog {
    display: flex;
    flex-direction: column;
    gap: 8px;
    border-top: 1px solid var(--line);
    padding-top: 10px;
  }
  .rh {
    font: 10px var(--mono);
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.06em;
  }
  .intents,
  .round {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .intents {
    border: 1px dashed var(--edge);
    border-radius: 8px;
    padding: 6px 8px;
  }
  .intent,
  .stale,
  .empty {
    margin: 0;
    font: 12px/1.35 var(--ui);
    color: var(--ink2);
  }
  .intent b {
    color: var(--pc);
    font-weight: 600;
  }
  .intent.hostile b {
    color: var(--hostile);
  }
  .why,
  .note {
    color: var(--muted);
  }
  .stale {
    color: var(--ink);
    font-weight: 600;
  }
  .row {
    display: flex;
    gap: 6px;
    align-items: baseline;
    text-align: left;
    background: none;
    border: none;
    border-radius: 6px;
    padding: 2px 4px;
    font: 11.5px/1.35 var(--mono);
    color: var(--ink);
    cursor: pointer;
  }
  .row:hover,
  .row:focus-visible {
    background: var(--raise);
  }
  .row .mk {
    color: var(--muted);
    flex: none;
    width: 1em;
  }
  .row.declare,
  .row.chosen,
  .row.hand {
    color: var(--muted);
  }
  .row.stale,
  .row.end {
    font-weight: 600;
  }
  .note {
    display: block;
    font-size: 10.5px;
  }
</style>
