<script lang="ts">
  // Items and settings (D-059) in the one Create layout (D-191): the list of
  // yours, and one open in profile / With Kyma / Materials. A thing is a kind
  // and a handful of fields; edits save as you go, and a version is cut when
  // you leave it or export it, only if something changed.
  // Export writes SillyTavern world info, one lorebook entry per thing.
  import { onMount, untrack } from 'svelte';
  import { beforeNavigate, goto } from '$app/navigation';
  import { page } from '$app/state';
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import AssistPanel from '$lib/kyma/components/create/AssistPanel.svelte';
  import InPlace from '$lib/kyma/components/create/InPlace.svelte';
  import CreateShell from '$lib/kyma/components/create/CreateShell.svelte';
  import Materials from '$lib/kyma/components/create/Materials.svelte';
  import { listMaterials, setUses, usesOf, type MaterialOption, type Use } from '$lib/kyma/create/materials';
  import type { AssistOps } from '$lib/kyma/create/contracts';
  import { isTauri } from '$lib/kyma/library';
  import * as api from '$lib/kyma/things/api';
  import type { FieldDef, Thing, ThingKind, ThingSummary, ThingView, VersionInfo } from '$lib/kyma/things/api';
  import { setDraftScope } from '$lib/kyma/drafts';

  // Fields on this profile keep unsent typing per thing (drafts.ts).
  setDraftScope(() => (thing ? `thing:${thing.id}` : null));

  const kind = $derived<ThingKind>(page.url.searchParams.get('kind') === 'setting' ? 'setting' : 'item');
  const thingId = $derived(page.url.searchParams.get('id'));
  const noun = $derived(api.NOUN[kind]);

  let list = $state<ThingSummary[]>([]);
  let thing = $state<Thing | null>(null);
  let defs = $state<FieldDef[]>([]);
  let versions = $state<VersionInfo[]>([]);
  let saved = $state<'saved' | 'saving' | 'unsaved'>('saved');
  let error = $state('');
  let note = $state('');
  let confirmDelete = $state(false);

  let uses = $state<Use[]>([]);
  let materials = $state<MaterialOption[]>([]);
  const say = page.url.searchParams.get('say') ?? '';
  const sayFor = page.url.searchParams.get('id');
  const thingOps = (id: string): AssistOps => ({
    load: (open) => api.thingAssist(id, open),
    send: (line, focus) => api.thingAssistSend(id, line, focus),
    resolve: (pid, accept, value) => api.thingAssistResolve(id, pid, accept, value)
  });
  const labels = $derived(Object.fromEntries(defs.map((d) => [d.key, d.gm_only ? `${d.label} (GM only)` : d.label])));

  // Short fields get one line; the rest are prose.
  const ONE_LINE = new Set(['name', 'mood', 'tags', 'whereabouts']);

  onMount(() => {
    refreshList();
    listMaterials().then((m) => (materials = m)).catch(() => {});
  });

  let listedKind = '';
  $effect(() => {
    if (kind !== listedKind) {
      listedKind = kind;
      refreshList();
    }
  });

  function refreshList() {
    api.listThings(kind).then((l) => (list = l)).catch((e) => (error = String(e)));
  }

  function take(v: ThingView) {
    lastSent = JSON.stringify(v.thing);
    thing = v.thing;
    defs = v.fields;
    versions = v.versions;
    saved = 'saved';
    confirmDelete = false;
  }

  // Open whichever thing the address names; leaving one cuts its version.
  let opened = '';
  $effect(() => {
    const id = thingId;
    if (!id && opened) {
      // Back to the list (or the other kind's tab): keep what you left.
      leave(opened);
      opened = '';
      thing = null;
    }
    if (!id || id === opened) return;
    const prev = opened;
    opened = id;
    if (prev) leave(prev);
    api.getThing(id).then(take).catch((e) => (error = String(e)));
    uses = [];
    usesOf(kind, id).then((u) => opened === id && (uses = u)).catch(() => {});
  });

  function pullIn(u: Use[]) {
    if (!thing) return;
    uses = u;
    setUses(thing.kind, thing.id, u).then((kept) => (uses = kept)).catch((e) => (error = String(e)));
  }

  async function leave(id: string) {
    if (thing?.id === id) await settle();
    await api.snapshotThing(id).catch(() => {});
    refreshList();
  }
  beforeNavigate((nav) => {
    if (opened && nav.to?.url.pathname !== '/create/thing') leave(opened);
  });

  // Save as you go.
  let timer: ReturnType<typeof setTimeout> | undefined;
  let lastSent = '';
  $effect(() => {
    if (!thing) return;
    const body = JSON.stringify(thing);
    if (body === lastSent) return;
    saved = 'unsaved';
    clearTimeout(timer);
    timer = setTimeout(() => save(body), 600);
  });

  async function save(body: string) {
    if (!thing) return;
    lastSent = body;
    saved = 'saving';
    try {
      const v = await api.saveThing(JSON.parse(body));
      thing.provenance = v.thing.provenance;
      lastSent = JSON.stringify(thing);
      versions = v.versions;
      if (JSON.stringify(thing) === lastSent) saved = 'saved';
      refreshList();
    } catch (e) {
      error = String(e);
      saved = 'unsaved';
    }
  }

  /** Save what you typed before Kyma reads or changes the thing. */
  async function settle() {
    clearTimeout(timer);
    if (thing && JSON.stringify(thing) !== lastSent) await save(JSON.stringify(thing));
  }

  async function create() {
    try {
      const v = await api.newThing(kind);
      take(v);
      if (opened) leave(opened);
      opened = v.thing.id;
      refreshList();
      goto(`/create/thing?kind=${kind}&id=${encodeURIComponent(v.thing.id)}`, { replaceState: true });
    } catch (e) {
      error = String(e);
    }
  }

  async function remove() {
    if (!thing) return;
    await api.deleteThing(thing.id).catch((e) => (error = String(e)));
    thing = null;
    opened = '';
    refreshList();
    goto(`/create/thing?kind=${kind}`, { replaceState: true });
  }

  async function exportIt(ids: string[], name: string) {
    if (!isTauri() || !ids.length) return;
    try {
      await settle();
      const { save: pick } = await import('@tauri-apps/plugin-dialog');
      const safe = name.replace(/[\\/:*?"<>|]+/g, ' ').trim() || noun.one;
      const path = await pick({ defaultPath: `${safe}.json`, filters: [{ name: 'SillyTavern lorebook', extensions: ['json'] }] });
      if (!path) return;
      await api.exportThings(ids, path);
      note = `Exported to ${path.split(/[\\/]/).pop()}`;
    } catch (e) {
      error = String(e);
    }
  }

  function value(key: string): string {
    const v = thing?.fields[key];
    return Array.isArray(v) ? v.join(', ') : (v ?? '');
  }
  function set(d: FieldDef, text: string) {
    if (!thing) return;
    if (d.list) thing.fields[d.key] = text.split(',').map((x) => x.trim()).filter(Boolean);
    else thing.fields[d.key] = text;
  }

  const name = $derived(thing ? value('name') : '');
  const latest = $derived(versions.at(-1));

  /** A new thing opens on its name, ready to be named. */
  let nameBox = $state<ReturnType<typeof InPlace>>();
  $effect(() => {
    if (thing && nameBox && !untrack(() => name) && !say) nameBox.open();
  });
</script>

<TopBar active="create" crumb={kind === 'setting' ? '· Settings (places)' : '· Items'} />

{#if !thing}
  <main class="index">
    <header>
      <h1>{noun.many}</h1>
      <p class="lede">
        {kind === 'item'
          ? 'Things people carry, find, trade or fight over: what they look like, what they do, where they came from.'
          : 'Places a story can go: what you see, how it feels, who is there, what it hides.'}
      </p>
    </header>
    <div class="kinds" role="tablist" aria-label="Kind">
      <a aria-label="Items tab" role="tab" aria-selected={kind === 'item'} class:on={kind === 'item'} href="/create/thing?kind=item">Items</a>
      <a aria-label="Settings tab" role="tab" aria-selected={kind === 'setting'} class:on={kind === 'setting'} href="/create/thing?kind=setting">Settings</a>
    </div>
    <div class="list-acts">
      <button aria-label="New {noun.one}" class="k-primary" onclick={create}>+ New {noun.one}</button>
      <button aria-label="Export all {noun.many} as a lorebook"
        class="k-outline"
        disabled={!isTauri() || !list.some((t) => t.name)}
        onclick={() => exportIt(list.filter((t) => t.name).map((t) => t.id), `${noun.many} lorebook`)}>⇩ Export all as a lorebook</button
      >
    </div>
    {#if error}<p class="error" role="alert">✕ {error} <button aria-label="Dismiss the error" class="x" onclick={() => (error = '')}>dismiss</button></p>{/if}
    {#if note}<p class="note" aria-live="polite">{note} <button aria-label="Dismiss the note" class="x" onclick={() => (note = '')}>✕</button></p>{/if}
    <span class="k-label">Your {noun.many.toLowerCase()}</span>
    {#if list.length}
      <ul>
        {#each list as t (t.id)}
          <li>
            <a aria-label="Open {t.name || noun.empty}" class="row" href="/create/thing?kind={kind}&id={encodeURIComponent(t.id)}">
              <b>{t.name || noun.empty}</b>
              <span class="sub">{t.versions ? `v${t.versions}` : 'not saved as a version yet'}{t.blurb ? ` · ${t.blurb}` : ''}</span>
            </a>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="empty">None yet. Start one here or on the Create front page.</p>
    {/if}
  </main>
{:else}
  {#key thing.id}
    <CreateShell matCount={uses.length} note="Kyma suggests, you accept · every field stays yours to edit" material={materialCol}>
      {#snippet bar()}
        <a aria-label="Back to {noun.many}" class="back" href="/create/thing?kind={kind}">← {noun.many}</a>
        <span class="state" aria-live="polite">{saved === 'saved' ? 'Saved' : saved === 'saving' ? 'Saving…' : 'Editing'}</span>
        <span class="spacer"></span>
        <button aria-label="Export {name || noun.one}" class="k-outline small" disabled={!isTauri() || !name.trim()} title={name.trim() ? 'Keeps a version, then writes SillyTavern world info' : 'Give it a name first'} onclick={() => exportIt([thing!.id], name)}
          >⇩ Export</button
        >
      {/snippet}

      {#snippet profile()}
        {#if error}<p class="error" role="alert">✕ {error} <button aria-label="Dismiss the error" class="x" onclick={() => (error = '')}>dismiss</button></p>{/if}
        {#if note}<p class="note" aria-live="polite">{note} <button aria-label="Dismiss the note" class="x" onclick={() => (note = '')}>✕</button></p>{/if}
        <InPlace bind:this={nameBox} label="Name" big multiline={false} placeholder={noun.empty} value={name} onchange={(v) => set(defs[0], v)} />

        <section class="block">
          {#each defs.filter((d) => d.key !== 'name') as d (d.key)}
            <div class="field" class:gm={d.gm_only}>
              <span>
                {d.label}
                {#if d.gm_only}<span class="tier">GM only · never shown to the model</span>{/if}
                {#if thing!.provenance[d.key] === 'assisted'}<span class="from" title="Accepted from Kyma">◇ from Kyma</span>{/if}
              </span>
              <InPlace label={d.label} multiline={!ONE_LINE.has(d.key)} font={ONE_LINE.has(d.key) ? 'ui' : 'prose'} placeholder={d.list ? 'comma, separated' : d.hint} value={value(d.key)} onchange={(v) => set(d, v)} />
            </div>
          {/each}
        </section>

        <footer>
          <span class="ver">
            {#if latest}v{latest.seq} · {latest.origin === 'assisted' ? 'with Kyma' : 'by hand'}{:else}Not a version yet{/if}
          </span>
          <span class="spacer"></span>
          {#if confirmDelete}
            <button aria-label="Delete the {noun.one} for good" class="k-outline danger" onclick={remove}>Delete</button>
            <button aria-label="Keep the {noun.one}" class="k-outline" onclick={() => (confirmDelete = false)}>Keep it</button>
          {:else}
            <button aria-label="Delete this {noun.one}" class="link" onclick={() => (confirmDelete = true)}>Delete this {noun.one}</button>
          {/if}
        </footer>
      {/snippet}

      {#snippet kyma()}
        <AssistPanel
          ops={thingOps(thing!.id)} draftKey={`assist:thing:${thing!.id}`}
          {labels}
          initial={thing!.id === sayFor ? say : ''}
          beforeChange={settle}
          onchange={(v: api.ThingAssistView) => {
            take(v.thing);
            refreshList();
          }}
        />
      {/snippet}
    </CreateShell>
  {/key}
{/if}

{#snippet materialCol()}
  <Materials {uses} options={materials} selfId={thing?.id ?? ''} selfKind={thing?.kind ?? ''} selfName={name} onchange={pullIn} />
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
  .kinds {
    max-width: 280px;
  }
  .list-acts {
    flex-direction: row !important;
  }
  .back {
    font-size: 13px;
    color: var(--ink2);
    text-decoration: none;
    white-space: nowrap;
  }
  .small {
    font-size: 13px;
    padding: 5px 12px;
    white-space: nowrap;
  }
  .kinds {
    display: flex;
    gap: 6px;
  }
  .kinds a {
    flex: 1;
    text-align: center;
    padding: 5px 0;
    border-radius: 9px;
    border: 1px solid var(--edge);
    color: var(--ink2);
    text-decoration: none;
    font-size: 13px;
    font-weight: 600;
  }
  .kinds a.on {
    background: var(--ink);
    color: var(--bg);
    border-color: var(--ink);
  }
  .list-acts {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .list-acts button {
    padding: 8px 12px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .row {
    display: flex;
    flex-direction: column;
    padding: 8px 6px;
    border-bottom: 1px solid var(--line);
    color: var(--ink);
    text-decoration: none;
    font-size: 14px;
  }
  .sub {
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .empty,
  .note,
  .ver {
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
  .field {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12.5px;
    color: var(--ink2);
  }
  .gm {
    color: var(--gm);
  }
  .tier {
    font-size: 12px;
    color: var(--muted);
    margin-left: 6px;
  }
  .from {
    font-size: 11.5px;
    color: var(--kyma);
    margin-left: 8px;
  }
  footer {
    display: flex;
    align-items: center;
    gap: 12px;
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
    color: var(--muted);
    text-decoration: underline dotted;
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
