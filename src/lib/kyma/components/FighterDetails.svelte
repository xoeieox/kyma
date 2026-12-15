<script lang="ts">
  // A wide column shows every fighter's details at once (D-155): each move
  // and what it rolls, the moves everyone has, conditions and the note.
  import type { Fighter } from '$lib/kyma/encounter';
  import { conditionWord } from '$lib/kyma/encounter';

  // `note` is off where the card already shows the note as its subtitle.
  const { f, note = true }: { f: Fighter; note?: boolean } = $props();
  const s = $derived(f.entrant.sheet);
  const sign = (n: number) => (n >= 0 ? `+${n}` : `${n}`);
</script>

<div class="det">
  <table>
    <thead><tr><th>Move</th><th>To hit</th><th>Dmg</th><th>Reach</th></tr></thead>
    <tbody>
      {#each s.actions as a (a.name)}
        <tr>
          <td>{a.name}</td>
          <td>{a.amount < 0 ? '—' : `d20 ${sign(a.bonus)}`}</td>
          <td>{a.amount < 0 ? `heals ${a.dice || -a.amount}` : a.dice || a.amount}</td>
          <td>{a.reach}</td>
        </tr>
        {#if a.effect}<tr class="eff"><td colspan="4">{a.effect.name}: {a.effect.chance}% on a hit, +{a.effect.extra}</td></tr>{/if}
      {/each}
    </tbody>
  </table>
  <span class="all">Everyone: Distract · Taunt · Trick · Demand surrender · Attempt</span>
  {#if f.conditions.length}<span class="cond">{f.conditions.map(conditionWord).join(' · ')}</span>{/if}
  {#if note && f.entrant.note}<p class="note">{f.entrant.note}</p>{/if}
</div>

<style>
  .det {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  table {
    border-collapse: collapse;
    font: 11.5px var(--mono);
    width: 100%;
  }
  th {
    text-align: left;
    font-weight: 400;
    font-size: 9.5px;
    color: var(--muted);
    text-transform: uppercase;
  }
  td,
  th {
    padding: 2px 4px 2px 0;
  }
  .eff td,
  .all,
  .note {
    font: 11px var(--ui);
    color: var(--muted);
    margin: 0;
  }
  .cond {
    font: 600 11px var(--ui);
    color: var(--ink);
  }
</style>
