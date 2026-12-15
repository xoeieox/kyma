<script lang="ts">
  // Handoff §6 left column: the party. Before a fight, click someone to set
  // their numbers (or have Kyma read their card). In a fight, click = target;
  // ▼ and the outline mark whose turn it is.
  import type { CardView } from '$lib/kyma/library';
  import type { Fight } from '$lib/kyma/fight.svelte';
  import type { CombatSheet } from '$lib/kyma/encounter';
  import CombatCard from './CombatCard.svelte';
  import SheetEditor from './SheetEditor.svelte';
  import Limits from './Limits.svelte';
  import FullSheet from './FullSheet.svelte';
  import FighterDetails from './FighterDetails.svelte';
  import CombatLog from './CombatLog.svelte';
  import { conditionWord } from '$lib/kyma/encounter';

  const {
    fight,
    cardOf,
    target,
    ontarget,
    onjump
  }: {
    fight: Fight;
    cardOf: (id: string) => CardView | undefined;
    target: string | null;
    ontarget: (id: string | null) => void;
    onjump: (id: string) => void;
  } = $props();

  const sign = (n: number) => (n >= 0 ? `+${n}` : `${n}`);
  const hit = (s: CombatSheet) => sign(Math.max(0, ...s.actions.filter((a) => a.amount >= 0).map((a) => a.bonus)));
  const moves = (s: CombatSheet) => s.actions.map((a) => a.name).join(' · ');
  const isYou = (id: string) => id === fight.view?.player_id;
  const src = (s: string | null) => (s === 'kyma' ? 'from card' : s === 'desk' ? 'by hand' : 'plain default');
</script>

<div class="col">
  {#if fight.active}
    <button aria-label="Widen or narrow the party column" type="button" class="k-label head" onclick={() => (fight.wide.party = !fight.wide.party)} aria-expanded={fight.wide.party} title={fight.wide.party ? 'Narrow the column' : 'Widen: every fighter\'s details at once'}>Party <span aria-hidden="true">{fight.wide.party ? '‹' : '›'}</span></button>
  {:else}
    <span class="k-label">Party</span>
  {/if}
  {#if fight.active}
    {@const open = fight.party.find((f) => f.entrant.id === fight.sheetOf)}
    {#if open && !fight.wide.party}<FullSheet f={open} card={cardOf(open.entrant.id)} onclose={() => (fight.sheetOf = null)} />{/if}
    {#each fight.party as f (f.entrant.id)}
      {@const meant = fight.intentOf(f.entrant.id)}
      <CombatCard
        name={f.entrant.name}
        sub={isYou(f.entrant.id) ? 'you' : 'with you'}
        card={cardOf(f.entrant.id)}
        you={isYou(f.entrant.id)}
        turn={fight.marked === f.entrant.id}
        down={f.down}
        targeted={target === f.entrant.id}
        hp={f.hp}
        max={f.entrant.sheet.hp}
        status={f.conditions.length ? f.conditions.map(conditionWord).join(', ') : null}
        stats={[
          { label: 'AC', value: String(f.entrant.sheet.ac) },
          { label: 'Init', value: String(f.entrant.initiative) },
          { label: 'Hit', value: hit(f.entrant.sheet) }
        ]}
        line={meant?.line ? { k: 'Means to', v: meant.line } : { k: 'Moves', v: moves(f.entrant.sheet) }}
        onclick={() => ontarget(target === f.entrant.id ? null : f.entrant.id)}
        ondblclick={() => (fight.sheetOf = fight.sheetOf === f.entrant.id ? null : f.entrant.id)}
      >
        {#if fight.wide.party}<FighterDetails {f} />{/if}
      </CombatCard>
    {/each}
    <CombatLog {fight} {onjump} />
  {:else if fight.view}
    {#if fight.plain.length && !fight.reading.length}
      <p class="note">
        {fight.plain.map((c) => c.name).join(', ')} {fight.plain.length === 1 ? 'has' : 'have'} no numbers yet.
        <button aria-label="Read their cards for numbers" class="lk" onclick={() => fight.convert()} disabled={fight.converting}>{fight.converting ? 'Reading their cards…' : 'Read their cards'}</button>
      </p>
    {/if}
    {#each fight.view.candidates as c (c.id)}
      {@const r = fight.reading.find((d) => d.id === c.id)}
      {@const s = r?.sheet ?? fight.sheets[c.id] ?? c.sheet}
      <CombatCard
        name={c.name}
        sub={`${isYou(c.id) ? 'you · ' : ''}${r ? 'Kyma read the card' : src(c.source)}`}
        card={cardOf(c.id)}
        you={isYou(c.id)}
        selected={fight.editing === c.id || !!r}
        hp={s.hp}
        max={s.hp}
        stats={[
          { label: 'AC', value: String(s.ac) },
          { label: 'Init', value: sign(s.init ?? 0) },
          { label: 'Hit', value: hit(s) }
        ]}
        line={{ k: 'Moves', v: moves(s) }}
        onclick={() => (fight.editing = fight.editing === c.id ? null : c.id)}
      >
        {#if r}
          {#if r.why}<span class="why">{r.why}</span>{/if}
          <SheetEditor bind:sheet={r.sheet} who={c.name} />
          <div class="row">
            <button aria-label="Accept the sheet for {c.name}" class="k-primary" onclick={() => fight.take(r)} disabled={fight.busy}>Accept</button>
            <button aria-label="Skip the sheet for {c.name}" class="lk" onclick={() => fight.skip(r)}>Skip</button>
          </div>
        {:else if fight.editing === c.id && fight.sheets[c.id]}
          <SheetEditor bind:sheet={fight.sheets[c.id]} who={c.name} />
          <div class="row">
            <button aria-label="Save the sheet for {c.name}" class="k-primary" onclick={() => fight.saveSheet(c.id)} disabled={fight.busy}>Save</button>
            {#if c.id !== 'player'}<button aria-label="Read the card for {c.name}" class="lk" onclick={() => fight.convert([c.id])} disabled={fight.converting}>Read the card</button>{/if}
          </div>
        {/if}
      </CombatCard>
    {/each}
    <span class="foot">Click someone to set their numbers. The card itself never changes.</span>
  {/if}
  {#if fight.view?.limits.length}
    <details class="limits">
      <summary aria-label="On the table">On the table</summary>
      <Limits holds={fight.view.limits} compact />
    </details>
  {/if}
</div>

<style>
  .col {
    width: 100%;
    min-width: 272px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 6px 14px 20px;
  }
  .note,
  .foot,
  .why {
    font: 12px var(--ui);
    color: var(--muted);
    margin: 0;
  }
  .why {
    color: var(--ink2);
  }
  .row {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .row :global(.k-primary) {
    padding: 4px 14px;
  }
  .head {
    background: none;
    border: none;
    padding: 0;
    text-align: left;
    cursor: pointer;
  }
  .head span {
    color: var(--kyma);
  }
  .limits {
    font: 12px var(--ui);
    color: var(--ink2);
  }
  .limits summary {
    cursor: pointer;
    color: var(--kyma);
  }
  .lk {
    background: none;
    border: none;
    color: var(--kyma);
    cursor: pointer;
    font: 12.5px var(--ui);
    padding: 2px 4px;
  }
</style>
