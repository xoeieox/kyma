<script lang="ts">
  // Monsters (r3, Erah 10-22): a kind is what a monster is, in words, owned by
  // no mod; each loaded mod adds what it does in its own slot (combat's stat
  // block today). A variant starts as its parent and keeps only what you
  // change, so an empty box shows the parent's answer greyed. Edits save as
  // you go; a version is cut whenever the content changes.
  import { onMount } from 'svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import AssistPanel from '$lib/kyma/components/create/AssistPanel.svelte';
  import InPlace from '$lib/kyma/components/create/InPlace.svelte';
  import CreateShell from '$lib/kyma/components/create/CreateShell.svelte';
  import Materials from '$lib/kyma/components/create/Materials.svelte';
  import type { AssistOps } from '$lib/kyma/create/contracts';
  import { listMaterials, setUses, usesOf, type MaterialOption, type Use } from '$lib/kyma/create/materials';
  import * as api from '$lib/kyma/monsters/api';
  import { listWorlds } from '$lib/kyma/worlds/api';
  import type { Kind, KindView, Section } from '$lib/kyma/monsters/api';
  import { setDraftScope } from '$lib/kyma/drafts';

  // Fields on this profile keep unsent typing per thing (drafts.ts).
  setDraftScope(() => (kind ? `kind:${kind.id}` : null));

  const kindId = $derived(page.url.searchParams.get('id'));

  let list = $state<Kind[]>([]);
  let view = $state<KindView | null>(null);
  let kind = $state<Kind | null>(null);
  let saved = $state<'saved' | 'saving' | 'unsaved'>('saved');
  let error = $state('');
  let note = $state('');
  /** Kyma's drafts waiting for you, by "slot.section". */
  let drafts = $state<Record<string, Record<string, unknown>>>({});
  let drafting = $state('');
  let uses = $state<Use[]>([]);
  let materials = $state<MaterialOption[]>([]);

  const kindOps = (id: string): AssistOps => ({
    load: (open) => api.kindAssist(id, open),
    send: (line, focus) => api.kindAssistSend(id, line, focus),
    resolve: (pid, accept, value) => api.kindAssistResolve(id, pid, accept, value)
  });

  onMount(() => {
    refreshList();
    listMaterials().then((m) => (materials = m)).catch(() => {});
    listWorlds().then((w) => (worlds = w.map((x) => ({ id: x.id, name: x.name })))).catch(() => {});
  });

  function refreshList() {
    api.listKinds().then((l) => (list = l)).catch((e) => (error = String(e)));
  }

  function take(v: KindView) {
    view = v;
    kind = structuredClone(v.kind);
    if (!kind.facets || Array.isArray(kind.facets)) kind.facets = {};
    lastSent = JSON.stringify(kind);
    saved = 'saved';
  }

  let opened = '';
  $effect(() => {
    const id = kindId;
    if (!id) {
      opened = '';
      view = kind = null;
      return;
    }
    if (id === opened) return;
    opened = id;
    drafts = {};
    api.getKind(id).then(take).catch((e) => (error = String(e)));
    uses = [];
    usesOf('monster', id).then((u) => opened === id && (uses = u)).catch(() => {});
  });

  function pullIn(u: Use[]) {
    if (!kind) return;
    uses = u;
    setUses('monster', kind.id, u).then((kept) => (uses = kept)).catch((e) => (error = String(e)));
  }

  /** Kyma's accepted words, shown without losing what you're typing elsewhere. */
  function fromKyma(v: api.KindView) {
    take(v);
    refreshList();
  }

  // Save as you go.
  let timer: ReturnType<typeof setTimeout> | undefined;
  let lastSent = '';
  $effect(() => {
    if (!kind) return;
    const body = JSON.stringify(kind);
    if (body === lastSent) return;
    saved = 'unsaved';
    clearTimeout(timer);
    timer = setTimeout(() => save(body), 600);
  });

  async function save(body: string) {
    lastSent = body;
    saved = 'saving';
    try {
      const v = await api.saveKind(JSON.parse(body));
      view = v;
      if (kind && JSON.stringify(kind) === body) {
        saved = 'saved';
      }
      error = '';
      refreshList();
    } catch (e) {
      error = String(e);
      saved = 'unsaved';
    }
  }

  async function settle() {
    clearTimeout(timer);
    if (kind && JSON.stringify(kind) !== lastSent) await save(JSON.stringify(kind));
  }

  async function open(id: string) {
    await settle();
    goto(`/create/monster?id=${encodeURIComponent(id)}`);
  }

  async function create() {
    try {
      await settle();
      const v = await api.newKind('');
      refreshList();
      goto(`/create/monster?id=${encodeURIComponent(v.kind.id)}`);
    } catch (e) {
      error = String(e);
    }
  }

  async function makeVariant() {
    if (!kind) return;
    try {
      await settle();
      const v = await api.variantOf(kind.id, '');
      refreshList();
      goto(`/create/monster?id=${encodeURIComponent(v.kind.id)}`);
    } catch (e) {
      error = String(e);
    }
  }

  async function toggleSaved() {
    if (!kind) return;
    await settle();
    const v = await api.setSaved(kind.id, !kind.saved).catch((e) => ((error = String(e)), null));
    if (v) take(v);
    refreshList();
  }

  async function forget() {
    if (!kind) return;
    const gone = await api.forgetKind(kind.id).catch((e) => ((error = String(e)), false));
    if (!gone) {
      note = 'Kept: it’s on your roster, has variants, or has been in a fight. Take it off your roster first.';
      return;
    }
    refreshList();
    goto('/create/monster', { replaceState: true });
  }

  // ── facets ──
  const own = (slot: string, sec: string): Record<string, unknown> => kind?.facets?.[slot]?.[sec] ?? {};
  const folded = (slot: string, sec: string): Record<string, unknown> => view?.resolved.facets?.[slot]?.[sec] ?? {};
  function setField(slot: string, sec: string, key: string, raw: string, asText = false) {
    if (!kind) return;
    const s = { ...own(slot, sec) };
    if (raw.trim() === '') delete s[key];
    else s[key] = !asText && Number.isFinite(Number(raw)) ? Number(raw) : raw;
    kind.facets = { ...kind.facets, [slot]: { ...(kind.facets[slot] ?? {}), [sec]: s } };
  }

  type Act = { name: string; bonus: number; amount: number; dice?: string; reach: string };
  const acts = (slot: string, sec: string): Act[] => ((own(slot, sec).actions ?? folded(slot, sec).actions ?? []) as Act[]);
  const ownActs = (slot: string, sec: string) => Array.isArray(own(slot, sec).actions);
  function setActs(slot: string, sec: string, list: Act[]) {
    if (!kind) return;
    kind.facets = { ...kind.facets, [slot]: { ...(kind.facets[slot] ?? {}), [sec]: { ...own(slot, sec), actions: list } } };
  }
  function editAct(slot: string, sec: string, i: number, key: keyof Act, v: string) {
    const list = acts(slot, sec).map((a) => ({ ...a }));
    (list[i] as any)[key] = key === 'bonus' || key === 'amount' ? Number(v) || 0 : v;
    setActs(slot, sec, list);
  }

  async function askKyma(slot: string, sec: Section) {
    if (!kind) return;
    await settle();
    drafting = `${slot}.${sec.id}`;
    try {
      drafts = { ...drafts, [`${slot}.${sec.id}`]: await api.draftFacet(kind.id, slot, sec.id) };
      error = '';
    } catch (e) {
      error = String(e);
    } finally {
      drafting = '';
    }
  }
  function acceptDraft(slot: string, sec: string) {
    if (!kind) return;
    const d = drafts[`${slot}.${sec}`];
    kind.facets = { ...kind.facets, [slot]: { ...(kind.facets[slot] ?? {}), [sec]: { ...own(slot, sec), ...d } } };
    const { [`${slot}.${sec}`]: _, ...rest } = drafts;
    drafts = rest;
  }
  function dropDraft(slot: string, sec: string) {
    const { [`${slot}.${sec}`]: _, ...rest } = drafts;
    drafts = rest;
  }

  /** Slots kept on this kind that no loaded mod reads (a pack that's off). */
  // ── species ──
  const emptyLife = (): api.Life => ({ lifespan: null, stages: [], phases: [] });
  const ownLife = $derived(!!kind && (kind.life.lifespan !== null || kind.life.stages.length > 0 || kind.life.phases.length > 0));
  const shownLife = $derived<api.Life>(ownLife ? kind!.life : (view?.resolved.life ?? emptyLife()));
  /** A variant that edits the life starts from the parent's and keeps what it changes. */
  function setLife(patch: Partial<api.Life>) {
    if (!kind) return;
    kind.life = { ...structuredClone(shownLife), ...patch };
  }
  const lastEnd = (xs: { from_years: number; to_years: number | null }[]) => xs.reduce((m, x) => Math.max(m, x.to_years ?? x.from_years), 0);
  function editStage(i: number, key: keyof api.Stage, raw: string) {
    const stages = structuredClone(shownLife.stages);
    (stages[i] as any)[key] = key === 'from_years' ? Number(raw) || 0 : key === 'to_years' ? (raw === '' ? null : Number(raw)) : raw;
    setLife({ stages });
  }
  function editPhase(i: number, key: keyof api.Phase, raw: string) {
    const phases = structuredClone(shownLife.phases);
    (phases[i] as any)[key] = key === 'from_years' ? Number(raw) || 0 : key === 'to_years' ? (raw === '' ? null : Number(raw)) : raw;
    setLife({ phases });
  }
  function editCulture(i: number, patch: Partial<api.CulturePointer>) {
    if (!kind) return;
    kind.cultures = kind.cultures.map((c, j) => (j === i ? { ...c, ...patch } : c));
  }
  let worlds = $state<{ id: string; name: string }[]>([]);

  const kept = $derived(kind ? Object.keys(kind.facets ?? {}).filter((s) => !view?.facets.some((f) => f.slot === s)) : []);
  const isVariant = $derived(!!kind?.extends);
  const summary = (d: Record<string, unknown>) =>
    Object.entries(d)
      .map(([k, v]) => (k === 'actions' && Array.isArray(v) ? `attacks: ${v.map((a: any) => `${a.name} ${a.dice || a.amount}`).join(', ')}` : `${k} ${v}`))
      .join(' · ');

</script>

<svelte:head><title>Monsters · Kyma</title></svelte:head>

<TopBar active="create" crumb="· Monsters" />
{#if !kind || !view}
  <main class="index">
    <h1>Monsters</h1>
    <p class="lede">A monster is a kind: what it is, in words, plus what each loaded mod needs to run it. Make variants for the ones that differ, and place as many as a fight needs.</p>
    <div class="list-acts">
      <button aria-label="New monster" class="k-primary" onclick={create}>+ New monster</button>
    </div>
    {#if !list.length}
      <p class="empty">No monsters yet. Make one here, or save one from a fight.</p>
    {/if}
    <ul>
      {#each list as k (k.id)}
        <li>
          <button aria-label="Open {k.name}" class="row" onclick={() => open(k.id)}>
            <span>{k.extends ? '↳ ' : ''}{k.name}</span>
            <span class="sub">{k.saved ? 'on your roster' : k.source === 'drafted' ? 'drafted in a fight' : 'not on your roster'}</span>
          </button>
        </li>
      {/each}
    </ul>
    {#if note}<p class="note">{note}</p>{/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  </main>
{:else}
  {#key kind.id}
    <CreateShell matCount={uses.length} note="Kyma suggests the words, you accept · each mod's numbers draft on the left" material={materialCol}>
      {#snippet bar()}
        <a aria-label="Back to Monsters" class="back" href="/create/monster">← Monsters</a>
        <span class="state">{saved === 'saved' ? 'SAVED' : saved === 'saving' ? 'SAVING…' : 'UNSAVED'}</span>
      {/snippet}

      {#snippet profile()}
      {#if kind && view}
      <InPlace label="Name" big multiline={false} placeholder="Name this kind" value={kind.name} onchange={(v) => (kind!.name = v)} />
      {#if isVariant}
        <p class="hint">A variant of <button aria-label="Open the parent {view.parent_name ?? 'kind'}" class="link" onclick={() => open(kind!.extends!)}>{view.parent_name ?? 'its parent'}</button>. Greyed answers are the parent’s; write one to change it here.</p>
      {/if}

      <div class="block">
        {#each api.WORDS as w (w.key)}
          <div class="field">
            <span>{w.label}{#if isVariant && !kind.words[w.key] && view.resolved.words[w.key]}<span class="tier"> · the parent’s</span>{/if}</span>
            <InPlace label={w.label} placeholder={isVariant && view.resolved.words[w.key] ? view.resolved.words[w.key] : w.hint} value={kind.words[w.key] ?? ''} onchange={(v) => (kind!.words[w.key] = v)} />
          </div>
        {/each}
      </div>

      <div class="block facet">
        <div class="facet-h">
          <b>Species</b>
          <span class="tier">A kind is also a species. These are design, not rules: a life, a mind, a floor for adulthood, and where its cultures are written.</span>
        </div>
        <label class="check">
          <input type="checkbox" checked={kind.mindless} onchange={(e) => (kind!.mindless = e.currentTarget.checked)} aria-label="Mindless by default" />
          <span>Mindless by default. Untick it for a species that can think and talk. Either way, one of them can be made a character that breaks from this.</span>
        </label>
        <label>
          <span>Counts as an adult from (years){view.resolved.adult_from && !kind.adult_from ? ` · the parent’s ${view.resolved.adult_from}` : ''}</span>
          <input
            type="number"
            min="19"
            value={kind.adult_from ?? ''}
            placeholder="18"
            oninput={(e) => (kind!.adult_from = e.currentTarget.value === '' ? null : Number(e.currentTarget.value))}
            aria-label="Counts as an adult from, in years"
            title="A species can raise the adult age above 18. It can never lower it."
          />
        </label>
        <span class="tier">A species can only raise this above 18, never lower it.</span>

        <div class="acts">
          <span class="sub-h">Life cycle{!ownLife && view.resolved.life.stages.length ? ' · the parent’s' : ''}</span>
          <label>
            <span>Lifespan (years)</span>
            <input type="number" min="1" value={shownLife.lifespan ?? ''} disabled={!ownLife && isVariant && !!view.resolved.life.lifespan} oninput={(e) => setLife({ lifespan: e.currentTarget.value === '' ? null : Number(e.currentTarget.value) })} aria-label="Lifespan in years" />
          </label>
          {#each shownLife.stages as st, i}
            <div class="act">
              <input value={st.name} placeholder="Stage" oninput={(e) => editStage(i, 'name', e.currentTarget.value)} aria-label="Stage {i + 1}: name" />
              <input class="n" type="number" min="0" value={st.from_years} oninput={(e) => editStage(i, 'from_years', e.currentTarget.value)} aria-label="Stage {i + 1}: from year" />
              <input class="n" type="number" min="1" value={st.to_years ?? ''} placeholder="end" oninput={(e) => editStage(i, 'to_years', e.currentTarget.value)} aria-label="Stage {i + 1}: until year" />
              <input class="wide" value={st.behavior_note} placeholder="How it is then" oninput={(e) => editStage(i, 'behavior_note', e.currentTarget.value)} aria-label="Stage {i + 1}: how it is then" />
              <button class="x" aria-label="Remove stage {st.name || i + 1}" onclick={() => setLife({ stages: shownLife.stages.filter((_, j) => j !== i) })}>✕</button>
            </div>
          {/each}
          <button aria-label="Add a stage" class="link" onclick={() => setLife({ stages: [...shownLife.stages, { name: '', from_years: lastEnd(shownLife.stages), to_years: null, behavior_note: '' }] })}>+ Add a stage</button>
          <span class="tier">Only species that change form need phases (larva, pupa, winged adult). They are notes: nothing about the body changes.</span>
          {#each shownLife.phases as ph, i}
            <div class="act">
              <input value={ph.name} placeholder="Phase" oninput={(e) => editPhase(i, 'name', e.currentTarget.value)} aria-label="Phase {i + 1}: name" />
              <input class="n" type="number" min="0" value={ph.from_years} oninput={(e) => editPhase(i, 'from_years', e.currentTarget.value)} aria-label="Phase {i + 1}: from year" />
              <input class="n" type="number" min="1" value={ph.to_years ?? ''} placeholder="end" oninput={(e) => editPhase(i, 'to_years', e.currentTarget.value)} aria-label="Phase {i + 1}: until year" />
              <input class="wide" value={ph.note} placeholder="What it is like" oninput={(e) => editPhase(i, 'note', e.currentTarget.value)} aria-label="Phase {i + 1}: what it is like" />
              <button class="x" aria-label="Remove phase {ph.name || i + 1}" onclick={() => setLife({ phases: shownLife.phases.filter((_, j) => j !== i) })}>✕</button>
            </div>
          {/each}
          <button aria-label="Add a phase" class="link" onclick={() => setLife({ phases: [...shownLife.phases, { name: '', from_years: lastEnd(shownLife.phases), to_years: null, note: '' }] })}>+ Add a phase</button>
        </div>

        <div class="acts">
          <span class="sub-h">Cultures{!kind.cultures.length && view.resolved.cultures.length ? ' · the parent’s' : ''}</span>
          <span class="tier">A culture is written where worlds and lore are written: where they live, what they have, how that shapes them. Here you only point to it.</span>
          {#each kind.cultures as c, i}
            <div class="act">
              <input value={c.name} placeholder="Culture" oninput={(e) => editCulture(i, { name: e.currentTarget.value })} aria-label="Culture {i + 1}: name" />
              <select value={c.target === 'world' ? c.id : ''} onchange={(e) => editCulture(i, e.currentTarget.value ? { target: 'world', id: e.currentTarget.value } : { target: 'open', id: '' })} aria-label="Culture {i + 1}: where it is written">
                <option value="">not written yet</option>
                {#each worlds as w (w.id)}<option value={w.id}>in {w.name}</option>{/each}
              </select>
              {#if c.target === 'world' && c.id}<a class="link" href="/create/world?id={c.id}" aria-label="Open {c.name} in its world">open ↗</a>{/if}
              <button class="x" aria-label="Remove culture {c.name || i + 1}" onclick={() => (kind!.cultures = kind!.cultures.filter((_, j) => j !== i))}>✕</button>
            </div>
          {/each}
          <button aria-label="Add a culture" class="link" onclick={() => (kind!.cultures = [...kind!.cultures, { target: 'open', id: '', name: '' }])}>+ Add a culture</button>
        </div>
      </div>

      {#each view.facets as f (f.slot)}
        {#each f.sections as sec (sec.id)}
          <div class="block facet">
            <div class="facet-h">
              <b>{f.label} · {sec.label}</b>
              <span class="tier">{sec.help}</span>
              <span class="spacer"></span>
              {#if sec.drafted}
                <button aria-label="Ask Kyma to draft {f.label} · {sec.label}" class="ask" disabled={!!drafting} onclick={() => askKyma(f.slot, sec)}>{drafting === `${f.slot}.${sec.id}` ? 'Kyma is drafting…' : '◇ Ask Kyma to draft it'}</button>
              {/if}
            </div>
            {#if drafts[`${f.slot}.${sec.id}`]}
              <div class="pending">
                <span>Kyma suggests: {summary(drafts[`${f.slot}.${sec.id}`])}</span>
                <span class="spacer"></span>
                <button aria-label="Set aside the draft for {f.label} · {sec.label}" class="k-outline small" onclick={() => dropDraft(f.slot, sec.id)}>Set aside</button>
                <button aria-label="Accept the draft for {f.label} · {sec.label}" class="k-primary small" onclick={() => acceptDraft(f.slot, sec.id)}>Accept</button>
              </div>
            {/if}
            <div class="nums">
              {#each sec.fields as d (d.id)}
                <label>
                  <span>{d.label}</span>
                  {#if d.values?.length}
                    <select
                      value={String(own(f.slot, sec.id)[d.id] ?? '')}
                      onchange={(e) => setField(f.slot, sec.id, d.id, e.currentTarget.value)}
                      aria-label={d.label}
                      title={d.help ?? ''}
                    >
                      <option value="">{folded(f.slot, sec.id)[d.id] ? `${folded(f.slot, sec.id)[d.id]} (the parent’s)` : '—'}</option>
                      {#each d.values as v (v)}<option value={v}>{v.replace(/_/g, ' ')}</option>{/each}
                    </select>
                  {:else if d.kind === 'text'}
                    <textarea
                      class="rows"
                      rows="2"
                      value={String(own(f.slot, sec.id)[d.id] ?? '')}
                      placeholder={String(folded(f.slot, sec.id)[d.id] ?? '')}
                      oninput={(e) => setField(f.slot, sec.id, d.id, e.currentTarget.value, true)}
                      aria-label="{f.label} · {sec.label}: {d.label}"
                      title={d.help ?? ''}
                    ></textarea>
                    {#if d.help}<span class="tier">{d.help}</span>{/if}
                  {:else}
                    <input
                      value={own(f.slot, sec.id)[d.id] ?? ''}
                      placeholder={String(folded(f.slot, sec.id)[d.id] ?? '')}
                      oninput={(e) => setField(f.slot, sec.id, d.id, e.currentTarget.value)}
                      aria-label={d.label}
                      title={d.help ?? ''}
                    />
                  {/if}
                </label>
              {/each}
            </div>
            {#if f.slot === 'combat'}
              <div class="acts">
                <span class="sub-h">Attacks{!ownActs(f.slot, sec.id) && acts(f.slot, sec.id).length ? (isVariant ? ' · the parent’s' : '') : ''}</span>
                {#each acts(f.slot, sec.id) as a, i}
                  <div class="act">
                    <input value={a.name} disabled={!ownActs(f.slot, sec.id)} oninput={(e) => editAct(f.slot, sec.id, i, 'name', e.currentTarget.value)} aria-label="{f.label} · {sec.label} attack {i + 1}: attack name" />
                    <input class="n" value={a.bonus} disabled={!ownActs(f.slot, sec.id)} oninput={(e) => editAct(f.slot, sec.id, i, 'bonus', e.currentTarget.value)} aria-label="{f.label} · {sec.label} attack {i + 1}: to hit" title="Added to the d20" />
                    <input class="d" value={a.dice ?? ''} placeholder={String(a.amount)} disabled={!ownActs(f.slot, sec.id)} oninput={(e) => editAct(f.slot, sec.id, i, 'dice', e.currentTarget.value)} aria-label="{f.label} · {sec.label} attack {i + 1}: damage dice" />
                    <select value={a.reach} disabled={!ownActs(f.slot, sec.id)} onchange={(e) => editAct(f.slot, sec.id, i, 'reach', e.currentTarget.value)} aria-label="{f.label} · {sec.label} attack {i + 1}: reach">
                      <option value="engaged">engaged</option><option value="near">near</option><option value="far">far</option>
                    </select>
                    {#if ownActs(f.slot, sec.id)}<button class="x" aria-label="Remove {a.name}" onclick={() => setActs(f.slot, sec.id, acts(f.slot, sec.id).filter((_, j) => j !== i))}>✕</button>{/if}
                  </div>
                {/each}
                {#if ownActs(f.slot, sec.id)}
                  <button aria-label="Add an attack to {f.label} · {sec.label}" class="link" onclick={() => setActs(f.slot, sec.id, [...acts(f.slot, sec.id), { name: 'Strike', bonus: 2, amount: 3, dice: '1d6', reach: 'engaged' }])}>+ Add an attack</button>
                {:else}
                  <button aria-label="Change the attacks in {f.label} · {sec.label}" class="link" onclick={() => setActs(f.slot, sec.id, acts(f.slot, sec.id).length ? acts(f.slot, sec.id) : [{ name: 'Strike', bonus: 2, amount: 3, dice: '1d6', reach: 'engaged' }])}>{acts(f.slot, sec.id).length ? 'Change the attacks here' : '+ Add an attack'}</button>
                {/if}
              </div>
            {/if}
          </div>
        {/each}
      {/each}

      {#each kept as slot (slot)}
        <p class="hint">Kept for {slot}, which isn’t loaded now: {Object.keys(kind.facets[slot] ?? {}).join(', ')}.</p>
      {/each}

      {#if view.variants.length}
        <p class="hint">Variants: {#each view.variants as [id, n], i}{i ? ', ' : ''}<button aria-label="Open the variant {n}" class="link" onclick={() => open(id)}>{n}</button>{/each}</p>
      {/if}

      <footer>
        <button aria-label="Make a variant" class="k-outline" onclick={makeVariant}>Make a variant</button>
        <button aria-label={kind.saved ? 'Take off my roster' : 'Put on my roster'} class="k-outline" onclick={toggleSaved}>{kind.saved ? 'Take off my roster' : 'Put on my roster'}</button>
        <span class="spacer"></span>
        {#if view.placed}<span class="hint">In {view.placed} fight{view.placed === 1 ? '' : 's'} so far</span>{/if}
        <button aria-label="Forget this kind" class="link danger" onclick={forget}>Forget</button>
      </footer>
      {#if note}<p class="note">{note}</p>{/if}
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      {/if}
      {/snippet}

      {#snippet kyma()}
        <AssistPanel ops={kindOps(kind!.id)} draftKey={`assist:kind:${kind!.id}`} labels={api.KIND_ASSIST_LABELS} beforeChange={settle} onchange={(v: api.KindAssistView) => fromKyma(v.kind)} />
      {/snippet}
    </CreateShell>
  {/key}
{/if}

{#snippet materialCol()}
  <Materials {uses} options={materials} selfId={kind?.id ?? ''} selfKind="monster" selfName={kind?.name ?? ''} onchange={pullIn} />
{/snippet}

<style>
  .index {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 22px 32px 60px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    max-width: 760px;
    width: 100%;
    margin: 0 auto;
  }
  .index > * {
    flex: none;
  }
  .list-acts button {
    width: auto;
  }
  .back {
    font-size: 13px;
    color: var(--ink2);
    text-decoration: none;
    white-space: nowrap;
  }
  .list-acts button {
    width: 100%;
    padding: 8px 12px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .row {
    width: 100%;
    text-align: left;
    display: flex;
    flex-direction: column;
    padding: 8px 6px;
    border: none;
    border-bottom: 1px solid var(--line);
    background: transparent;
    color: var(--ink);
    font-size: 14px;
  }
  .sub {
    font-size: 12px;
    color: var(--muted);
  }
  .empty,
  .hint,
  .note {
    font-size: 13.5px;
    color: var(--muted);
    margin: 0;
  }
  h1 {
    font: 400 34px var(--prose);
    margin: 0;
  }
  .lede {
    color: var(--ink2);
    margin: 2px 0 0;
  }
  .state {
    font: 500 11px var(--mono);
    color: var(--muted);
    letter-spacing: 0.08em;
  }
  .block {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .facet {
    border-top: 1px solid var(--line);
    padding-top: 12px;
  }
  .facet-h {
    display: flex;
    align-items: baseline;
    gap: 10px;
    flex-wrap: wrap;
  }
  label,
  .field {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12.5px;
    color: var(--ink2);
  }
  .block input,
  .block select {
    padding: 6px 9px;
    border: 1px solid var(--edge);
    border-radius: var(--r-input);
    background: var(--raise);
    color: var(--ink);
    font: 14px var(--ui);
  }
  .check {
    flex-direction: row;
    align-items: flex-start;
    gap: 8px;
  }
  .check input {
    width: auto;
    margin-top: 3px;
  }
  textarea.rows {
    width: min(100%, 420px);
    padding: 6px 9px;
    border: 1px solid var(--edge);
    border-radius: var(--r-input);
    background: var(--raise);
    color: var(--ink);
    font: 14px var(--ui);
    resize: vertical;
  }
  .act .wide {
    flex: 1 1 200px;
  }
  .nums {
    display: flex;
    gap: 12px;
    flex-wrap: wrap;
  }
  .nums input {
    width: 90px;
  }
  .acts {
    display: flex;
    flex-direction: column;
    gap: 6px;
    align-items: flex-start;
  }
  .act {
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
  }
  .act .n {
    width: 56px;
  }
  .act .d {
    width: 90px;
  }
  .sub-h {
    font-size: 12.5px;
    color: var(--ink2);
  }
  .pending {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
    padding: 8px 10px;
    border: 1px dashed var(--kyma);
    border-radius: 9px;
    font-size: 13.5px;
  }
  .ask {
    color: var(--kyma);
    font-size: 13px;
    background: transparent;
    border: none;
  }
  .tier {
    font-size: 12px;
    color: var(--muted);
  }
  footer {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    border-top: 1px solid var(--line);
    padding-top: 12px;
  }
  footer button {
    padding: 6px 12px;
  }
  .spacer {
    flex: 1;
  }
  .x {
    padding: 2px 7px;
    color: var(--muted);
    font-size: 13px;
  }
  .link {
    background: transparent;
    border: none;
    padding: 0;
    color: var(--muted);
    text-decoration: underline dotted;
    font-size: 13.5px;
  }
  .danger {
    color: var(--hostile);
  }
  .error {
    color: var(--hostile);
    font-size: 13.5px;
    margin: 0;
  }
</style>
