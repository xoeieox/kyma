<script lang="ts">
  import SeamsLine from '$lib/kyma/components/SeamsLine.svelte';
  import ShareButton from '$lib/kyma/components/ShareButton.svelte';
  // Worlds in the one Create layout (D-191, D-205): every world starts from a
  // named center and grows outward along the axis (Above, Here, Below) and the
  // wheel (spokes that feed or check each other). The profile holds the seed,
  // the axis tree and the wheel, edited in place (D-193); the center walks the
  // interview with Kyma (W2, W3): it reflects what your center holds, reads
  // what you pull in (Re-root, lorebooks), suggests centers, and proposes
  // entries and spokes that wait on the profile until you accept them. Seal
  // (W4) derives the world's primitives for review and marks a version
  // sealed. Edits save as you go; a version is cut when you leave it or
  // export it, and a changed center is a new version of the same world (D-206).
  import { onMount, untrack } from 'svelte';
  import { beforeNavigate, goto } from '$app/navigation';
  import { page } from '$app/state';
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import InPlace from '$lib/kyma/components/create/InPlace.svelte';
  import CreateShell from '$lib/kyma/components/create/CreateShell.svelte';
  import Materials from '$lib/kyma/components/create/Materials.svelte';
  import LorebookPanel from '$lib/kyma/components/LorebookPanel.svelte';
  import CouldBe from '$lib/kyma/components/CouldBe.svelte';
  import Slots from '$lib/kyma/components/create/Slots.svelte';
  import AssistPanel from '$lib/kyma/components/create/AssistPanel.svelte';
  import type { AssistOps } from '$lib/kyma/create/contracts';
  import { listMaterials, setUses, usesOf, type MaterialOption, type Use } from '$lib/kyma/create/materials';
  import { isTauri } from '$lib/kyma/library';
  import * as api from '$lib/kyma/worlds/api';
  import type { Entry, Layer, Primitive, Spoke, Step, VersionInfo, World, WorldSummary } from '$lib/kyma/worlds/api';
  import { setDraftScope } from '$lib/kyma/drafts';

  // Fields on this profile keep unsent typing per thing (drafts.ts).
  setDraftScope(() => (world ? `world:${world.id}` : null));

  const worldId = $derived(page.url.searchParams.get('id'));

  let list = $state<WorldSummary[]>([]);
  let world = $state<World | null>(null);
  let versions = $state<VersionInfo[]>([]);
  let slotViews = $state<api.SlotView[]>([]);
  let saved = $state<'saved' | 'saving' | 'unsaved'>('saved');
  let error = $state('');
  let note = $state('');
  let confirmDelete = $state(false);
  let uses = $state<Use[]>([]);
  let materials = $state<MaterialOption[]>([]);

  onMount(() => {
    refreshList();
    listMaterials().then((m) => (materials = m)).catch(() => {});
  });

  function refreshList() {
    api.listWorlds().then((l) => (list = l)).catch((e) => (error = String(e)));
  }

  function take(v: api.WorldView) {
    world = { ...v.world, slots: (v.world.slots ?? []) as api.Slot[] };
    lastSent = JSON.stringify(world);
    versions = v.versions;
    slotViews = v.slots ?? [];
    saved = 'saved';
    confirmDelete = false;
  }

  // Open whichever world the address names; leaving one cuts its version.
  let opened = '';
  $effect(() => {
    const id = worldId;
    if (!id && opened) {
      leave(opened);
      opened = '';
      world = null;
    }
    if (!id || id === opened) return;
    const prev = opened;
    opened = id;
    if (prev) leave(prev);
    api.getWorld(id).then(take).catch((e) => (error = String(e)));
    uses = [];
    usesOf('world', id).then((u) => opened === id && (uses = u)).catch(() => {});
  });

  async function leave(id: string) {
    if (world?.id === id) await settle();
    await api.snapshotWorld(id).catch(() => {});
    refreshList();
  }
  beforeNavigate((nav) => {
    if (opened && nav.to?.url.pathname !== '/create/world') leave(opened);
  });

  // Save as you go.
  let timer: ReturnType<typeof setTimeout> | undefined;
  let lastSent = '';
  $effect(() => {
    if (!world) return;
    const body = JSON.stringify(world);
    if (body === lastSent) return;
    saved = 'unsaved';
    clearTimeout(timer);
    timer = setTimeout(() => save(body), 600);
  });

  async function save(body: string) {
    if (!world) return;
    lastSent = body;
    saved = 'saving';
    try {
      const v = await api.saveWorld(JSON.parse(body));
      world.provenance = v.world.provenance;
      lastSent = JSON.stringify(world);
      versions = v.versions;
      slotViews = v.slots ?? slotViews;
      if (JSON.stringify(world) === lastSent) saved = 'saved';
      refreshList();
    } catch (e) {
      error = String(e);
      saved = 'unsaved';
    }
  }

  /** Save what you typed before the backend changes the world. */
  async function settle() {
    clearTimeout(timer);
    if (world && JSON.stringify(world) !== lastSent) await save(JSON.stringify(world));
  }

  async function create() {
    try {
      const v = await api.newWorld();
      take(v);
      if (opened) leave(opened);
      opened = v.world.id;
      refreshList();
      goto(`/create/world?id=${encodeURIComponent(v.world.id)}`, { replaceState: true });
    } catch (e) {
      error = String(e);
    }
  }

  async function remove() {
    if (!world) return;
    await api.deleteWorld(world.id).catch((e) => (error = String(e)));
    world = null;
    opened = '';
    refreshList();
    goto('/create/world', { replaceState: true });
  }

  async function exportIt() {
    if (!isTauri() || !world) return;
    try {
      await settle();
      const { save: pick } = await import('@tauri-apps/plugin-dialog');
      const safe = world.name.replace(/[\\/:*?"<>|]+/g, ' ').trim() || 'World';
      const path = await pick({ defaultPath: `${safe}.json`, filters: [{ name: 'SillyTavern lorebook', extensions: ['json'] }] });
      if (!path) return;
      await api.exportWorld(world.id, path);
      take(await api.getWorld(world.id));
      note = `Exported to ${path.split(/[\\/]/).pop()}`;
    } catch (e) {
      error = String(e);
    }
  }

  let splitLong = $state(true);

  async function importNotesAsWorld() {
    if (!isTauri()) return;
    try {
      const { open: pick } = await import('@tauri-apps/plugin-dialog');
      const dir = await pick({ directory: true, multiple: false });
      if (typeof dir !== 'string') return;
      const r = await api.importVaultNew(dir, splitLong);
      refreshList();
      goto(`/create/world?id=${encodeURIComponent(r.id)}`);
      note = `Read ${r.entries} ${r.entries === 1 ? 'entry' : 'entries'} from the folder${r.skipped.length ? ` (left ${r.skipped.length}: ${r.skipped.slice(0, 2).join('; ')})` : ''}. The world is a draft: name its center when you know it.`;
    } catch (e) {
      error = String(e);
    }
  }

  // ── Notes: the world as a folder of markdown (Obsidian and the like) ──
  let vault = $state<{ dir: string; plan: api.VaultPlan; accept: string[]; takeFile: string[] } | null>(null);

  /** Asked once per world, at the first Notes action: who is the source of truth (D-352). */
  let ownerAsk = $state<null | { then: 'export' | 'read' }>(null);

  async function withOwner(then: 'export' | 'read') {
    if (!isTauri() || !world) return;
    try {
      if ((await api.vaultOwner(world.id)) === null) {
        ownerAsk = { then };
        return;
      }
      await (then === 'export' ? exportNotes() : readNotes());
    } catch (e) {
      error = String(e);
    }
  }

  async function chooseOwner(owner: 'kyma' | 'vault') {
    if (!world || !ownerAsk) return;
    const then = ownerAsk.then;
    ownerAsk = null;
    try {
      await api.setVaultOwner(world.id, owner);
      await (then === 'export' ? exportNotes() : readNotes());
    } catch (e) {
      error = String(e);
    }
  }

  async function exportNotes() {
    if (!isTauri() || !world) return;
    try {
      await settle();
      const { open: pick } = await import('@tauri-apps/plugin-dialog');
      const dir = await pick({ directory: true, multiple: false });
      if (typeof dir !== 'string') return;
      const r = await api.exportVault(world.id, dir);
      take(await api.getWorld(world.id));
      note = `Wrote ${r.notes} notes to ${dir.split(/[\\/]/).pop()}${r.foreign ? ` (${r.foreign} from other authors as names only)` : ''}`;
    } catch (e) {
      error = String(e);
    }
  }

  async function readNotes() {
    if (!isTauri() || !world) return;
    try {
      await settle();
      const { open: pick } = await import('@tauri-apps/plugin-dialog');
      const dir = await pick({ directory: true, multiple: false });
      if (typeof dir !== 'string') return;
      const plan = await api.planVault(world.id, dir);
      if (!plan.diff.changes.length) {
        note = `Nothing changed in those notes (${plan.diff.same} the same).`;
        return;
      }
      vault = {
        dir,
        plan,
        accept: plan.diff.changes.filter((c) => c.kind !== 'conflict' || c.take_file_default).map((c) => c.key),
        takeFile: plan.diff.changes.filter((c) => c.kind === 'conflict' && c.take_file_default).map((c) => c.key)
      };
    } catch (e) {
      error = String(e);
    }
  }

  function flip(list: string[], key: string): string[] {
    return list.includes(key) ? list.filter((k) => k !== key) : [...list, key];
  }

  async function applyNotes() {
    if (!world || !vault) return;
    try {
      const r = await api.applyVault(world.id, vault.dir, vault.accept, vault.takeFile);
      vault = null;
      take(await api.getWorld(world.id));
      note = `Took ${r.added} new, ${r.changed} changed, ${r.removed} set aside${r.kept_kyma ? `; kept Kyma's words on ${r.kept_kyma}` : ''}.`;
    } catch (e) {
      error = String(e);
    }
  }

  // ── Materials: Inspire, Link, Re-root ──
  async function pullIn(next: Use[]) {
    if (!world) return;
    const id = world.id;
    const fresh = next.filter((u) => u.verb === 're-root' && !uses.some((o) => o.materialId === u.materialId && o.verb === 're-root'));
    uses = next;
    try {
      uses = await setUses('world', id, next);
      if (fresh.length) {
        await settle();
        let v: api.WorldView | null = null;
        for (const u of fresh) v = await api.rerootInto(id, u.kind ?? 'character', u.materialId);
        if (v) take(v);
      }
    } catch (e) {
      error = String(e);
    }
  }

  async function importBook() {
    if (!isTauri() || !world) return;
    try {
      await settle();
      const { open: pick } = await import('@tauri-apps/plugin-dialog');
      const path = await pick({ multiple: false, filters: [{ name: 'Lorebook or card', extensions: ['json', 'png'] }] });
      if (!path || Array.isArray(path)) return;
      const before = world.entries.length;
      take(await api.importLorebook(world.id, path));
      const n = (world?.entries.length ?? 0) - before;
      note = n ? `${n} lore ${n === 1 ? 'entry' : 'entries'} waiting. Ask Kyma to place them.` : 'Everything in that book is already here.';
    } catch (e) {
      error = String(e);
    }
  }

  // ── Kyma's world conversation (W2, W3) ──
  const worldOps = (id: string): AssistOps => ({
    load: (open) => api.worldAssist(id, open),
    send: (line, focus) => api.worldAssistSend(id, line, focus),
    resolve: (pid, accept, value) => api.worldAssistResolve(id, pid, accept, value)
  });

  // ── Pending entries and spokes ──
  const pending = $derived(world?.entries.filter((e) => e.pending) ?? []);
  const pendingSpokes = $derived(world?.spokes.filter((s) => s.pending) ?? []);

  async function resolve(id: string, accept: boolean) {
    if (!world) return;
    try {
      await settle();
      take(await api.resolveEntry(world.id, id, accept));
    } catch (err) {
      error = String(err);
    }
  }

  async function acceptAll() {
    for (const s of [...pendingSpokes]) await resolve(s.id, true);
    for (const e of [...pending]) await resolve(e.id, true);
  }

  const titleOf = (id: string | null | undefined) => world?.entries.find((x) => x.id === id)?.title || 'an entry';
  function proposedBy(e: Entry): string {
    if (e.origin === 'play') return `sent back · from the story ${e.source?.name ?? ''}`;
    if (e.origin === 'reroot') return e.source?.kind === 'lorebook' ? `pulled in · from the lorebook ${e.source.name}` : `re-rooted · from ${e.source?.kind ?? ''} ${e.source?.name ?? ''}`;
    return e.replaces ? `from Kyma · replaces ${titleOf(e.replaces)}` : 'from Kyma';
  }

  // ── The seal (W4) ──
  let deriving = $state(false);
  const pendingPrims = $derived(world?.primitives.filter((p) => p.pending) ?? []);
  const primsOn = (l: Primitive['layer']) => world?.primitives.filter((p) => p.layer === l) ?? [];
  async function derive() {
    if (!world || deriving) return;
    deriving = true;
    error = '';
    try {
      await settle();
      take(await api.deriveWorld(world.id));
    } catch (e) {
      error = String(e);
    } finally {
      deriving = false;
    }
  }
  async function seal() {
    if (!world) return;
    try {
      await settle();
      take(await api.sealWorld(world.id));
      note = `Sealed as v${versions.at(-1)?.seq ?? ''}. Stories can now be played in it.`;
    } catch (e) {
      error = String(e);
    }
  }

  // ── Slots (D-276) ──
  async function fillSlot(slotId: string, kind: string, materialId: string) {
    if (!world) return;
    try {
      await settle();
      take(await api.fillSlot(world.id, slotId, kind, materialId));
    } catch (e) {
      error = String(e);
    }
  }
  async function writeSlot(slotId: string, title: string, text: string) {
    if (!world) return;
    try {
      await settle();
      take(await api.writeInSlot(world.id, slotId, title, text));
    } catch (e) {
      error = String(e);
    }
  }

  // ── Editing ──
  function entriesOn(layer: Layer): Entry[] {
    return world?.entries.filter((e) => e.layer === layer) ?? [];
  }
  const offAxis = $derived(world?.entries.filter((e) => !e.layer) ?? []);

  function addEntry(layer: Layer | null, title = '', text = '', spoke: string | null = null) {
    if (!world) return;
    world.entries.push({
      id: api.newId(),
      kind: layer ? api.LAYER_KIND[layer] : 'theme',
      title,
      text,
      layer,
      spoke,
      origin: 'desk',
      source: null,
      pending: false,
      diverges: null
    });
  }

  function dropEntry(id: string) {
    if (!world) return;
    world.entries = world.entries.filter((e) => e.id !== id);
  }

  function addSpoke(name = '', nature = '') {
    if (!world) return;
    world.spokes.push({ id: api.newId(), name, nature, ties: [], pending: false });
  }

  function dropSpoke(id: string) {
    if (!world) return;
    world.spokes = world.spokes.filter((s) => s.id !== id).map((s) => ({ ...s, ties: s.ties.filter((t) => t.to !== id) }));
    for (const e of world.entries) if (e.spoke === id) e.spoke = null;
  }

  function addTie(s: Spoke, how: 'generates' | 'overcomes', to: string) {
    if (!to || s.ties.some((t) => t.how === how && t.to === to)) return;
    s.ties.push({ how, to });
  }

  const spokeName = (id: string | null) => world?.spokes.find((s) => s.id === id)?.name || 'an unnamed spoke';

  // ── The interview's steps: where Kyma steers next ──
  function done(s: Step): boolean {
    if (!world) return false;
    if (s === 'seed') return !!world.center.trim();
    if (s === 'wheel') return world.spokes.some((x) => !x.pending);
    return world.entries.some((e) => e.layer === s && !e.pending);
  }
  function goStep(s: Step) {
    if (world) world.step = s;
  }
  const stepInfo = $derived(api.STEPS.find((s) => s.key === (world?.step ?? 'seed')) ?? api.STEPS[0]);

  const latest = $derived(versions.at(-1));
  /** The open world, inside the markup that only shows when one is open. */
  const W = $derived(world as World);

  let nameBox = $state<ReturnType<typeof InPlace>>();
  $effect(() => {
    if (world && nameBox && !untrack(() => world!.name) && untrack(() => world!.center)) nameBox.open();
  });
</script>

<TopBar active="create" crumb="· Worlds" />

{#if !world}
  <main class="index">
    <header>
      <h1>Worlds</h1>
      <p class="lede">Every world starts from its center: the one thing everything else exists because of. From there it grows down and up (Above, Here, Below) and outward (the wheel).</p>
    </header>
    <div class="list-acts">
      <button aria-label="New world" class="k-primary" onclick={create}>+ New world</button>
      <button aria-label="Make a world from a folder of notes" class="k-outline" disabled={!isTauri()} title="Read a folder of markdown notes (an Obsidian vault, say) as a draft world; every note comes in as it is written" onclick={importNotesAsWorld}>⇧ From a folder of notes</button>
      <label class="muted"><input type="checkbox" aria-label="Split long notes at their headings" bind:checked={splitLong} /> Split long notes at their headings</label>
    </div>
    {#if error}<p class="error" role="alert">✕ {error} <button aria-label="Dismiss the error" class="x" onclick={() => (error = '')}>dismiss</button></p>{/if}
    <span class="k-label">Your worlds</span>
    {#if list.length}
      <ul>
        {#each list as w (w.id)}
          <li>
            <a aria-label="Open world {w.name || 'Untitled world'}" class="row" href="/create/world?id={encodeURIComponent(w.id)}">
              <b>{w.name || 'Untitled world'}</b>
              <span class="sub">{w.versions ? `v${w.versions}` : 'not saved as a version yet'} · {w.entries} {w.entries === 1 ? 'entry' : 'entries'}{w.center ? ` · ${w.center}` : ' · no center yet'}</span>
            </a>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="empty">None yet. Start one here, or type its center on the Create front page.</p>
    {/if}
  </main>
{:else}
  {#key W.id}
    <CreateShell matCount={uses.length} material={materialCol} kymaHead={interviewHead}>
      {#snippet bar()}
        <a aria-label="Back to Worlds" class="back" href="/create/world">← Worlds</a>
        <span class="state" aria-live="polite">{saved === 'saved' ? 'Saved' : saved === 'saving' ? 'Saving…' : 'Editing'}</span>
        <span class="spacer"></span>
        <button aria-label="Import a lorebook" class="k-outline small" disabled={!isTauri()} title="Pull in a SillyTavern lorebook, or a card's own: its entries wait for Kyma to place them" onclick={importBook}>⇧ Lorebook</button>
        <button aria-label="Export the world" class="k-outline small" disabled={!isTauri() || !W.center.trim()} title={W.center.trim() ? 'Keeps a version, then writes SillyTavern world info' : 'Name the center first'} onclick={exportIt}>⇩ Export</button>
        <button aria-label="Write the world as notes" class="k-outline small" disabled={!isTauri() || !W.center.trim()} title="Keeps a version, then writes one markdown note per entry to a folder (Obsidian and the like)" onclick={() => withOwner('export')}>⇩ Notes</button>
        <button aria-label="Read notes back" class="k-outline small" disabled={!isTauri()} title="Read a folder of notes and propose what changed; nothing is taken until you accept" onclick={() => withOwner('read')}>⇧ Notes</button>
      {/snippet}

      {#snippet profile()}
        {#if error}<p class="error" role="alert">✕ {error} <button aria-label="Dismiss the error" class="x" onclick={() => (error = '')}>dismiss</button></p>{/if}
        {#if ownerAsk}
          <section class="vault" aria-label="Who owns these notes">
            <h3>Which is the source of truth for this world's notes?</h3>
            <p class="muted">You can change this later. Either way nothing is taken from the folder until you accept it.</p>
            <p>
              <button aria-label="Kyma owns the world" class="k-outline small kyma" onclick={() => chooseOwner('kyma')}>Kyma: the notes are a copy</button>
              <button aria-label="The notes own the world" class="k-outline small" onclick={() => chooseOwner('vault')}>The notes: Kyma follows them</button>
              <button aria-label="Not now" class="k-outline small" onclick={() => (ownerAsk = null)}>Not now</button>
            </p>
          </section>
        {/if}
        {#if vault}
          <section class="vault" aria-label="Changes in the notes">
            <h3>Changes in the notes</h3>
            {#if !vault.plan.diff.baseline}<p class="muted">These notes weren't exported from this version, so every difference shows as a change, with Kyma's words beside it.</p>{/if}
            <ul>
              {#each vault.plan.diff.changes as c (c.key)}
                <li>
                  <label>
                    <input type="checkbox" aria-label="Take this change: {c.title}" checked={vault.accept.includes(c.key)} onchange={() => vault && (vault.accept = flip(vault.accept, c.key))} />
                    <strong>{c.kind === 'new' ? 'New' : c.kind === 'changed' ? 'Changed' : c.kind === 'conflict' ? 'Both changed' : 'Gone from the notes'}</strong>
                    {c.title} <span class="muted">{c.path}{c.fields.length ? ` · ${c.fields.join(', ')}` : ''}</span>
                  </label>
                  {#if c.kind === 'conflict' && c.file && c.kyma}
                    <div class="pair">
                      <p><em>Kyma</em> {c.kyma.text}</p>
                      <p><em>The note</em> {c.file.text}</p>
                      {#if c.take_file_default}<p class="muted">This world follows its notes, so the note's words are ticked. Untick to keep Kyma's.</p>{/if}
                      <label><input type="checkbox" aria-label="Take the note's words for {c.title}" checked={vault.takeFile.includes(c.key)} onchange={() => vault && (vault.takeFile = flip(vault.takeFile, c.key))} /> Take the note's words (otherwise Kyma's stay)</label>
                    </div>
                  {:else if c.kind === 'removed'}
                    <p class="muted">Accepting sets it aside, kept but not in play. Nothing is deleted.</p>
                  {/if}
                </li>
              {/each}
            </ul>
            {#if vault.plan.diff.ignored.length}<p class="muted">Left alone: {vault.plan.diff.ignored.join('; ')}</p>{/if}
            <p>
              <button aria-label="Take the ticked changes" class="k-outline small kyma" onclick={applyNotes}>Take {vault.accept.length} of {vault.plan.diff.changes.length}</button>
              <button aria-label="Close the changes without taking any" class="k-outline small" onclick={() => (vault = null)}>Not now</button>
            </p>
          </section>
        {/if}
        {#if note}<p class="note" aria-live="polite">{note} <button aria-label="Dismiss the note" class="x" onclick={() => (note = '')}>✕</button></p>{/if}

        {#if pending.length + pendingSpokes.length}
          <div class="review" role="status">
            <span class="dia" aria-hidden="true"></span>
            <b>{pending.length + pendingSpokes.length} waiting</b>
            <span class="spacer"></span>
            <button aria-label="Accept all proposals" class="k-outline small kyma" onclick={acceptAll}>Accept all</button>
          </div>
        {/if}

        <div class="title-row">
          <InPlace bind:this={nameBox} label="Name" big multiline={false} placeholder="Untitled world" value={W.name} onchange={(v) => (W.name = v)} />
          <span class="pill">◍ world</span>
        </div>
        {#if W.from}<p class="soft">Continued from the story {W.from.name}</p>{/if}
        {#if W.id}<SeamsLine kind="world" id={W.id} /><ShareButton kind="world" id={W.id} />{/if}

        <section class="seed" aria-label="Seed">
          <span class="k-label">
            Seed · the center
            {#if W.provenance.center === 'assisted'}<span class="from">◇ from Kyma</span>{/if}
          </span>
          <div class="seed-line">
            <InPlace label="Center" placeholder="The one thing everything else exists because of" empty="No center yet. The interview starts here." value={W.center} onchange={(v) => (W.center = v)} />
          </div>
        </section>

        <section class="axis" aria-label="Axis">
          {#each api.LAYERS as L (L.key)}
            <div class="layer" class:now={W.step === L.key}>
              <div class="layer-head">
                <span class="k-label">{L.label}</span>
                <span class="layer-sub">{L.sub}</span>
                {#if W.step === L.key}<span class="now-tag">◂ now</span>{/if}
                <span class="spacer"></span>
                <button aria-label="Add an entry to {L.label}" class="add" onclick={() => addEntry(L.key)}>+ add</button>
              </div>
              {#each entriesOn(L.key) as e (e.id)}
                {@render entryCard(e)}
              {:else}
                <p class="empty-layer">Not yet.</p>
              {/each}
            </div>
          {/each}
        </section>

        <Slots
          slots={slotViews}
          entries={W.entries}
          options={materials.filter((m) => m.id !== W.id)}
          bind:custom={W.slots}
          onfill={fillSlot}
          onwrite={writeSlot}
        />

        <section class="wheel" aria-label="Wheel" class:now={W.step === 'wheel'}>
          <div class="layer-head">
            <span class="k-label">Wheel</span>
            <span class="layer-sub">forces radiating from the center</span>
            {#if W.step === 'wheel'}<span class="now-tag">◂ now</span>{/if}
            <span class="spacer"></span>
            <button aria-label="Add a spoke" class="add" onclick={() => addSpoke()}>+ spoke</button>
          </div>
          {#each W.spokes as s (s.id)}
            <div class="spoke" class:pend={s.pending}>
              {#if s.pending}
                <div class="pend-head">
                  <span class="dia" aria-hidden="true"></span>
                  <span class="pend-label">Proposed spoke · from Kyma</span>
                  <span class="spacer"></span>
                  <button aria-label="Reject the spoke {s.name || 'unnamed spoke'}" class="k-outline small" onclick={() => resolve(s.id, false)}>✕ Reject</button>
                  <button aria-label="Accept the spoke {s.name || 'unnamed spoke'}" class="k-primary small kyma-fill" onclick={() => resolve(s.id, true)}>✓ Accept</button>
                </div>
              {/if}
              <div class="spoke-head">
                <InPlace label="Spoke {s.name || 'unnamed'} name" multiline={false} font="ui" placeholder="Name this spoke" value={s.name} onchange={(v) => (s.name = v)} />
                {#if !s.pending}<button class="x" aria-label="Remove spoke {s.name}" onclick={() => dropSpoke(s.id)}>✕</button>{/if}
              </div>
              <InPlace label="What the spoke {s.name || 'unnamed'} is" placeholder="Its force, its character" value={s.nature} onchange={(v) => (s.nature = v)} />
              <div class="ties">
                {#each s.ties as t, i (t.how + t.to)}
                  <span class="tie">{t.how === 'generates' ? 'feeds' : 'checks'} {spokeName(t.to)} <button class="x" aria-label="Remove tie {i + 1} of {s.name || 'unnamed spoke'}" onclick={() => s.ties.splice(i, 1)}>✕</button></span>
                {/each}
                {#if W.spokes.length > 1}
                  {#each [['generates', '+ feeds…'], ['overcomes', '+ checks…']] as [how, label] (how)}
                    <select
                      class="tie-add"
                      aria-label="{label} for {s.name}"
                      onchange={(ev) => {
                        const el = ev.currentTarget as HTMLSelectElement;
                        addTie(s, how as 'generates' | 'overcomes', el.value);
                        el.value = '';
                      }}
                    >
                      <option value="">{label}</option>
                      {#each W.spokes.filter((o) => o.id !== s.id) as o (o.id)}<option value={o.id}>{o.name || 'unnamed spoke'}</option>{/each}
                    </select>
                  {/each}
                {/if}
              </div>
              {#each W.entries.filter((e) => e.spoke === s.id) as e (e.id)}
                <span class="on-spoke">· {e.title || e.text.slice(0, 50)}{e.layer ? ` (${e.layer})` : ''}</span>
              {/each}
            </div>
          {:else}
            <p class="empty-layer">No spokes yet. Kyma asks after the axis.</p>
          {/each}
          {#each offAxis as e (e.id)}
            {@render entryCard(e)}
          {/each}
        </section>

        <section class="lore" aria-label="Lore">
          <!-- The world's entries as a book (B1): who in a story knows each, and what is held back. -->
          {#key W.entries.filter((e) => !e.pending).length}
            <LorebookPanel owner={{ kind: 'world', id: W.id }} name={W.name || 'this world'} />
          {/key}
          {#key W.entries.length}
            <CouldBe owner={{ kind: 'world', id: W.id }} name={W.name || 'this world'} />
          {/key}
        </section>

        <section class="sealing" aria-label="Seal">
          <div class="layer-head">
            <span class="k-label">Seal · the world's primitives</span>
            <span class="spacer"></span>
            <button aria-label="Ask Kyma to name the primitives" class="add" disabled={!isTauri() || !W.center.trim() || deriving} title="Kyma reads the center, axis and wheel and names what the world rests on" onclick={derive}>
              {deriving ? 'Reading the world…' : W.primitives.length ? '↻ derive again' : '◇ derive'}
            </button>
          </div>
          {#if W.primitives.length}
            {#each api.PRIMITIVE_LAYERS as L (L.key)}
              {#if primsOn(L.key).length}
                <span class="layer-sub">{L.label} · {L.sub}</span>
                {#each primsOn(L.key) as p (p.id)}
                  <div class="prim" class:pend={p.pending}>
                    <div class="prim-head">
                      <InPlace label="Primitive {p.name || 'unnamed'} name" multiline={false} font="ui" value={p.name} onchange={(v) => (p.name = v)} />
                      {#if p.pending}
                        <button aria-label="Reject the primitive {p.name}" class="k-outline small" onclick={() => resolve(p.id, false)}>✕</button>
                        <button aria-label="Accept the primitive {p.name}" class="k-primary small kyma-fill" onclick={() => resolve(p.id, true)}>✓</button>
                      {:else}
                        <button class="x" aria-label="Remove {p.name}" onclick={() => (W.primitives = W.primitives.filter((x) => x.id !== p.id))}>✕</button>
                      {/if}
                    </div>
                    <InPlace label="What the primitive {p.name || 'unnamed'} means" value={p.body} onchange={(v) => (p.body = v)} />
                  </div>
                {/each}
              {/if}
            {/each}
          {:else}
            <p class="empty-layer">When the world feels whole enough, Kyma names the load-bearing ideas it rests on, for you to review. Blanks are fine.</p>
          {/if}
          <div class="seal-acts">
            <span class="soft">{pendingPrims.length ? `${pendingPrims.length} waiting for review` : latest?.note.includes('sealed') ? `v${latest.seq} is sealed` : 'Sealing keeps a version stories can be played in.'}</span>
            <span class="spacer"></span>
            <button aria-label="Seal this version" class="k-outline small kyma" disabled={!W.center.trim() || pendingPrims.length > 0} onclick={seal}>Seal this version</button>
          </div>
        </section>

        <footer>
          <span class="ver">
            {#if latest}v{latest.seq} · {latest.origin === 'assisted' ? 'with Kyma' : 'by hand'}{latest.note ? ` · ${latest.note}` : ''}{:else}Not a version yet{/if}
          </span>
          <span class="spacer"></span>
          {#if confirmDelete}
            <button aria-label="Delete the world for good" class="k-outline danger" onclick={remove}>Delete</button>
            <button aria-label="Keep the world" class="k-outline" onclick={() => (confirmDelete = false)}>Keep it</button>
          {:else}
            <button aria-label="Delete this world" class="link" onclick={() => (confirmDelete = true)}>Delete this world</button>
          {/if}
        </footer>
      {/snippet}

      {#snippet kyma()}
        <p class="ask-now" title="Click a step above to move Kyma's questions there">{stepInfo.ask}</p>
        <AssistPanel
          ops={worldOps(W.id)} draftKey={`assist:world:${W.id}`}
          labels={api.ASSIST_LABELS}
          beforeChange={settle}
          changesOnSend
          acceptAllOk={false}
          placeholder={stepInfo.hint}
          onchange={(v: api.WorldAssistView) => {
            take(v.world);
            refreshList();
          }}
        />
      {/snippet}
    </CreateShell>
  {/key}
{/if}

{#snippet interviewHead()}
  <span class="title">◇ With Kyma</span>
  <nav class="strip" aria-label="Interview">
    <span class="k-label">Interview</span>
    {#each api.STEPS as s (s.key)}
      <button aria-label="Step: {s.label}" class="step" class:cur={world?.step === s.key} aria-current={world?.step === s.key ? 'step' : undefined} onclick={() => goStep(s.key)}>
        {s.label}{done(s.key) ? ' ✓' : ''}
      </button>
    {/each}
  </nav>
{/snippet}

{#snippet entryCard(e: Entry)}
  <div class="entry" class:pend={e.pending}>
    {#if e.pending}
      <div class="pend-head">
        <span class="dia" aria-hidden="true"></span>
        <span class="pend-label">Proposed · {proposedBy(e)}</span>
        <span class="spacer"></span>
        <button aria-label="Reject the entry {e.title || 'Untitled'}" class="k-outline small" onclick={() => resolve(e.id, false)}>✕ Reject</button>
        <button aria-label="Accept the entry {e.title || 'Untitled'}" class="k-primary small kyma-fill" onclick={() => resolve(e.id, true)}>✓ Accept</button>
      </div>
    {/if}
    <div class="entry-head">
      <select class="kind" aria-label="Kind" bind:value={e.kind}>
        {#each api.ENTRY_KINDS as k (k)}<option value={k}>{k}</option>{/each}
      </select>
      <InPlace label="Entry {e.title || 'untitled'} title" multiline={false} font="ui" placeholder="A name for it" empty="Untitled" value={e.title} onchange={(v) => (e.title = v)} />
      {#if !e.pending}<button class="x" aria-label="Remove {e.title || 'entry'}" onclick={() => dropEntry(e.id)}>✕</button>{/if}
    </div>
    <InPlace label="What the entry {e.title || 'untitled'} is" placeholder="What it is, and how it bears on the center" value={e.text} onchange={(v) => (e.text = v)} />
    <div class="entry-meta">
      <select aria-label="Layer" value={e.layer ?? ''} onchange={(ev) => (e.layer = ((ev.currentTarget as HTMLSelectElement).value || null) as Layer | null)}>
        <option value="">off the axis</option>
        {#each api.LAYERS as L (L.key)}<option value={L.key}>{L.label}</option>{/each}
      </select>
      {#if world && W.spokes.length}
        <select aria-label="Spoke" value={e.spoke ?? ''} onchange={(ev) => (e.spoke = (ev.currentTarget as HTMLSelectElement).value || null)}>
          <option value="">no spoke</option>
          {#each W.spokes as s (s.id)}<option value={s.id}>{s.name || 'unnamed spoke'}</option>{/each}
        </select>
      {/if}
      {#if e.diverges === null}
        <button aria-label="Mark {e.title || 'this entry'} as diverging" class="link small-link" onclick={() => (e.diverges = '')} title="Mark how this pulls away from the center. A signal, never a block.">mark as diverging</button>
      {/if}
      {#if !e.pending && e.origin === 'reroot'}<span class="from">⌖ re-rooted from {e.source?.name}</span>{/if}
      {#if !e.pending && e.origin === 'assisted'}<span class="from">◇ from Kyma</span>{/if}
      {#if !e.pending && e.origin === 'play'}<span class="from">▸ from the story {e.source?.name}</span>{/if}
    </div>
    {#if e.diverges !== null}
      <div class="diverges">
        <span class="k-label">Diverges from the center</span>
        <InPlace label="How the entry {e.title || 'untitled'} diverges" placeholder="How it pulls away from the center" value={e.diverges} onchange={(v) => (e.diverges = v)} />
        <button aria-label="Clear the divergence of {e.title || 'this entry'}" class="link small-link" onclick={() => (e.diverges = null)}>clear</button>
      </div>
    {/if}
    {#if e.pending && e.origin === 'reroot'}
      <p class="soft">A new version for {world?.name || 'this world'} · {e.source?.kind === 'lorebook' ? `the book ${e.source.name}` : `the original ${e.source?.name}`} is untouched.</p>
    {/if}
    {#if e.pending && e.replaces}
      <p class="soft">Accepting puts these words in place of {titleOf(e.replaces)}.</p>
    {/if}
  </div>
{/snippet}

{#snippet materialCol()}
  <Materials {uses} options={materials} selfId={world?.id ?? ''} selfKind="world" selfName={world?.name ?? ''} reroot onchange={pullIn} />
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
  h1 {
    font: 400 34px var(--prose);
    margin: 0;
  }
  .lede {
    color: var(--ink2);
    margin: 2px 0 0;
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
  .ver,
  .soft {
    font-size: 13px;
    color: var(--muted);
    margin: 0;
  }
  .back {
    font-size: 13px;
    color: var(--ink2);
    text-decoration: none;
    white-space: nowrap;
  }
  .state {
    font: 500 11px var(--mono);
    color: var(--muted);
    letter-spacing: 0.08em;
  }
  .small {
    font-size: 13px;
    padding: 5px 12px;
    white-space: nowrap;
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
  .small-link {
    font-size: 12px;
  }
  .danger {
    color: var(--hostile);
  }
  .error {
    color: var(--hostile);
    font-size: 13.5px;
    margin: 0;
  }
  .vault {
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 10px 14px;
    margin: 8px 0 14px;
    background: transparent;
  }
  .vault h3 {
    margin: 0 0 6px;
    font-size: 15px;
  }
  .vault ul {
    list-style: none;
    padding: 0;
    margin: 8px 0;
  }
  .vault li {
    margin: 0 0 8px;
  }
  .vault .pair {
    margin: 4px 0 0 22px;
    font-size: 13px;
  }
  .vault .muted,
  .muted {
    color: var(--muted);
    font-size: 12.5px;
  }
  .from {
    font-size: 11.5px;
    color: var(--kyma);
    margin-left: 8px;
  }
  .title-row {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .title-row > :global(:first-child) {
    flex: 1;
    min-width: 0;
  }
  .pill {
    font: 500 11px var(--mono);
    letter-spacing: 0.08em;
    padding: 2px 9px;
    border: 1px solid var(--edge);
    border-radius: 999px;
    color: var(--ink2);
    white-space: nowrap;
  }
  .seed {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .seed-line {
    border-left: 3px double var(--ink);
    padding-left: 12px;
    font-style: italic;
    font-size: 19px;
  }
  .axis {
    border: 1px solid var(--edge);
    border-radius: 12px;
    background: var(--raise);
    display: flex;
    flex-direction: column;
  }
  .layer {
    padding: 10px 14px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .layer + .layer {
    border-top: 1px solid var(--line);
  }
  .now {
    background: color-mix(in srgb, var(--kyma) 4%, transparent);
  }
  .layer-head {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }
  .layer-sub {
    font-size: 12px;
    color: var(--muted);
  }
  .now-tag {
    font: 500 11px var(--mono);
    color: var(--kyma);
  }
  .add {
    font-size: 12.5px;
    color: var(--ink2);
    padding: 2px 8px;
    border: 1px solid var(--line);
    border-radius: 7px;
  }
  .empty-layer {
    margin: 0;
    font-size: 13px;
    font-style: italic;
    color: var(--muted);
  }
  .entry {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
  }
  .entry.pend {
    border: 1.5px dashed var(--kyma);
    background: color-mix(in srgb, var(--kyma) 7%, var(--raise));
  }
  .pend-head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .pend-label {
    font: 500 10.5px var(--mono);
    letter-spacing: 0.12em;
    text-transform: uppercase;
    color: var(--kyma);
  }
  .dia {
    width: 9px;
    height: 9px;
    border: 2px solid var(--kyma);
    transform: rotate(45deg);
    flex: none;
  }
  .kyma-fill {
    background: var(--kyma);
    border-color: var(--kyma);
    color: var(--bg);
  }
  .entry-head,
  .spoke-head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .entry-head > :global(:nth-child(2)),
  .spoke-head > :global(:first-child) {
    flex: 1;
    min-width: 0;
  }
  .kind,
  .entry-meta select,
  .tie-add {
    height: 26px;
    padding: 0 6px;
    border: 1px solid var(--edge);
    border-radius: 7px;
    background: var(--raise);
    color: var(--ink2);
    font: 12px var(--ui);
  }
  .entry-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .diverges {
    display: flex;
    flex-direction: column;
    gap: 2px;
    border-left: 2px solid var(--warn, var(--kyma));
    padding-left: 8px;
  }
  .wheel {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 14px 12px;
    border: 1px solid var(--edge);
    border-radius: 12px;
    background: var(--raise);
  }
  .spoke {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 999px 10px 10px 999px;
    border-left: 4px solid var(--ink2);
    background: var(--panel);
  }
  .ties {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .tie {
    font-size: 12px;
    padding: 1px 4px 1px 9px;
    border: 1px solid var(--edge);
    border-radius: 999px;
    color: var(--ink2);
  }
  .on-spoke {
    font-size: 12.5px;
    color: var(--ink2);
  }
  .review {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    border: 1.5px dashed var(--kyma);
    border-radius: 10px;
    color: var(--kyma);
    font-size: 13.5px;
  }
  .kyma {
    border-color: var(--kyma);
    color: var(--kyma);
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
  .title {
    font-size: 13px;
    font-weight: 700;
    padding: 4px 12px;
    border-radius: 9px;
    background: var(--kyma);
    color: var(--bg);
    white-space: nowrap;
  }
  .strip {
    display: flex;
    align-items: baseline;
    gap: 10px;
    flex-wrap: wrap;
  }
  .step {
    font-size: 13px;
    color: var(--ink2);
    padding: 2px 0;
    border-bottom: 2px solid transparent;
  }
  .step.cur {
    color: var(--ink);
    font-weight: 700;
    border-bottom-color: var(--kyma);
  }
  .ask-now {
    font: 15px/1.5 var(--prose);
    color: var(--ink2);
    margin: 0 0 8px;
    padding-left: 10px;
    border-left: 2px solid var(--kyma);
  }
  .spoke.pend,
  .prim.pend {
    border: 1.5px dashed var(--kyma);
    background: color-mix(in srgb, var(--kyma) 7%, var(--raise));
  }
  .sealing {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 14px 12px;
    border: 1px solid var(--edge);
    border-radius: 12px;
    background: var(--raise);
  }
  .prim {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 6px 10px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
  }
  .prim-head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .prim-head > :global(:first-child) {
    flex: 1;
    min-width: 0;
  }
  .seal-acts {
    display: flex;
    align-items: center;
    gap: 8px;
  }
</style>
