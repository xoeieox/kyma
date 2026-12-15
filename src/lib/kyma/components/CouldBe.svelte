<script lang="ts">
  // This could be… (B2, LORE-AND-WORLDS r2 §2): what a book names that could
  // be an asset of its own, with the entries each came from. Link (it's one
  // you have; pre-chosen when your library has that name), Grow (open Create
  // with the entries as its words) or Leave as lore. Nothing is automatic,
  // and rows stay offered until you choose. Ask Kyma reads the book for what
  // the quick read missed. Hidden when the book names nothing.
  import { goto } from '$app/navigation';
  import { couldBe, growAsk, growHref, growLeave, growLink, growStart, GROW_WORDS, type CouldBe, type GrowKind } from '$lib/kyma/grow';
  import { loreLinkOptions, type About, type Owner } from '$lib/kyma/lore';

  const { owner, name }: { owner: Owner; name: string } = $props();

  let rows = $state<CouldBe[]>([]);
  let targets = $state<About[]>([]);
  let note = $state('');
  let busy = $state(false);
  let showLeft = $state(false);

  $effect(() => {
    const o = owner;
    couldBe(o)
      .then((r) => (rows = r))
      .catch((e) => (note = `✕ ${e}`));
    loreLinkOptions()
      .then((x) => (targets = x.targets))
      .catch(() => (targets = []));
  });

  const open = $derived(rows.filter((r) => r.state !== 'left'));
  const left = $derived(rows.filter((r) => r.state === 'left'));
  const groups = $derived(
    (Object.keys(GROW_WORDS) as GrowKind[]).map((k) => ({ kind: k, label: GROW_WORDS[k], list: open.filter((r) => r.kind === k) })).filter((g) => g.list.length)
  );
  const same = (k: GrowKind) => targets.filter((t) => t.kind === k);

  async function run(f: () => Promise<CouldBe[]>, done = '') {
    busy = true;
    note = '';
    try {
      rows = await f();
      note = done;
    } catch (e) {
      note = `✕ ${e}`;
    } finally {
      busy = false;
    }
  }

  const link = (r: CouldBe, t: About) => run(() => growLink(owner, r.name, t.kind, t.id), `${r.name}'s entries are now about ${t.name}.`);
  function linkPicked(r: CouldBe, ev: Event) {
    const select = ev.currentTarget as HTMLSelectElement;
    const t = targets.find((x) => `${x.kind}|${x.id}` === select.value);
    select.value = '';
    if (t) link(r, t);
  }
  const leave = (r: CouldBe, yes: boolean) => run(() => growLeave(owner, r.name, yes));
  const ask = () => run(() => growAsk(owner), 'Kyma read the book. New rows wait below; nothing changed.');

  async function grow(r: CouldBe) {
    busy = true;
    note = '';
    try {
      await goto(growHref(await growStart(owner, r.name)));
    } catch (e) {
      note = `✕ ${e}`;
      busy = false;
    }
  }

  const from = (r: CouldBe) => `${r.uids.length} ${r.uids.length === 1 ? 'entry' : 'entries'}`;
</script>

<section class="could" aria-label="What {name}'s lore could be">
  <div class="top">
    <span class="k-label">This could be…</span>
    <button aria-label="Ask Kyma what else the book could be" class="k-outline" onclick={ask} disabled={busy}>{busy ? 'Reading…' : 'Ask Kyma'}</button>
  </div>
  {#if !rows.length}
    <p class="muted">Nothing in this book reads as a person, place, item or creature yet. Ask Kyma to read it.</p>
  {/if}
  {#each groups as g (g.kind)}
    <p class="group">{g.label}</p>
    <ul>
      {#each g.list as r (r.name)}
        <li>
          <div class="what">
            <span class="name">{r.name}</span>
            <span class="from" title={r.titles.join(' · ')}>{from(r)}{r.by === 'kyma' ? ' · Kyma' : ''}</span>
          </div>
          {#if r.state === 'linked' && r.asset}
            <p class="state">Linked to {r.asset.name}.</p>
          {:else if r.state === 'grown' && r.asset}
            <p class="state">Grown: {r.asset.name}. Its entries are about it.</p>
          {:else if r.state === 'grown' && r.draft_id}
            <p class="state">
              In Create, not saved yet. <a aria-label="Open {r.name} in Create" href={growHref({ kind: 'character', id: r.draft_id })}>Open ▸</a>
            </p>
          {:else}
            {#if r.looks_like}<p class="state">Looks like <b>{r.looks_like.name}</b> (your library).</p>{/if}
            <div class="acts">
              {#if r.looks_like}
                {@const t = r.looks_like}
                <button aria-label="Link {r.name} to {t.name}" class="k-primary" onclick={() => link(r, t)} disabled={busy}>Link</button>
                <button aria-label="Grow {r.name} as a new one" class="k-outline" onclick={() => grow(r)} disabled={busy}>Not them: grow</button>
              {:else}
                <button aria-label="Grow {r.name} in Create" class="k-primary" onclick={() => grow(r)} disabled={busy}>Grow</button>
              {/if}
              {#if same(r.kind).length}
                <select aria-label="Link {r.name} to one in your library" onchange={(ev) => linkPicked(r, ev)} disabled={busy}>
                  <option value="">Link to…</option>
                  {#each same(r.kind) as t (t.id)}<option value="{t.kind}|{t.id}">{t.name}</option>{/each}
                </select>
              {/if}
              <button aria-label="Leave {r.name} as lore" class="k-outline" onclick={() => leave(r, true)} disabled={busy}>Leave as lore</button>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/each}
  {#if left.length}
    <button aria-label="Show what was left as lore" class="more" onclick={() => (showLeft = !showLeft)} aria-expanded={showLeft}>
      Left as lore · {left.length}
    </button>
    {#if showLeft}
      <ul>
        {#each left as r (r.name)}
          <li class="left">
            <span class="name">{r.name}</span>
            <button aria-label="Offer {r.name} again" class="k-outline" onclick={() => leave(r, false)} disabled={busy}>Offer again</button>
          </li>
        {/each}
      </ul>
    {/if}
  {/if}
  {#if note}<p class="muted" role="status">{note}</p>{/if}
</section>

<style>
  .could {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 8px 0 18px;
    font: 14px var(--ui);
    color: var(--ink);
  }
  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .muted,
  .state {
    margin: 0;
    color: var(--muted);
    font: 13px/1.45 var(--ui);
  }
  .group {
    margin: 6px 0 0;
    font-size: 12px;
    color: var(--muted);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    border-top: 1px solid var(--line);
  }
  li {
    border-bottom: 1px solid var(--line);
    padding: 6px 2px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  li.left {
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
  }
  .what {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }
  .name {
    font-weight: 600;
  }
  .from {
    color: var(--muted);
    font-size: 12px;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .more {
    align-self: flex-start;
    background: none;
    border: 0;
    padding: 0;
    color: var(--muted);
    font: 12px var(--ui);
    cursor: pointer;
  }
  select {
    font: inherit;
    font-size: 13px;
    color: var(--ink);
    background: var(--raise);
    border: 1px solid var(--edge);
    border-radius: 4px;
    padding: 3px 6px;
  }
</style>
