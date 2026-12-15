<script lang="ts">
  // Cast view (Scene engine S1, ARCHETYPAL-LENS §2): pick 2 to 6 people with
  // readings and see how each pair meets, as Tension / Complement / Volatile,
  // with the label, the highlights, and for each pair the why. Pure CPU, so it
  // rescores live as people come and go. The sample cast (the archetype
  // canonicals, D-047) works out of the box; library characters need a
  // reading. Kyma proposes one in the background at import (S2), or one is
  // written by hand here; Kyma's unreviewed readings count, labelled as such.
  import { onMount } from 'svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import Portrait from '$lib/kyma/components/Portrait.svelte';
  import ReadingEditor from '$lib/kyma/components/cast/ReadingEditor.svelte';
  import { library } from '$lib/kyma/library-store.svelte';
  import * as api from '$lib/kyma/cast/api';
  import { readingQueue, READ_WORDS } from '$lib/kyma/cast/reading-queue.svelte';
  import type {
    CastMatrix,
    Catalog,
    HoldsTo,
    MemberRef,
    PairScores,
    Reading,
    ReadingLabel,
    SampleCharacter,
    Suggestion,
    Want,
    Weighted
  } from '$lib/kyma/cast/contracts';
  import { memberKey } from '$lib/kyma/cast/contracts';

  const MAX = 6;

  let catalog = $state<Catalog | null>(null);
  let samples = $state<SampleCharacter[]>([]);
  let readings = $state<Record<string, Reading | null>>({});
  let members = $state<MemberRef[]>(parseMembers(page.url.searchParams.get('m')));
  let matrix = $state<CastMatrix | null>(null);
  let selected = $state<string | null>(null);
  let want = $state<Want | null>(null);
  let suggestions = $state<Suggestion[]>([]);
  let filter = $state('');
  let editing = $state<{ id: string; name: string } | null>(null);
  let error = $state('');

  function parseMembers(raw: string | null): MemberRef[] {
    if (!raw) return [];
    return raw
      .split(',')
      .map((s) => {
        const i = s.indexOf(':');
        const kind = s.slice(0, i);
        return kind === 'sample' || kind === 'library' ? { kind, id: decodeURIComponent(s.slice(i + 1)) } : null;
      })
      .filter((m): m is MemberRef => !!m)
      .slice(0, MAX);
  }

  async function loadReadings() {
    await library.load();
    const pairs = await Promise.all(library.cards.map(async (card) => [card.id, await api.getReading(card.id)] as const));
    readings = Object.fromEntries(pairs);
  }

  onMount(async () => {
    readingQueue.start();
    try {
      const [c, s] = await Promise.all([api.catalog(), api.sampleCast()]);
      catalog = c;
      samples = s;
      await loadReadings();
    } catch (e) {
      error = String(e);
    }
  });

  // A background read finished: show it, and rescore.
  let seenFinished = 0;
  $effect(() => {
    const n = readingQueue.finished;
    if (n === seenFinished) return;
    seenFinished = n;
    loadReadings().then(() => (members = [...members]), (e) => (error = String(e)));
  });

  // Rescore whenever the cast changes; keep the URL in step so a cast can be reopened.
  $effect(() => {
    const ms = members.map((m) => ({ ...m }));
    const q = ms.map((m) => `${m.kind}:${encodeURIComponent(m.id)}`).join(',');
    const url = new URL(page.url);
    if (q) url.searchParams.set('m', q);
    else url.searchParams.delete('m');
    if (url.search !== page.url.search) goto(url, { replaceState: true, keepFocus: true, noScroll: true });
    if (!ms.length) {
      matrix = null;
      return;
    }
    api.matrix(ms).then((m) => {
      matrix = m;
      if (selected && !m.pairs.some((p) => pairId(p) === selected)) selected = null;
      if (!selected && m.pairs.length) selected = pairId(best(m.pairs));
    }, (e) => (error = String(e)));
  });

  $effect(() => {
    const ms = members.map((m) => ({ ...m }));
    const w = want;
    if (!w || !ms.length) {
      suggestions = [];
      return;
    }
    api.suggest(ms, w).then((s) => (suggestions = s), (e) => (error = String(e)));
  });

  const pairId = (p: PairScores) => `${p.a}|${p.b}`;
  const best = (ps: PairScores[]) => ps.reduce((b, p) => (p.t + p.c + p.v > b.t + b.c + b.v ? p : b), ps[0]);
  const inCast = (m: MemberRef) => members.some((x) => memberKey(x) === memberKey(m));
  const full = $derived(members.length >= MAX);

  function add(m: MemberRef) {
    if (inCast(m) || full) return;
    members = [...members, m];
  }
  function drop(key: string) {
    members = members.filter((m) => memberKey(m) !== key);
  }

  const primName = (id: string) => catalog?.primitives.find((p) => p.id === id)?.name ?? id;
  const words = $derived(filter.trim().toLowerCase());
  const shownLibrary = $derived(library.cards.filter((c) => !words || c.name.toLowerCase().includes(words)));
  const shownSamples = $derived(samples.filter((s) => !words || `${s.name} ${s.source}`.toLowerCase().includes(words)));

  const scoredKeys = $derived(matrix ? matrix.members.filter((m) => !matrix!.unread.includes(m.key)) : []);
  const pairOf = (a: string, b: string) => matrix?.pairs.find((p) => (p.a === a && p.b === b) || (p.a === b && p.b === a)) ?? null;
  const current = $derived(matrix?.pairs.find((p) => pairId(p) === selected) ?? null);
  const nameOfKey = (key: string) => matrix?.members.find((m) => m.key === key)?.name ?? key;

  function labelOf(r: Reading | null | undefined): ReadingLabel {
    if (!r) return 'none';
    if (r.inherited_from) return 'inherited';
    if (r.how === 'assisted' && r.status === 'pending') return 'unreviewed';
    return r.how;
  }
  const stateOf = (id: string) => readingQueue.stateOf(id, labelOf(readings[id]));
  const unreadIds = $derived(library.cards.filter((c) => ['none', 'waiting', 'failed'].includes(stateOf(c.id))).map((c) => c.id));

  async function ask(ids: string[] | null, again = false) {
    try {
      await readingQueue.request(ids, again);
    } catch (e) {
      error = String(e);
    }
  }

  async function saveReading(id: string, primary: Weighted[], shadow: Weighted[], holdsTo: HoldsTo[]) {
    readings[id] = await api.saveReading(id, primary, shadow, holdsTo);
    members = [...members]; // rescore
  }
  async function clearReading(id: string) {
    await api.clearReading(id);
    readings[id] = await api.getReading(id);
    members = [...members];
  }

  const WANTS: { v: Want; n: string; why: string }[] = [
    { v: 'tension', n: 'More friction', why: 'tension' },
    { v: 'complement', n: 'More support', why: 'complement' },
    { v: 'volatile', n: 'Wilder', why: 'volatility' }
  ];
</script>

{#snippet bars(p: { t: number; c: number; v: number }, big = false)}
  <span class="bars" class:big>
    <span class="bar t" title="Tension {p.t.toFixed(2)}"><b>T</b><span class="track"><i style:width="{p.t * 100}%"></i></span><em>{p.t.toFixed(2)}</em></span>
    <span class="bar c" title="Complement {p.c.toFixed(2)}"><b>C</b><span class="track"><i style:width="{p.c * 100}%"></i></span><em>{p.c.toFixed(2)}</em></span>
    <span class="bar v" title="Volatile {p.v.toFixed(2)}"><b>V</b><span class="track"><i style:width="{p.v * 100}%"></i></span><em>{p.v.toFixed(2)}</em></span>
  </span>
{/snippet}

<TopBar active="create" crumb="· Cast" />

<main class="cast-view">
  <aside class="people" aria-label="People">
    <input class="find" bind:value={filter} placeholder="Find someone" aria-label="Find someone" />

    <span class="k-label">Your library</span>
    {#if unreadIds.length}
      <p class="read-all">
        {#if readingQueue.q.lane}
          <button aria-label="Read the unread ones" class="k-outline" onclick={() => ask(unreadIds)}>Read {unreadIds.length === 1 ? 'the one' : `the ${unreadIds.length}`} not read yet</button>
        {:else}
          {unreadIds.length} not read yet. Kyma reads characters when a model is connected (Settings).
        {/if}
      </p>
    {/if}
    {#if shownLibrary.length}
      <ul>
        {#each shownLibrary as c (c.id)}
          {@const m = { kind: 'library' as const, id: c.id }}
          {@const st = stateOf(c.id)}
          <li class="person">
            <Portrait card={c} size={30} />
            <span class="who">
              <b>{c.name}</b>
              <span class="reading-line" class:unread={['none', 'waiting', 'failed'].includes(st)} class:busy={st === 'reading' || st === 'queued'}>
                <span title={st === 'failed' ? readingQueue.errorOf(c.id) : undefined}>{READ_WORDS[st]}</span>
                {#if st === 'none' || st === 'waiting' || st === 'failed'}
                  {#if readingQueue.q.lane}· <button aria-label="{st === 'failed' ? 'Try the reading again' : 'Ask Kyma for a reading'} for {c.name}" class="reading-link" onclick={() => ask([c.id])}>{st === 'failed' ? 'try again' : 'ask Kyma'}</button>{/if}
                  · <button aria-label="Write a reading for {c.name}" class="reading-link" onclick={() => (editing = { id: c.id, name: c.name })}>write one</button>
                {:else if st !== 'reading' && st !== 'queued'}
                  · <button aria-label="{st === 'unreviewed' ? 'Review' : 'Edit'} the reading for {c.name}" class="reading-link" onclick={() => (editing = { id: c.id, name: c.name })}>{st === 'unreviewed' ? 'review' : 'edit'}</button>
                {/if}
              </span>
            </span>
            <button class="pull" onclick={() => add(m)} disabled={inCast(m) || full} aria-label="Add {c.name} to the cast">+</button>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="empty">{library.cards.length ? 'Nobody matches.' : 'Your roster is empty. The sample cast below works without it.'}</p>
    {/if}

    <span class="k-label">Sample cast · archetypes</span>
    <ul>
      {#each shownSamples as s (s.id)}
        {@const m = { kind: 'sample' as const, id: s.id }}
        <li class="person">
          <span class="glyph" aria-hidden="true">{s.name.replace(/^The /, '')[0]}</span>
          <span class="who"><b>{s.name}</b><span class="src">{s.source}</span></span>
          <button class="pull" onclick={() => add(m)} disabled={inCast(m) || full} aria-label="Add {s.name} to the cast">+</button>
        </li>
      {/each}
    </ul>
  </aside>

  <section class="stage" aria-label="Cast">
    <header class="cast-head">
      <h1>Cast</h1>
      <p class="lede">Pick two to six people and see how each pair meets.</p>
    </header>

    <div class="strip" aria-label="In the cast">
      {#each matrix?.members ?? [] as m (m.key)}
        <span class="token" class:unread={m.reading === 'none'}>
          <b>{m.name}</b>
          {#if m.reading === 'none'}<span class="tag">{stateOf(m.id) === 'reading' ? 'reading…' : 'no reading'}</span>
          {:else if m.reading === 'unreviewed'}<span class="tag" title="Kyma’s reading, not reviewed">Kyma’s, not reviewed</span>
          {:else if m.kind === 'sample'}<span class="tag">sample</span>{/if}
          <button class="token-x" aria-label="Take {m.name} out" onclick={() => drop(m.key)}>✕</button>
        </span>
      {/each}
      {#if !members.length}<span class="hint">Nobody yet. Add people from the left.</span>{/if}
      {#if full}<span class="hint">Six is the most a cast holds.</span>{/if}
    </div>

    {#if error}<p class="error">✕ {error}</p>{/if}

    {#if matrix && matrix.unread.length}
      <p class="unread-note">
        {matrix.unread.map(nameOfKey).join(', ')} {matrix.unread.length === 1 ? 'has' : 'have'} no reading yet, so
        {matrix.unread.length === 1 ? 'isn’t' : 'aren’t'} scored. Ask Kyma or write one from the list on the left.
      </p>
    {/if}

    {#if matrix && matrix.pairs.length}
      {#if matrix.aggregates}
        <p class="aggregate">
          <span class="k-label">Across the cast</span>
          {@render bars({ t: matrix.aggregates.mean_t, c: matrix.aggregates.mean_c, v: matrix.aggregates.mean_v })}
          <span class="charge">charge {matrix.aggregates.party_charge.toFixed(2)}</span>
        </p>
      {/if}

      <div class="grid-wrap">
        <table class="grid" aria-label="Pairs">
          <thead>
            <tr>
              <th></th>
              {#each scoredKeys.slice(1) as col (col.key)}<th scope="col">{col.name}</th>{/each}
            </tr>
          </thead>
          <tbody>
            {#each scoredKeys.slice(0, -1) as row, i (row.key)}
              <tr>
                <th scope="row">{row.name}</th>
                {#each scoredKeys.slice(1) as col, j (col.key)}
                  {#if j >= i}
                    {@const p = pairOf(row.key, col.key)}
                    <td>
                      {#if p}
                        <button aria-label="{row.name} and {col.name}" class="cell" class:on={selected === pairId(p)} aria-pressed={selected === pairId(p)} onclick={() => (selected = pairId(p))}>
                          <span class="label">{p.label.label}</span>
                          {@render bars(p)}
                        </button>
                      {/if}
                    </td>
                  {:else}
                    <td class="blank"></td>
                  {/if}
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>

      {#if current}
        <article class="detail" aria-label="{current.a_name} and {current.b_name}">
          <h2>{current.a_name} <span class="amp">&amp;</span> {current.b_name}</h2>
          <p class="pair-label"><b>{current.label.label}.</b> {current.label.description}</p>
          {@render bars(current, true)}

          <div class="why">
            <div>
              <span class="k-label t-ink">Tension · where they pull apart</span>
              {#if current.tension_detail.length}
                <ul>
                  {#each current.tension_detail as d (d.a_primitive + d.b_primitive)}
                    <li>{primName(d.a_primitive)} <span class="vs">against</span> {primName(d.b_primitive)}{#if d.texture}<span class="texture">&nbsp;· {d.texture}</span>{/if}</li>
                  {/each}
                </ul>
              {:else}<p class="none">Nothing pulls them apart.</p>{/if}
            </div>
            <div>
              <span class="k-label c-ink">Complement · where they hold each other up</span>
              {#if current.complementarity_detail.length}
                <ul>
                  {#each current.complementarity_detail as d (d.a_primitive + d.b_primitive)}
                    <li>{primName(d.a_primitive)} <span class="vs">with</span> {primName(d.b_primitive)}{#if d.texture}<span class="texture">&nbsp;· {d.texture}</span>{/if}</li>
                  {/each}
                </ul>
              {:else}<p class="none">They don’t lean on each other much.</p>{/if}
            </div>
            <div>
              <span class="k-label v-ink">Volatile · shadows in the room</span>
              {#if current.volatility_detail.length}
                <ul>
                  {#each current.volatility_detail as d (d.source + d.shadow_primitive)}
                    {@const owner = d.source === 'a_shadow' ? current.a_name : current.b_name}
                    {@const other = d.source === 'a_shadow' ? current.b_name : current.a_name}
                    <li>
                      {owner}’s {primName(d.shadow_primitive).toLowerCase()}
                      {#if d.triggered_by.length}
                        <b class="wakes">wakes</b> against {other}’s {d.triggered_by.map((x) => primName(x).toLowerCase()).join(' and ')}
                      {:else}<span class="dormant">stays mostly quiet</span>{/if}
                    </li>
                  {/each}
                </ul>
              {:else}<p class="none">No shadows between them.</p>{/if}
            </div>
          </div>
        </article>
      {/if}

      {#if matrix.highlights && matrix.pairs.length > 1}
        <section class="highlights" aria-label="Highlights">
          <span class="k-label">Highlights</span>
          <dl>
            <dt>Most explosive</dt><dd>{matrix.highlights.most_explosive.pair}</dd>
            <dt>Most supportive</dt><dd>{matrix.highlights.most_synergistic.pair}</dd>
            <dt>Most volatile</dt><dd>{matrix.highlights.most_volatile.pair}</dd>
            <dt>Most charged</dt><dd>{matrix.highlights.most_charged.pair}</dd>
          </dl>
        </section>
      {/if}
    {:else if scoredKeys.length === 1}
      <p class="hint big">Add one more to see how they meet.</p>
    {/if}

    {#if members.length && !full}
      <section class="suggest" aria-label="Add someone">
        <span class="k-label">Add someone for</span>
        <div class="k-seg" role="radiogroup" aria-label="What the cast needs">
          {#each WANTS as w (w.v)}
            <button aria-label="Add someone for: {w.n}" type="button" role="radio" aria-checked={want === w.v} onclick={() => (want = want === w.v ? null : w.v)}>{w.n}</button>
          {/each}
        </div>
        {#if want}
          {#if suggestions.length}
            <ul>
              {#each suggestions as s (s.member.key)}
                <li class="person">
                  <span class="who">
                    <b>{s.member.name}</b>
                    <span class="src">most {WANTS.find((w) => w.v === want)?.why} with {s.strongest_with}</span>
                  </span>
                  {@render bars(s)}
                  <button aria-label="Add {s.member.name}" class="pull" onclick={() => add({ kind: s.member.kind, id: s.member.id })}>+ Add</button>
                </li>
              {/each}
            </ul>
          {:else}
            <p class="empty">Nobody else has a reading yet.</p>
          {/if}
        {/if}
      </section>
    {/if}
  </section>
</main>

{#if editing && catalog}
  <ReadingEditor
    name={editing.name}
    {catalog}
    reading={readings[editing.id] ?? null}
    onsave={(p, s, h) => saveReading(editing!.id, p, s, h)}
    onclear={() => clearReading(editing!.id)}
    onagain={readingQueue.q.lane ? () => ask([editing!.id], true) : undefined}
    onclose={() => (editing = null)}
  />
{/if}

<style>
  .cast-view {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 300px 1fr;
  }
  .people {
    border-right: 1px solid var(--line);
    background: var(--panel);
    overflow-y: auto;
    padding: 16px 14px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .find {
    padding: 7px 10px;
    border: 1px solid var(--edge);
    border-radius: var(--r-input);
    background: var(--raise);
    color: var(--ink);
    font: 14px var(--ui);
    margin-bottom: 6px;
  }
  ul {
    list-style: none;
    margin: 0 0 10px;
    padding: 0;
  }
  .person {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 2px;
    border-bottom: 1px solid var(--line);
  }
  .who {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    font-size: 14px;
  }
  .who b {
    font-weight: 700;
  }
  .src {
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .reading-line {
    font-size: 12px;
    color: var(--ink2);
  }
  .reading-line.unread {
    color: var(--muted);
  }
  .reading-line.busy {
    color: var(--pc);
    font-style: italic;
  }
  .reading-link {
    font-size: 12px;
    color: var(--ink2);
    text-decoration: underline dotted;
    padding: 0;
  }
  .reading-line.unread .reading-link {
    color: var(--pc);
  }
  .read-all {
    margin: 0 0 6px;
    font-size: 12.5px;
    color: var(--muted);
  }
  .read-all button {
    padding: 4px 10px;
    font-size: 12.5px;
  }
  .glyph {
    width: 30px;
    height: 30px;
    flex: none;
    border-radius: 50%;
    border: 1px dashed var(--edge);
    display: grid;
    place-items: center;
    font: italic 14px var(--prose);
    color: var(--ink2);
  }
  .pull {
    flex: none;
    padding: 3px 10px;
    border: 1px solid var(--edge);
    border-radius: var(--r-chip);
    font-size: 13px;
    color: var(--ink);
  }
  .pull:disabled {
    opacity: 0.4;
  }
  .empty,
  .hint {
    font-size: 13.5px;
    color: var(--muted);
  }
  .hint.big {
    font-size: 15px;
    margin-top: 28px;
  }
  .stage {
    overflow-y: auto;
    padding: 22px 32px 40px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  /* Scroll the stage, never squeeze its sections (the grid would collapse). */
  .stage > * {
    flex: none;
  }
  h1 {
    font: 400 34px var(--prose);
    margin: 0;
  }
  .lede {
    margin: 2px 0 0;
    color: var(--ink2);
  }
  .strip {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  .token {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    padding: 4px 6px 4px 12px;
    border: 1px solid var(--edge);
    border-radius: var(--r-chip);
    background: var(--raise);
    font-size: 14px;
  }
  .token.unread {
    border-style: dashed;
  }
  .tag {
    font: 11px var(--mono);
    color: var(--muted);
  }
  .token-x {
    color: var(--muted);
    padding: 0 4px;
  }
  .unread-note {
    margin: 0;
    font-size: 14px;
    color: var(--ink2);
  }
  .error {
    color: var(--hostile);
  }
  .aggregate {
    display: flex;
    gap: 14px;
    align-items: center;
    margin: 0;
  }
  .charge {
    font: 12.5px var(--mono);
    color: var(--ink2);
  }
  .bars {
    display: inline-flex;
    flex-direction: column;
    gap: 2px;
    width: 150px;
  }
  .bars.big {
    width: min(420px, 100%);
    gap: 4px;
  }
  .bar {
    display: grid;
    grid-template-columns: 12px 1fr 34px;
    gap: 5px;
    align-items: center;
    font: 10.5px var(--mono);
    color: var(--ink2);
  }
  .big .bar {
    grid-template-columns: 14px 1fr 40px;
    font-size: 12px;
  }
  .track {
    position: relative;
    height: 9px;
    background: var(--line);
    border-radius: 3px;
    overflow: hidden;
  }
  .big .track {
    height: 16px;
  }
  .track i {
    position: absolute;
    inset: 0 auto 0 0;
  }
  .bar.t i {
    background: var(--tension);
  }
  .bar.c i {
    background: var(--complement);
  }
  .bar.v i {
    background: var(--volatile);
  }
  .bar b {
    font-weight: 700;
  }
  .bar.t b {
    color: var(--tension);
  }
  .bar.c b {
    color: var(--complement);
  }
  .bar.v b {
    color: var(--volatile);
  }
  .bar em {
    font-style: normal;
    text-align: right;
    color: var(--ink);
  }
  .grid-wrap {
    overflow-x: auto;
  }
  .grid {
    border-collapse: separate;
    border-spacing: 6px;
  }
  .grid th {
    font-weight: 700;
    font-size: 13.5px;
    text-align: left;
    padding: 0 4px;
    white-space: nowrap;
  }
  .grid thead th {
    font-weight: 400;
    color: var(--ink2);
  }
  .cell {
    display: flex;
    flex-direction: column;
    gap: 6px;
    align-items: flex-start;
    padding: 9px 10px;
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    background: var(--panel);
    width: 172px;
    text-align: left;
  }
  .cell.on {
    border: 2px solid var(--pc);
    padding: 8px 9px;
  }
  .cell .label {
    font-size: 13px;
    font-weight: 700;
  }
  .detail {
    border: 1px solid var(--line);
    border-radius: var(--r-panel);
    background: var(--panel);
    padding: 18px 22px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .detail h2 {
    font: 400 24px var(--prose);
    margin: 0;
  }
  .amp {
    color: var(--muted);
  }
  .pair-label {
    margin: 0;
    color: var(--ink2);
  }
  .why {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(230px, 1fr));
    gap: 18px;
    margin-top: 6px;
  }
  .why ul {
    margin: 6px 0 0;
  }
  .why li {
    font-size: 14px;
    padding: 4px 0;
    border-bottom: 1px solid var(--line);
  }
  .t-ink {
    color: var(--tension);
  }
  .c-ink {
    color: var(--complement);
  }
  .v-ink {
    color: var(--volatile);
  }
  .vs,
  .dormant {
    color: var(--muted);
  }
  .texture {
    font-style: italic;
    color: var(--ink2);
  }
  .wakes {
    color: var(--volatile);
  }
  .none {
    font-size: 13.5px;
    color: var(--muted);
  }
  .highlights dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 4px 16px;
    margin: 6px 0 0;
    font-size: 14px;
  }
  .highlights dt {
    color: var(--muted);
  }
  .highlights dd {
    margin: 0;
  }
  .suggest {
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-width: 640px;
  }
  .suggest .k-seg {
    align-self: flex-start;
  }
  .suggest .k-seg button {
    white-space: nowrap;
    padding: 6px 14px;
  }
</style>
