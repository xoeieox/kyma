<script lang="ts">
  // Import check (Create handoff frame 1i, build plan r5 C3). Import is
  // instant (D-032): every card is already in the roster, and this is an
  // optional review. Checks are computed on the CPU. Each fix writes a child
  // version (the original file stays byte-identical) and Undo writes the next
  // one. Cards with nothing to look at skip themselves.
  import { onMount } from 'svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import DraftProfile from '$lib/kyma/components/create/DraftProfile.svelte';
  import KymaMark from '$lib/kyma/components/create/KymaMark.svelte';
  import { library } from '$lib/kyma/library-store.svelte';
  import * as api from '$lib/kyma/create/api';
  import type { CheckedCard, CheckId, CharacterFields, Limits, ImportCheck } from '$lib/kyma/create/contracts';
  import { emptyFields } from '$lib/kyma/create/contracts';
  import { lenoreChecks, lenoreFields } from '$lib/kyma/create/fixtures';
  import type { CardView } from '$lib/kyma/library';

  const fixture = page.url.searchParams.get('fixture');
  const ids = (page.url.searchParams.get('ids') ?? '').split(',').filter(Boolean);

  let items = $state<CheckedCard[]>([]);
  let index = $state(0);
  let filter = $state<'look' | 'all'>('look');
  let error = $state('');
  let loaded = $state(false);
  let suggesting = $state(false);
  let suggestWont = $state('');
  let suggestNever = $state('');
  let fixtureFix = $state<Record<string, unknown>>({});

  onMount(async () => {
    try {
      if (fixture) {
        items = [
          { ...lenoreChecks('ada', {}), name: 'Ada', open: 0 },
          { ...lenoreChecks('bram', {}), name: 'Bram', open: 0 },
          lenoreChecks('lenore', {}),
          { ...lenoreChecks('juno', {}), name: 'Juno' },
          { ...lenoreChecks('pell', {}), name: 'Pell' }
        ];
        index = 2;
      } else {
        await library.load();
        // The roster toast's "need a look" link has done its job once you're here.
        library.lookIds = [];
        items = await api.checkCards(ids);
        const first = items.findIndex((i) => i.open > 0);
        index = first < 0 ? 0 : first;
      }
    } catch (e) {
      error = String(e);
    } finally {
      loaded = true;
    }
  });

  const item = $derived(items[index] ?? null);
  const card = $derived<CardView | null>(item ? (library.cards.find((c) => c.id === item.current_id) ?? null) : null);
  const fields = $derived<CharacterFields>(
    fixture ? fixtureFields(fixtureFix) : card ? toFields(card, item) : emptyFields()
  );
  const look = $derived(item ? item.checks.filter((c) => c.level === 'look' || c.level === 'optional') : []);
  const openRows = $derived(look.filter((c) => !c.resolution));
  const rows = $derived(filter === 'look' ? look : (item?.checks ?? []));
  const nextUp = $derived(items.findIndex((x, i) => i > index && x.open > 0));
  const portraitSrc = $derived(card ? (library.portraits[card.id] ?? null) : null);

  function fixtureFields(fx: Record<string, unknown>): CharacterFields {
    const f = lenoreFields();
    if (fx['first-message']) f.first_mes = f.alternate_greetings[0];
    if (fx.tags) f.tags = ['gothic', 'slow-burn', 'lighthouse'];
    return f;
  }

  function toFields(c: CardView, it: CheckedCard): CharacterFields {
    // The Reader view promotes the first alternate into an empty first
    // message; the check shows the card as written until you fix it.
    const fm = it.checks.find((x) => x.id === 'first-message');
    const raw = !!fm && !(fm.resolution && 'use' in fm.resolution);
    const sug = it.checks.find((x) => x.id === 'limits')?.resolution?.suggested as Limits | undefined;
    const author = it.checks.find((x) => x.id === 'limits' && x.level === 'info')?.detail.limits as Limits | undefined;
    return {
      ...emptyFields(),
      ...c,
      first_mes: raw ? '' : c.first_mes,
      alternate_greetings: raw ? [c.first_mes, ...c.alternate_greetings].filter((g) => g.trim()) : c.alternate_greetings,
      tags: c.tags,
      limits: author ?? (sug ? { ...sug, declared: true, by: 'suggested' } : null),
      ties: [],
      uses: [],
      tagline: '',
      history: ''
    };
  }

  async function fix(check: CheckId, value: Record<string, unknown> | null) {
    if (!item) return;
    error = '';
    if (fixture) {
      const f = { ...fixtureFix };
      if (value) f[check] = value;
      else delete f[check];
      fixtureFix = f;
      items[index] = lenoreChecks('lenore', f);
      return;
    }
    try {
      const updated = await api.setFix(item.original_id, check, value);
      items[index] = updated;
      await library.load();
    } catch (e) {
      error = String(e);
    }
  }

  const split = (t: string) => t.split(/,|;|\band\b/i).map((x) => x.trim()).filter(Boolean);
  async function saveSuggestion() {
    const w = split(suggestWont);
    const n = split(suggestNever);
    if (!w.length && !n.length) return;
    await fix('limits', { suggested: { wontDo: w.length ? w : null, neverGoes: n.length ? n : null, declared: true, by: 'suggested' } });
    suggesting = false;
    suggestWont = suggestNever = '';
  }

  /** "The lamp room, after the storm…" → "The lamp room" for the button label. */
  function shortTitle(t: string) {
    const first = t.replace(/[*_"“”]/g, '').split(/[,.;:!?…—–]/)[0].trim();
    const words = first.split(/\s+/).slice(0, 5).join(' ');
    return words.length < first.length ? `${words}…` : words;
  }

  async function editAll() {
    if (!item || fixture) return;
    const d = await api.editCharacter(item.current_id).catch((e) => ((error = String(e)), null));
    if (d) goto(`/create/workbench?draft=${encodeURIComponent(d.id)}`);
  }

  function chipState(i: number) {
    const it = items[i];
    if (i === index) return 'current';
    if (it.open === 0) return 'done';
    return i < index ? 'done' : 'upcoming';
  }

  const glyph = (c: ImportCheck) => (c.resolution ? '✓' : c.level === 'look' ? '△' : c.level === 'optional' ? '○' : '·');
  const resolvedLine = (c: ImportCheck): string => {
    const r = c.resolution ?? {};
    if (c.id === 'first-message') return 'use' in r
        ? `Opening is now “${shortTitle(((c.detail.alternates as string[]) ?? [])[Number(r.use)] ?? '')}”. It stays an alternate too.`
        : 'Left empty.';
    if (c.id === 'tags') return 'split' in r ? `Split into ${(c.detail.split as string[]).length} tags.` : 'Left as it came.';
    if (c.id === 'limits') return 'suggested' in r ? 'Your suggested settings are on a new version, marked as suggested, not the author’s.' : 'Left undeclared. It reads “No consent declared”.';
    if (c.id === 'lorebook') return 'You can compile it later from the Workbench.';
    return '';
  };
  const done = $derived(!!item && openRows.length === 0);
</script>

<TopBar active="create" crumb={item ? `· Importing ${item.file}` : '· Import check'} />

{#if items.length > 1}
  <div class="queue" aria-label="Import queue">
    <span class="k-label">Import queue</span>
    <div class="queue-chips">
      {#each items as it, i (it.original_id)}
        {@const st = chipState(i)}
        <button aria-label="Import queue: {it.name}" class="qchip {st}" aria-current={i === index ? 'true' : undefined} onclick={(e) => {
            index = i;
            e.currentTarget.scrollIntoView({ block: 'nearest', inline: 'nearest' });
          }}>
          <span class="qi" aria-hidden="true">{it.name.trim()[0] ?? '?'}</span>
          {it.name}
          {#if st === 'done'}<span aria-label="checked">✓</span>{:else if st === 'current' && it.open}<span class="qn">{it.open}</span>{/if}
        </button>
      {/each}
    </div>
    <span class="queue-pos">{index + 1} of {items.length} · checked ones skip themselves</span>
    <button aria-label="Add the rest as they are" class="k-outline rest" onclick={() => goto('/play')}>Add the rest as they are</button>
  </div>
{/if}

<div class="wb">
  <div class="draft-col">
    <div class="bar">
      <a aria-label="Back to Play" class="back" href="/play">← Back to Play</a>
      <span class="spacer"></span>
      <button aria-label="Done importing" class="k-primary small" onclick={() => goto(`/play${item ? `?read=${encodeURIComponent(item.current_id)}` : ''}`)}>Done</button>
    </div>
    {#if error}<p class="error" role="alert">✕ {error}</p>{/if}
    {#if item}
      <div class="checks">
        <div class="checks-head">
          <span class="k-label">{openRows.length ? `Needs a look · ${openRows.length}` : 'All checked'}</span>
          <span class="checks-sub">from {item.file} · original kept</span>
        </div>
        {#each item.checks as c (c.id)}
          {#if c.level !== 'info' || c.id === 'limits'}
            <div class="check" class:done={!!c.resolution || c.level === 'info'}>
              <span class="g" aria-hidden="true">{c.level === 'info' ? '✓' : glyph(c)}</span>
              <span class="t">{c.message}</span>
            </div>
          {/if}
        {/each}
      </div>
      <DraftProfile {fields} provenance={{}} {portraitSrc} imported lorebook={card?.lorebook ?? (fixture ? { name: 'Northern light', entries: 12 } : null)} />
    {:else if loaded}
      <p class="empty">Nothing to check here.</p>
    {/if}
  </div>

  <div class="form-col">
    <div class="form-head">
      <KymaMark />
      <h1>Check what came in</h1>
      <span class="sub">fix anything you like, or leave it as it is</span>
      <span class="spacer"></span>
      <div class="k-seg filter" role="radiogroup" aria-label="Show">
        <button aria-label="Needs a look" role="radio" aria-checked={filter === 'look'} onclick={() => (filter = 'look')}>Needs a look · {openRows.length}</button>
        <button aria-label="All fields" role="radio" aria-checked={filter === 'all'} onclick={() => (filter = 'all')}>All fields</button>
      </div>
    </div>

    {#if item}
      <p class="lead">
        {item.name} came in whole. A few things could use a look, and none of them stop you playing {item.name}.
      </p>
      {#each rows as c (c.id)}
        <div class="crow">
          <div class="clabel">
            <b>{c.id === 'first-message' ? 'First message' : c.id === 'tags' ? 'Tags' : c.id === 'limits' ? 'Limits' : c.id === 'lorebook' ? 'Lorebook' : 'Creator'}</b>
            <span class="src">{c.id === 'first-message' ? 'card · first_mes' : c.id === 'tags' ? 'card · tags' : c.id === 'limits' ? (c.level === 'info' ? 'card · extensions.kyma' : 'not in card') : c.id === 'lorebook' ? 'card · character_book' : 'card · creator'}</span>
          </div>
          <div class="cbody">
            {#if c.id === 'first-message'}
              {@const alts = (c.detail.alternates as string[]).filter((a) => a.trim())}
              <div class="val" class:dashed={!c.resolution}>
                {#if c.resolution && 'use' in c.resolution}“{alts[Number(c.resolution.use)] ?? ''}”{:else}<i>(empty)</i>{/if}
              </div>
              {#if c.resolution}
                <p class="why">✓ {resolvedLine(c)}</p>
                <div class="acts"><button aria-label="Undo the {c.id} fix" class="act" onclick={() => fix('first-message', null)}>Undo</button></div>
              {:else}
                <p class="why">
                  {alts.length ? `${alts.length === 1 ? 'One alternate greeting' : `${alts.length} alternate greetings`} came with the card. Use one as the opening?` : 'No greeting came with the card. You can write one in the Workbench.'}
                </p>
                <div class="acts">
                  {#each alts.slice(0, 3) as a, i}
                    <button aria-label="First message: use “{shortTitle(a)}”" class="act primary" onclick={() => fix('first-message', { use: (c.detail.alternates as string[]).indexOf(a) })}>Use “{shortTitle(a)}”</button>
                  {/each}
                  <button aria-label="{c.id}: leave it" class="act" onclick={() => fix('first-message', { leave: true })}>Leave it</button>
                </div>
              {/if}
            {:else if c.id === 'tags'}
              <div class="val">
                {#if c.resolution && 'split' in c.resolution}{(c.detail.split as string[]).join(' · ')}{:else}“{(c.detail.tags as string[]).join('” “')}”{/if}
              </div>
              {#if c.resolution}
                <p class="why">✓ {resolvedLine(c)}</p>
                <div class="acts"><button aria-label="Undo the {c.id} fix" class="act" onclick={() => fix('tags', null)}>Undo</button></div>
              {:else}
                <p class="why">One string with commas in it. Split it into {(c.detail.split as string[]).length} tags?</p>
                <div class="acts">
                  <button aria-label="{c.id}: split" class="act primary" onclick={() => fix('tags', { split: true })}>Split</button>
                  <button aria-label="{c.id}: leave it" class="act" onclick={() => fix('tags', { leave: true })}>Leave it</button>
                </div>
              {/if}
            {:else if c.id === 'limits'}
              {#if c.level === 'info'}
                <div class="val">The author declared limits.</div>
                <p class="why">Kyma keeps them and locks them: a new version can add limits, never remove them.</p>
              {:else if c.resolution && 'suggested' in c.resolution}
                {@const s = c.resolution.suggested as Limits}
                <div class="val">
                  {#if Array.isArray(s.wontDo)}Won’t do: {s.wontDo.join(' · ')}{/if}
                  {#if Array.isArray(s.wontDo) && Array.isArray(s.neverGoes)}<br />{/if}
                  {#if Array.isArray(s.neverGoes)}Never goes: {s.neverGoes.join(' · ')}{/if}
                </div>
                <p class="why">✓ {resolvedLine(c)}</p>
                <div class="acts"><button aria-label="Undo the {c.id} fix" class="act" onclick={() => fix('limits', null)}>Undo</button></div>
              {:else if c.resolution}
                <div class="val"><i>No consent declared</i></div>
                <p class="why">✓ {resolvedLine(c)}</p>
                <div class="acts"><button aria-label="Undo the {c.id} fix" class="act" onclick={() => fix('limits', null)}>Undo</button></div>
              {:else}
                <div class="val dashed"><i>No consent declared</i></div>
                <p class="why">
                  Import found no consent it can recognize. Kyma won’t guess from tags or text. You can suggest settings: they’re
                  marked as yours, not the author’s.
                </p>
                {#if suggesting}
                  <div class="suggest">
                    <label>
                      <span>Won’t do · in the story</span>
                      <input aria-label="{c.id}: what would they never do" bind:value={suggestWont} placeholder="what would they never do? (commas separate)" />
                    </label>
                    <label>
                      <span>Never goes · at the table</span>
                      <input aria-label="{c.id}: where should scenes never go" bind:value={suggestNever} placeholder="where should scenes with them never go?" />
                    </label>
                    <div class="acts">
                      <button aria-label="{c.id}: suggest these" class="act primary" onclick={saveSuggestion} disabled={!suggestWont.trim() && !suggestNever.trim()}>Suggest these</button>
                      <button aria-label="{c.id}: cancel the suggestion" class="act" onclick={() => (suggesting = false)}>Cancel</button>
                    </div>
                    <p class="why small">Phrases are kept as you wrote them; Kyma reads them into consent tags once its assistant is built.</p>
                  </div>
                {:else}
                  <div class="acts">
                    <button aria-label="{c.id}: suggest settings" class="act primary" onclick={() => (suggesting = true)}>Suggest settings…</button>
                    <button aria-label="{c.id}: leave undeclared" class="act" onclick={() => fix('limits', { leave: true })}>Leave undeclared</button>
                  </div>
                {/if}
              {/if}
            {:else if c.id === 'lorebook'}
              <div class="val">{c.detail.entries} entries · kept exactly as written</div>
              {#if c.resolution}
                <p class="why">✓ {resolvedLine(c)}</p>
                <div class="acts"><button aria-label="Undo the {c.id} fix" class="act" onclick={() => fix('lorebook', null)}>Undo</button></div>
              {:else}
                <p class="why">Kyma will be able to structure these into entries you review one by one. That comes in a later build.</p>
                <div class="acts">
                  <button aria-label="{c.id}: compile, later" class="act primary" disabled title="Compile comes in a later build">Compile · later</button>
                  <button aria-label="{c.id}: later" class="act" onclick={() => fix('lorebook', { later: true })}>Later</button>
                </div>
              {/if}
            {:else}
              <div class="val">{(c.detail.creator as string) || '(none)'}</div>
              <p class="why">A claim made by the file, not a verified identity. Kept as written.</p>
            {/if}
          </div>
        </div>
      {/each}

      {#if filter === 'all'}
        <div class="crow">
          <div class="clabel"><b>Every field</b><span class="src">By hand</span></div>
          <div class="cbody">
            <p class="why">Change anything else in the Workbench. Saving there writes a new version; this file stays as it came.</p>
            <div class="acts"><button aria-label="Open in the Workbench" class="act primary" onclick={editAll} disabled={!!fixture}>Open in the Workbench ▸</button></div>
          </div>
        </div>
      {/if}

      {#if done && filter === 'look'}
        <p class="all-done">
          Nothing left to look at.
          {#if nextUp >= 0}
            {item.name} is in the roster. <button aria-label="Move on to {items[nextUp].name}" class="link" onclick={() => (index = nextUp)}>Move on to {items[nextUp].name} ▸</button>
          {:else}
            {item.name} is in the roster. <a aria-label="Back to Play with {item.name}" href="/play?read={encodeURIComponent(item.current_id)}">Back to Play ▸</a>
          {/if}
        </p>
      {/if}
    {:else if loaded}
      <p class="lead">These cards came in with nothing to look at. They’re in your roster.</p>
    {/if}
  </div>
</div>

<style>
  .queue {
    height: 46px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 0 20px;
    background: var(--panel);
    border-bottom: 1px solid var(--line);
  }
  .queue-chips {
    display: flex;
    gap: 6px;
    min-width: 0;
    overflow-x: auto;
    /* GTK's overlay scrollbar sits on top of the chips and eats clicks. */
    scrollbar-width: none;
  }
  .qchip {
    display: inline-flex !important;
    align-items: center;
    gap: 6px;
    padding: 3px 10px 3px 4px !important;
    border-radius: 999px;
    font-size: 13px;
    white-space: nowrap;
  }
  .qchip.done {
    border: 1px solid var(--line) !important;
    color: var(--muted);
  }
  .qchip.current {
    border: 1.5px solid var(--ink) !important;
    font-weight: 700;
  }
  .qchip.upcoming {
    border: 1px dashed var(--edge) !important;
    color: var(--ink2);
  }
  .qi {
    width: 20px;
    height: 20px;
    border-radius: 50%;
    border: 1px solid var(--line);
    background: var(--raise);
    font: 11px var(--prose);
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }
  .qn {
    font: 11px var(--mono);
  }
  .queue-pos {
    margin-left: auto;
    font: 11px var(--mono);
    color: var(--muted);
    white-space: nowrap;
  }
  .rest {
    font-size: 12.5px;
    padding: 5px 12px;
    white-space: nowrap;
  }
  .wb {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .draft-col {
    width: min(540px, 40%);
    flex: none;
    background: var(--panel);
    border-right: 1px solid var(--line);
    overflow-y: auto;
    padding: 18px 28px 32px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .back {
    font-size: 13px;
    color: var(--ink2) !important;
    text-decoration: none;
  }
  .spacer {
    flex: 1;
  }
  .small {
    font-size: 13px;
    padding: 6px 14px;
  }
  .error {
    margin: 0;
    color: var(--hostile);
    border: 1.5px dashed var(--hostile);
    border-radius: 8px;
    padding: 8px 12px;
    font-size: 13.5px;
  }
  .checks {
    background: var(--raise);
    border: 1px solid var(--edge);
    border-radius: 10px;
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .checks-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 12px;
  }
  .checks-head .k-label {
    white-space: nowrap;
  }
  .checks-sub {
    min-width: 0;
    font: 10.5px var(--mono);
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .check {
    display: flex;
    gap: 10px;
    font-size: 13.5px;
  }
  .check.done {
    color: var(--muted);
  }
  .g {
    width: 14px;
    flex: none;
  }
  .empty {
    color: var(--muted);
  }
  .form-col {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 18px 36px 48px;
  }
  .form-head {
    display: flex;
    align-items: center;
    gap: 14px;
    padding-bottom: 12px;
    border-bottom: 1px solid var(--line);
  }
  h1 {
    margin: 0;
    font: 400 20px var(--prose);
  }
  .sub {
    font-size: 12.5px;
    color: var(--muted);
  }
  .filter {
    flex: none;
  }
  .filter button {
    padding: 5px 12px;
    white-space: nowrap;
  }
  .lead {
    max-width: 640px;
    margin: 16px 0 4px;
    font: 16.5px/1.55 var(--prose);
  }
  .crow {
    max-width: 760px;
    display: grid;
    grid-template-columns: 150px minmax(0, 1fr);
    gap: 18px;
    border-bottom: 1px solid var(--line);
    padding: 16px 0;
  }
  .clabel {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 14px;
  }
  .src {
    font: 10.5px var(--mono);
    color: var(--muted);
  }
  .cbody {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .val {
    min-height: 40px;
    padding: 8px 12px;
    border-radius: 8px;
    border: 1.5px solid var(--edge);
    background: var(--raise);
    font: 15px/1.5 var(--prose);
    overflow-wrap: anywhere;
  }
  .val.dashed {
    border-style: dashed;
  }
  .val i {
    color: var(--muted);
  }
  .why {
    margin: 0;
    font-size: 13.5px;
    line-height: 1.5;
    color: var(--ink2);
  }
  .why.small {
    font-size: 12px;
    color: var(--muted);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .act {
    padding: 5px 12px !important;
    border-radius: 7px;
    border: 1.5px solid var(--edge) !important;
    font-size: 13px;
    font-weight: 700;
  }
  .act.primary {
    background: var(--pc) !important;
    border-color: var(--pc) !important;
    color: var(--bg);
  }
  .act:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .suggest {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    border-radius: 12px;
    background: var(--panel);
    border: 1px solid var(--line);
  }
  .suggest label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12.5px;
    font-weight: 700;
    color: var(--ink2);
  }
  .suggest input {
    height: 36px;
    padding: 0 10px;
    border-radius: 8px;
    border: 1.5px solid var(--edge);
    background: var(--raise);
    font: 14px var(--ui);
    color: var(--ink);
  }
  .all-done {
    margin: 20px 0 0;
    font: italic 16px/1.55 var(--prose);
    color: var(--ink2);
  }
  .link {
    color: var(--pc) !important;
    font-style: normal;
    font-weight: 700;
  }
</style>
