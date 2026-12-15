<script lang="ts">
  // Handoff §6 right column: the opposition, on the right even when you run
  // them (D-062). Before a fight, Kyma reads the story and suggests who's
  // against you; you accept, edit, ask for others, or pick from your roster.
  import { draft as keep } from '$lib/kyma/drafts';
  import type { Fight } from '$lib/kyma/fight.svelte';
  import { threat, roughly } from '$lib/kyma/fight.svelte';
  import type { CombatSheet, Monster } from '$lib/kyma/encounter';
  import CombatCard from './CombatCard.svelte';
  import SheetEditor from './SheetEditor.svelte';
  import FullSheet from './FullSheet.svelte';
  import FighterDetails from './FighterDetails.svelte';
  import TableRules from './TableRules.svelte';
  import { conditionWord } from '$lib/kyma/encounter';

  const {
    fight,
    target,
    ontarget
  }: {
    fight: Fight;
    target: string | null;
    ontarget: (id: string | null) => void;
  } = $props();

  let wish = $state('');
  const sign = (n: number) => (n >= 0 ? `+${n}` : `${n}`);
  const stats = (s: CombatSheet, init: string, exact: boolean) => [
    { label: 'AC', value: exact ? String(s.ac) : '?' },
    { label: 'Init', value: init },
    { label: 'Threat', value: threat(s) }
  ];
  const ask = () => {
    fight.draft(wish, false);
    wish = '';
  };
  const known = $derived(fight.mons.here.length + fight.mons.saved.length + fight.kinds.length);
</script>

{#snippet roster(list: Monster[], here: boolean)}
  {#each list as m (m.id)}
    <div class="mon">
      <span class="mn"><b>{m.name}</b> <span class="num">HP {m.sheet.hp} · AC {m.sheet.ac}</span></span>
      <button aria-label="Add {m.name}" class="lk" onclick={() => fight.add(m)}>+ Add</button>
      <button aria-label="{here ? 'Save' : 'Unsave'} {m.name}" class="lk" onclick={() => fight.keepSaved(m)} disabled={fight.busy}>{here ? (m.saved ? 'Saved ✓' : 'Save') : 'Unsave'}</button>
      {#if here && !m.saved}<button class="lk" onclick={() => fight.forget(m)} disabled={fight.busy} aria-label="Forget {m.name}">×</button>{/if}
    </div>
  {/each}
{/snippet}

<div class="col">
  {#if fight.active}
    <button aria-label="Widen or narrow the opposition column" type="button" class="k-label head" onclick={() => (fight.wide.opposition = !fight.wide.opposition)} aria-expanded={fight.wide.opposition} title={fight.wide.opposition ? 'Narrow the column' : 'Widen: every fighter\'s details at once'}><span aria-hidden="true">{fight.wide.opposition ? '›' : '‹'}</span> Opposition{fight.st?.dm ? ' · you run them' : ''}</button>
  {:else}
    <span class="k-label">Opposition{fight.st?.dm ? ' · you run them' : ''}</span>
  {/if}
  {#if fight.active}
    {@const dm = !!fight.st?.dm}
    {@const open = fight.foes.find((f) => f.entrant.id === fight.sheetOf)}
    {#if open && !fight.wide.opposition}<FullSheet f={open} onclose={() => (fight.sheetOf = null)} />{/if}
    {#each fight.foes as f (f.entrant.id)}
      {@const meant = fight.intentOf(f.entrant.id)}
      <CombatCard
        name={f.entrant.name}
        sub={f.entrant.note ?? ''}
        hostile
        turn={fight.marked === f.entrant.id}
        down={f.down}
        targeted={target === f.entrant.id}
        hp={f.hp}
        max={f.entrant.sheet.hp}
        rough={dm ? null : roughly(f.hp, f.entrant.sheet.hp)}
        status={f.conditions.length ? f.conditions.map(conditionWord).join(', ') : null}
        stats={stats(f.entrant.sheet, String(f.entrant.initiative), dm)}
        line={meant?.line ? { k: 'Means to', v: meant.line } : dm ? { k: 'Moves', v: f.entrant.sheet.actions.map((a) => a.name).join(' · ') } : null}
        onclick={() => ontarget(target === f.entrant.id ? null : f.entrant.id)}
        ondblclick={() => (fight.sheetOf = fight.sheetOf === f.entrant.id ? null : f.entrant.id)}
      >
        {#if dm && !f.down}
          <label class="kp" title="Kyma decides this one's moves each round; you can still say ((Kyma, run …)) or take it back">
            <input aria-label="Kyma plays {f.entrant.name}" type="checkbox" checked={!!f.entrant.kyma} disabled={fight.busy} onchange={(e) => fight.hand(f.entrant.id, e.currentTarget.checked)} />
            Kyma plays it
          </label>
        {/if}
        {#if fight.wide.opposition}<FighterDetails {f} note={false} />{/if}
      </CombatCard>
    {/each}
    <button aria-label="End the fight" class="lk end" onclick={fight.stop} disabled={fight.busy}>End the fight</button>
  {:else}
    {#each fight.lineup as m, i (i)}
      <CombatCard
        name={m.name}
        sub={m.note}
        hostile
        selected={fight.editing === `foe:${i}`}
        hp={m.sheet.hp}
        max={m.sheet.hp}
        stats={stats(m.sheet, sign(m.sheet.init ?? 0), true)}
        line={{ k: 'Moves', v: m.sheet.actions.map((a) => a.name).join(' · ') }}
        onclick={() => (fight.editing = fight.editing === `foe:${i}` ? null : `foe:${i}`)}
      >
        {#if fight.editing === `foe:${i}`}
          <SheetEditor bind:sheet={m.sheet} heals={false} who={m.name} />
          <button aria-label="Take {m.name} out of the fight" class="lk" onclick={() => fight.drop(i)}>Take out of the fight</button>
        {/if}
      </CombatCard>
    {/each}

    {#if fight.drafting}
      <p class="note">Kyma is reading the story for who's against you…</p>
    {/if}
    {#each fight.drafts as d, i (i)}
      <div class="draft">
        <span class="k-label">Kyma suggests · change anything, then accept</span>
        <input class="name" bind:value={d.name} placeholder="Name" aria-label="Suggested foe {i + 1} name" />
        <SheetEditor bind:sheet={d.sheet} heals={false} who="Suggested foe {i + 1}" />
        <textarea bind:value={d.note} rows="2" placeholder="What it is and how it fights. The model hears this; the engine uses the numbers." aria-label="Suggested foe {i + 1} note"></textarea>
        <div class="row">
          <button aria-label="Accept suggested foe {i + 1}" class="k-primary" onclick={() => fight.accept(i)} disabled={fight.busy || !d.name.trim() || !d.sheet.actions.length}>Accept</button>
          <button aria-label="Set aside suggested foe {i + 1}" class="lk" onclick={() => fight.setAside(i)}>Set aside</button>
        </div>
      </div>
    {/each}

    <form class="ask" onsubmit={(e) => { e.preventDefault(); ask(); }}>
      <input bind:value={wish} use:keep={{ key: `fight-wish:${fight.sessionId}`, value: wish }} placeholder="Tell Kyma who else: a huge poisonous spider" aria-label="Tell Kyma who to add" />
      <button aria-label="Add or suggest a foe" class="k-primary" disabled={fight.drafting}>{wish.trim() ? 'Add' : 'Suggest'}</button>
    </form>
    <div class="row links">
      {#if known}<button aria-label="Kyma picks from my monsters" class="lk" onclick={() => fight.draft('', true)} disabled={fight.drafting}>Kyma picks from my monsters</button>{/if}
      <button aria-label="Write my own foe" class="lk" onclick={fight.blank}>Write my own</button>
    </div>
    {#if known}
      <details>
        <summary aria-label="My monsters">My monsters ({known})</summary>
        {#if fight.kinds.length}
          <span class="k-label">My kinds · each Add places one more</span>
          {#each fight.kinds as k (k.id)}
            <div class="mon">
              <span class="mn"><b>{k.name}</b>{#if k.extends}<span class="num"> · variant</span>{/if}</span>
              <button aria-label="Add a {k.name}" class="lk" onclick={() => fight.placeKind(k)} disabled={fight.busy}>+ Add</button>
            </div>
          {/each}
        {/if}
        {#if fight.mons.here.length}<span class="k-label">Made in this session</span>{@render roster(fight.mons.here, true)}{/if}
        {#if fight.mons.saved.length}<span class="k-label">Saved</span>{@render roster(fight.mons.saved, false)}{/if}
      </details>
    {/if}

    <TableRules {fight} />
    {#if fight.hurt}
      <button aria-label="Rest the party" class="lk" onclick={fight.rest} disabled={fight.busy} title="Everyone from the last fight mends: HP and wounds">Rest the party (hurt from the last fight)</button>
    {/if}

    <div class="go">
      <label class="dm"><input aria-label="I'm the DM: I run the opposition" type="checkbox" bind:checked={fight.asDm} /> I'm the DM: I run the opposition</label>
      <div class="row">
        <button aria-label="Roll initiative" class="k-primary begin" onclick={fight.begin} disabled={fight.busy || !fight.lineup.length}>Roll initiative ▸</button>
        <button aria-label="Not now: close the fight setup" class="lk" onclick={() => fight.closeSetup()}>Not now</button>
      </div>
      {#if !fight.lineup.length}<span class="note">Accept someone to fight first.</span>{/if}
    </div>
  {/if}
</div>

<style>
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
  .kp {
    display: flex;
    gap: 6px;
    align-items: center;
    font: 12px var(--ui);
    color: var(--ink2);
  }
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
  .num {
    font: 12px var(--ui);
    color: var(--muted);
    margin: 0;
  }
  .draft {
    border: 1.5px dashed var(--hostile);
    border-radius: 10px;
    padding: 9px 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    background: var(--panel);
  }
  input,
  textarea {
    font: 12.5px var(--ui);
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--raise);
    color: var(--ink);
    padding: 4px 6px;
    min-width: 0;
  }
  .name {
    font-weight: 600;
    color: var(--hostile);
  }
  textarea {
    resize: vertical;
  }
  .ask {
    display: flex;
    gap: 6px;
  }
  .ask input {
    flex: 1;
  }
  .row {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .col :global(.k-primary) {
    padding: 4px 14px;
    white-space: nowrap;
  }
  .lk {
    background: none;
    border: none;
    color: var(--kyma);
    cursor: pointer;
    font: 12.5px var(--ui);
    padding: 2px 4px;
    text-align: left;
  }
  .end {
    color: var(--hostile);
    align-self: flex-start;
  }
  details {
    font: 12.5px var(--ui);
    color: var(--ink2);
  }
  summary {
    cursor: pointer;
    color: var(--kyma);
    margin-bottom: 6px;
  }
  .mon {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .mn {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .go {
    position: sticky;
    bottom: 0;
    background: var(--bg);
    border-top: 1px solid var(--line);
    padding: 10px 0 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .dm {
    font: 12.5px var(--ui);
    color: var(--ink2);
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .begin {
    background: var(--hostile) !important;
    border-color: var(--hostile) !important;
  }
</style>
