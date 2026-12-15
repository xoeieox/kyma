<script lang="ts">
  // What a card can do (Final VM Run slice 5): the abilities it carries
  // (`extensions.kyma.powers`) with what each needs, costs and allows. Opened
  // from the Reader. Adding, changing a rank or taking one off makes the card's
  // next version, as every other card edit does; "Ask Kyma" reads the card and
  // names abilities from the loaded packs that fit it, with the words of the
  // card that made it think so. Nothing is added until you add it.
  import { powerCardGet, powerCardSet, powerSuggest, type CardSheet, type Suggestion } from '$lib/kyma/powers';

  interface Props {
    id: string;
    name: string;
    onversion?: (cardId: string) => void;
  }

  let { id, name, onversion }: Props = $props();

  let sheet = $state<CardSheet | null>(null);
  let suggestions = $state<Suggestion[] | null>(null);
  let editing = $state(false);
  let err = $state('');
  let busy = $state(false);
  let pick = $state('');
  let rank = $state(1);

  $effect(() => {
    const at = id;
    powerCardGet(at)
      .then((s) => {
        if (at === id) {
          sheet = s;
          err = '';
        }
      })
      .catch((e) => {
        err = String(e);
      });
  });

  const chosen = $derived(sheet?.catalog.find((c) => c.id === pick) ?? null);
  const free = $derived(sheet ? sheet.catalog.filter((c) => !sheet!.abilities.some((a) => a.id === c.id)) : []);

  async function set(ability: string, to: number | null) {
    busy = true;
    try {
      const next = await powerCardSet(id, ability, to);
      sheet = next;
      suggestions = null;
      pick = '';
      err = '';
      if (next.id !== id) onversion?.(next.id);
    } catch (e) {
      err = String(e);
    }
    busy = false;
  }

  async function ask() {
    busy = true;
    try {
      suggestions = await powerSuggest(id);
      err = '';
    } catch (e) {
      err = String(e);
    }
    busy = false;
  }
</script>

<section class="abilities" aria-label="{name}'s abilities">
  <div class="top">
    <span class="k-label">What {name} can do</span>
    <button type="button" class="k-outline small" aria-label="{editing ? 'Stop editing' : 'Edit'} {name}'s abilities" aria-pressed={editing} onclick={() => (editing = !editing)}>{editing ? 'Done' : 'Edit'}</button>
  </div>
  {#if err}<p class="err" role="alert">{err}</p>{/if}
  {#if !sheet}
    <p class="muted">Looking…</p>
  {:else}
    {#if !sheet.abilities.length}
      <p class="muted">No abilities on the card yet.{#if !sheet.catalog.length} No ability pack is loaded.{/if}</p>
    {/if}
    <ul class="list">
      {#each sheet.abilities as a (a.id)}
        <li>
          <div class="head">
            <b>{a.label}</b> <span class="kind">{a.kind}</span>
            {#if a.rank_text}<span class="rank">{a.rank_text}</span>{/if}
            {#if !a.known}<span class="rank">its pack isn't loaded</span>{/if}
          </div>
          {#if a.meaning}<p class="meaning">{a.meaning}</p>{/if}
          {#if a.needs.length || a.costs.length || a.limit}
            <p class="detail">{[a.needs.length ? `Needs ${a.needs.join('; ')}.` : '', a.costs.length ? `Costs ${a.costs.join(' and ')}.` : '', a.limit ? `${a.limit}.` : ''].filter(Boolean).join(' ')}</p>
          {/if}
          {#if editing}
            <div class="acts">
              {#if sheet.catalog.find((c) => c.id === a.id)?.rated}
                {@const c = sheet.catalog.find((x) => x.id === a.id)!}
                <label>
                  Rank
                  <select aria-label="Rank of {a.label}" disabled={busy} value={a.rank} onchange={(e) => set(a.id, Number((e.currentTarget as HTMLSelectElement).value))}>
                    {#each Array.from({ length: c.top }, (_, i) => i + 1) as r (r)}<option value={r}>{c.steps[r - 1] ?? r} ({r})</option>{/each}
                  </select>
                </label>
              {/if}
              <button type="button" class="k-outline small" aria-label="Take {a.label} off {name}" disabled={busy} onclick={() => set(a.id, null)}>Take off</button>
            </div>
          {/if}
        </li>
      {/each}
    </ul>

    {#if editing}
      <div class="add">
        <label>
          Add
          <select aria-label="An ability from the loaded packs to give {name}" bind:value={pick}>
            <option value="">Choose…</option>
            {#each free as c (c.id)}<option value={c.id}>{c.label} ({c.kind})</option>{/each}
          </select>
        </label>
        {#if chosen?.rated}
          <label>
            Rank
            <select aria-label="Starting rank" bind:value={rank}>
              {#each Array.from({ length: chosen.top }, (_, i) => i + 1) as r (r)}<option value={r}>{chosen.steps[r - 1] ?? r} ({r})</option>{/each}
            </select>
          </label>
        {/if}
        <button type="button" class="k-outline small" aria-label="Give {name} the chosen ability" disabled={busy || !pick} onclick={() => set(pick, chosen?.rated ? rank : 1)}>Add</button>
        <button type="button" class="k-outline small" aria-label="Ask Kyma which abilities fit {name}" disabled={busy || !free.length} onclick={ask}>Ask Kyma</button>
      </div>
      {#if suggestions}
        {#if !suggestions.length}
          <p class="muted">Nothing in the loaded packs seems to fit what the card says. Add one yourself from the list.</p>
        {/if}
        <ul class="list">
          {#each suggestions as s (s.id)}
            <li>
              <b>{s.label}</b> <span class="kind">{s.kind}</span>
              <p class="detail">{s.because}</p>
              <button type="button" class="k-outline small" aria-label="Add {s.label} to {name}" disabled={busy} onclick={() => set(s.id, 1)}>Add</button>
            </li>
          {/each}
        </ul>
      {/if}
    {/if}
  {/if}
</section>

<style>
  .abilities {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 12px 0;
  }
  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .list li {
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 8px 10px;
  }
  .kind,
  .rank {
    font-size: 0.74rem;
    font-style: italic;
    opacity: 0.8;
  }
  .meaning,
  .detail {
    margin: 4px 0;
    opacity: 0.8;
  }
  .acts,
  .add {
    display: flex;
    gap: 8px;
    align-items: end;
    flex-wrap: wrap;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 0.8rem;
  }
  .small {
    padding: 2px 10px;
  }
  .err {
    color: var(--hostile);
  }
  .muted {
    opacity: 0.7;
  }
</style>
