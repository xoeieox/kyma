<script lang="ts">
  // Handoff §6.7: double-click anyone in a fight for their sheet. Their
  // numbers in this pack and every move they have, with what it rolls.
  import type { CardView } from '$lib/kyma/library';
  import type { Fighter } from '$lib/kyma/encounter';
  import Portrait from './Portrait.svelte';

  const { f, card, onclose }: { f: Fighter; card?: CardView; onclose: () => void } = $props();

  const s = $derived(f.entrant.sheet);
  const sign = (n: number) => (n >= 0 ? `+${n}` : `${n}`);
  const hostile = $derived(f.entrant.side === 'opposition');
</script>

<section class="sheet" class:hostile aria-label="{f.entrant.name}'s sheet">
  <header>
    {#if card}<Portrait {card} size={44} ring="1.5px solid var(--edge)" />{:else}<span class="initial">{f.entrant.name.trim()[0] ?? '?'}</span>{/if}
    <span class="who">
      <b>{f.entrant.name}</b>
      <span class="sub">{hostile ? 'Opposition' : 'Party'}{f.down ? ' · down' : ''}</span>
    </span>
    <button class="x" onclick={onclose} aria-label="Close the sheet">×</button>
  </header>
  <div class="stats">
    <span class="box"><span class="k">HP</span><b>{f.hp}/{s.hp}</b></span>
    <span class="box"><span class="k">AC</span><b>{s.ac}</b></span>
    <span class="box"><span class="k">Init</span><b>{f.entrant.initiative}</b><span class="k">{sign(s.init ?? 0)} agility</span></span>
  </div>
  <span class="k-label">Moves</span>
  <table>
    <thead><tr><th>Move</th><th>To hit</th><th>{s.actions.some((a) => a.amount < 0) ? 'Dmg / heal' : 'Damage'}</th><th>Reach</th></tr></thead>
    <tbody>
      {#each s.actions as a (a.name)}
        <tr>
          <td>{a.name}</td>
          <td>{a.amount < 0 ? '—' : `d20 ${sign(a.bonus)}`}</td>
          <td>{a.amount < 0 ? `heals ${a.dice || -a.amount}` : a.dice || a.amount}</td>
          <td>{a.reach}</td>
        </tr>
        {#if a.effect}
          <tr class="eff"><td colspan="4">{a.effect.name}: {a.effect.chance}% on a hit, +{a.effect.extra} damage</td></tr>
        {/if}
      {/each}
    </tbody>
  </table>
  {#if f.entrant.note}<p class="note">{f.entrant.note}</p>{/if}
  {#if card?.description}<p class="note desc">{card.description.slice(0, 400)}{card.description.length > 400 ? '…' : ''}</p>{/if}
</section>

<style>
  .sheet {
    background: var(--panel);
    border: 1.5px solid var(--pc);
    border-radius: 12px;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 9px;
  }
  .sheet.hostile {
    border-color: var(--hostile);
  }
  header {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .initial {
    width: 44px;
    height: 44px;
    border-radius: 50%;
    border: 1.5px solid var(--edge);
    display: grid;
    place-items: center;
    font: 600 17px var(--ui);
    background: var(--raise);
  }
  .who {
    flex: 1;
    display: flex;
    flex-direction: column;
  }
  .who b {
    font: 600 17px var(--ui);
    color: var(--pc);
  }
  .hostile .who b {
    color: var(--hostile);
  }
  .sub,
  .k {
    font: 10px var(--mono);
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.06em;
  }
  .x {
    background: none;
    border: none;
    font-size: 20px;
    color: var(--muted);
    cursor: pointer;
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 8px;
  }
  .box {
    background: var(--bg);
    border: 1px solid var(--line);
    border-radius: 6px;
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 4px 0 5px;
  }
  .box b {
    font: 700 18px var(--ui);
  }
  table {
    border-collapse: collapse;
    font: 12.5px var(--ui);
    width: 100%;
  }
  th {
    font: 10px var(--mono);
    color: var(--muted);
    text-transform: uppercase;
    text-align: left;
    padding: 0 6px 4px 0;
  }
  td {
    padding: 4px 6px 4px 0;
    border-top: 1px solid var(--line);
    color: var(--ink);
  }
  tr.eff td {
    border-top: none;
    padding-top: 0;
    color: var(--hostile);
    font-size: 11.5px;
  }
  .note {
    font: 12.5px var(--ui);
    color: var(--ink2);
    margin: 0;
  }
  .desc {
    color: var(--muted);
  }
</style>
