<script lang="ts">
  // Scenes (Scene engine S3, SCENE-ENGINE r4 §4) in the one Create layout
  // (D-191): the list of yours, and one open in profile / With Kyma /
  // Materials. A scene is roles,
  // context, tension, charge, an opener, beats, tracks and a clock. Nothing
  // here calls a model: the clock's shape comes from the most intense
  // situation unless the author picks one, and the charge is the cast matrix
  // of whoever fills the roles (two or more bound). Edits save as you go.
  // Glass Table scenario YAML imports into the same form.
  import { onMount, untrack } from 'svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import AssistPanel from '$lib/kyma/components/create/AssistPanel.svelte';
  import InPlace from '$lib/kyma/components/create/InPlace.svelte';
  import CreateShell from '$lib/kyma/components/create/CreateShell.svelte';
  import Materials from '$lib/kyma/components/create/Materials.svelte';
  import { listMaterials, setUses, usesOf, type MaterialOption, type Use } from '$lib/kyma/create/materials';
  import type { AssistOps } from '$lib/kyma/create/contracts';
  import { library } from '$lib/kyma/library-store.svelte';
  import { isTauri } from '$lib/kyma/library';
  import * as castApi from '$lib/kyma/cast/api';
  import type { Catalog, MemberRef, SampleCharacter } from '$lib/kyma/cast/contracts';
  import * as api from '$lib/kyma/scenes/api';
  import { setPlayer } from '$lib/kyma/chat';
  import type { ClockShape, Scene, SceneSummary, SceneView, SituationInfo, Shape } from '$lib/kyma/scenes/api';
  import { setDraftScope } from '$lib/kyma/drafts';

  // Fields on this profile keep unsent typing per thing (drafts.ts).
  setDraftScope(() => (scene ? `scene:${scene.id}` : null));

  const KINDS: { v: api.RoleKind; label: string }[] = [
    { v: 'pc', label: 'Player' },
    { v: 'npc', label: 'Character' },
    { v: 'hand-of-fate', label: 'Hand of fate' },
    { v: 'gm', label: 'GM' }
  ];
  const SHAPES: { v: Shape; label: string }[] = [
    { v: 'acute', label: 'Acute · hits hard, then eases' },
    { v: 'building', label: 'Building · climbs to the end' },
    { v: 'slow-burn', label: 'Slow burn · quiet, then sharp' },
    { v: 'cyclical', label: 'Cyclical · rises and falls' }
  ];
  const LABELS = [
    'Explosive but rewarding',
    'Straight conflict',
    'Interesting tension',
    'Simmering friction',
    'Reliable partnership',
    'Quiet synergy',
    'Unpredictable',
    'Little dynamic charge'
  ];

  let scenes = $state<SceneSummary[]>([]);
  let sits = $state<SituationInfo[]>([]);
  let samples = $state<SampleCharacter[]>([]);
  let catalog = $state<Catalog | null>(null);
  let scene = $state<Scene | null>(null);
  let clock = $state<ClockShape | null>(null);
  let charge = $state<SceneView['charge']>(null);
  let roleOf = $state<[string, string][]>([]);
  let saved = $state<'saved' | 'saving' | 'unsaved'>('saved');
  let error = $state('');
  let confirmDelete = $state(false);
  let sitPick = $state('');
  let wantPick = $state<Record<number, string>>({});

  const sceneId = $derived(page.url.searchParams.get('id'));
  let uses = $state<Use[]>([]);
  let materials = $state<MaterialOption[]>([]);
  const say = page.url.searchParams.get('say') ?? '';
  /** `say` belongs to the scene the front page made, not to others opened later. */
  const sayFor = page.url.searchParams.get('id');
  const sceneOps = (id: string): AssistOps => ({
    load: (open) => api.sceneAssist(id, open),
    send: (line, focus) => api.sceneAssistSend(id, line, focus),
    resolve: (pid, accept, value) => api.sceneAssistResolve(id, pid, accept, value)
  });
  /** Save what you typed before Kyma reads or changes the scene. */
  async function settle() {
    clearTimeout(timer);
    if (scene && JSON.stringify(scene) !== lastSent) await save(JSON.stringify(scene));
  }

  onMount(() => {
    library.load();
    refreshList();
    listMaterials().then((m) => (materials = m)).catch(() => {});
    api.situations().then((s) => (sits = s));
    if (isTauri()) {
      castApi.sampleCast().then((s) => (samples = s));
      castApi.catalog().then((c) => (catalog = c));
    }
  });

  function refreshList() {
    api.listScenes().then((s) => (scenes = s)).catch((e) => (error = String(e)));
  }

  function take(v: SceneView) {
    // What's opened counts as saved: opening a scene doesn't re-save it.
    lastSent = JSON.stringify(v.scene);
    scene = v.scene;
    clock = v.clock;
    charge = v.charge;
    roleOf = v.role_of;
    saved = 'saved';
    confirmDelete = false;
  }

  // Open whichever scene the address names.
  let opened = '';
  $effect(() => {
    const id = sceneId;
    if (!id && opened) {
      // Back to the list.
      opened = '';
      scene = null;
      refreshList();
    }
    if (!id || id === opened) return;
    opened = id;
    api.getScene(id).then(take).catch((e) => (error = String(e)));
    uses = [];
    usesOf('scene', id).then((u) => opened === id && (uses = u)).catch(() => {});
  });

  function pullIn(u: Use[]) {
    if (!scene) return;
    uses = u;
    setUses('scene', scene.id, u).then((kept) => (uses = kept)).catch((e) => (error = String(e)));
  }

  // Save as you go. Local edits stay as typed (a blank row you just added
  // isn't swept away); what comes back refreshes the clock and the charge.
  let timer: ReturnType<typeof setTimeout> | undefined;
  let lastSent = '';
  $effect(() => {
    if (!scene) return;
    const body = JSON.stringify(scene);
    if (body === lastSent) return;
    saved = 'unsaved';
    clearTimeout(timer);
    timer = setTimeout(() => save(body), 600);
  });

  async function save(body: string) {
    if (!scene) return;
    lastSent = body;
    saved = 'saving';
    try {
      const v = await api.saveScene(JSON.parse(body));
      clock = v.clock;
      charge = v.charge;
      roleOf = v.role_of;
      if (JSON.stringify(scene) === body) saved = 'saved';
      refreshList();
    } catch (e) {
      error = String(e);
      saved = 'unsaved';
    }
  }

  async function create() {
    try {
      const v = await api.newScene('');
      take(v);
      opened = v.scene.id;
      refreshList();
      goto(`/create/scene?id=${encodeURIComponent(v.scene.id)}`, { replaceState: true });
    } catch (e) {
      error = String(e);
    }
  }

  async function importYaml() {
    if (!isTauri()) return;
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ multiple: false, filters: [{ name: 'Scenarios', extensions: ['yaml', 'yml'] }] });
    if (!picked || Array.isArray(picked)) return;
    try {
      const v = await api.importScenario(picked);
      take(v);
      opened = v.scene.id;
      refreshList();
      goto(`/create/scene?id=${encodeURIComponent(v.scene.id)}`, { replaceState: true });
    } catch (e) {
      error = String(e);
    }
  }

  async function remove() {
    if (!scene) return;
    await api.deleteScene(scene.id).catch((e) => (error = String(e)));
    scene = null;
    opened = '';
    lastSent = '';
    refreshList();
    goto('/create/scene', { replaceState: true });
  }

  // Preview the clock as situations and the clock change, before the save.
  $effect(() => {
    if (!scene) return;
    const probe = { ...scene, tension: { ...scene.tension, situations: [...scene.tension.situations] }, clock: { ...scene.clock } };
    api.previewClock(probe).then((c) => (clock = c)).catch(() => {});
  });

  const sitById = $derived(new Map(sits.map((s) => [s.id, s])));
  const categories = $derived([...new Set(sits.map((s) => s.category))].sort());
  const primName = (id: string) => catalog?.primitives.find((p) => p.id === id)?.name ?? id;
  const roleNames = $derived(scene ? scene.roles.map((r) => r.name.trim()).filter(Boolean) : []);
  const noContext = $derived(
    !!scene && !scene.context.place && !scene.context.time && !scene.context.mood && !scene.context.setting.trim() && !scene.context.tags.length
  );

  const keyOf = (m: MemberRef | null) => (m ? `${m.kind}:${m.id}` : '');
  function bind(i: number, v: string) {
    if (!scene) return;
    if (!v) {
      scene.roles[i].bound = null;
      return;
    }
    const at = v.indexOf(':');
    const kind = v.slice(0, at) as MemberRef['kind'];
    const id = v.slice(at + 1);
    scene.roles[i].bound = { kind, id };
    // A seat named by who fills it, if the author hasn't named it.
    if (!scene.roles[i].name.trim()) {
      const n = kind === 'library' ? library.cards.find((c) => c.id === id)?.name : samples.find((s) => s.id === id)?.name;
      if (n) scene.roles[i].name = n;
    }
  }

  function roleName(key: string, fallback: string) {
    return roleOf.find(([k]) => k === key)?.[1] ?? fallback;
  }

  /** The computed pair for two role names, if both are bound and read. */
  function pairFor(a: string, b: string) {
    if (!charge) return null;
    const keys = (n: string) => roleOf.filter(([, r]) => r === n).map(([k]) => k);
    const ka = keys(a);
    const kb = keys(b);
    return charge.pairs.find((p) => (ka.includes(p.a) && kb.includes(p.b)) || (ka.includes(p.b) && kb.includes(p.a))) ?? null;
  }

  function addSituation() {
    if (!scene || !sitPick || scene.tension.situations.includes(sitPick)) return;
    scene.tension.situations = [...scene.tension.situations, sitPick];
    sitPick = '';
  }

  function addWant(i: number) {
    const w = wantPick[i];
    if (!scene || !w || scene.roles[i].wants.includes(w)) return;
    scene.roles[i].wants = [...scene.roles[i].wants, w];
    wantPick[i] = '';
  }

  const tags = (s: string) =>
    s
      .split(',')
      .map((t) => t.trim())
      .filter(Boolean);

  const trackOf = (id: string | null) => scene?.tracks.find((t) => (t.id || t.name) === id);
  const trackName = (id: string | null) => trackOf(id)?.name || id || 'That track';
  /** The edge a band beat waits for, if its track has one. */
  function edgeOf(b: api.Beat) {
    const t = trackOf(b.trigger.track);
    if (!t) return null;
    return b.trigger.band === 'high' ? t.high_above : b.trigger.band === 'low' ? t.low_below : t.empty_below;
  }

  // Sample-cast seats have no card to speak from; the player's seat is you.
  const canPlay = $derived(!!scene?.roles.some((r) => r.kind !== 'pc' && r.bound?.kind === 'library'));
  let busy = $state(false);

  async function play() {
    if (!scene || busy) return;
    busy = true;
    try {
      if (saved !== 'saved') await save(JSON.stringify(scene));
      let name = '';
      try {
        name = localStorage.getItem('kyma.userName') ?? '';
      } catch {
        // No stored name: the session uses the default.
      }
      const s = await api.playScene(scene.id, name);
      // Playing as one of your own characters, if you picked one last time (and they aren't a seat here).
      try {
        const pid = localStorage.getItem('kyma.playAs');
        if (pid && !s.cast.some((m) => m.id === pid)) await setPlayer(s.id, pid);
      } catch {
        // Stays just a name.
      }
      goto(`/session?id=${encodeURIComponent(s.id)}`);
    } catch (e) {
      error = String(e);
      busy = false;
    }
  }

  /** A new scene opens on its title, ready to be named. */
  let titleBox = $state<ReturnType<typeof InPlace>>();
  $effect(() => {
    if (scene && titleBox && !untrack(() => scene!.title) && !say) titleBox.open();
  });


  const num = (v: string) => (v.trim() === '' || Number.isNaN(Number(v)) ? null : Number(v));

  function curvePath(c: number[], w: number, h: number) {
    if (!c.length) return '';
    const step = c.length > 1 ? w / (c.length - 1) : 0;
    // Pressure tops out at 1.5 (extreme, at its peak): one scale for every shape.
    return c.map((y, i) => `${i ? 'L' : 'M'}${(i * step).toFixed(1)},${(h + 1 - (y / 1.5) * h).toFixed(1)}`).join(' ');
  }

  const fromLine = $derived.by(() => {
    if (!clock) return '';
    if (clock.from === 'author') return 'your pick';
    if (clock.from === 'situation' && clock.situation) return `from ${sitById.get(clock.situation)?.name ?? clock.situation} (${clock.intensity})`;
    return 'no situation yet: acute by default';
  });
</script>

<TopBar active="create" crumb="· Scene" />

{#if !scene}
  <main class="index">
    <header>
      <h1>Scenes</h1>
      <p class="lede">A scene is who's in it, where it is, what's at stake and how it presses. Nothing here needs a model.</p>
    </header>
    {#if error}<p class="error" role="alert">✕ {error} <button aria-label="Dismiss the error" class="x" onclick={() => (error = '')}>dismiss</button></p>{/if}
    <div class="list-acts">
      <button aria-label="New scene" class="k-primary new" onclick={create}>+ New scene</button>
      <button aria-label="Import a scenario" class="k-outline" onclick={importYaml} disabled={!isTauri()}>⇪ Import a scenario</button>
    </div>
    <span class="k-label">Your scenes</span>
    {#if scenes.length}
      <ul>
        {#each scenes as s (s.id)}
          <li>
            <a aria-label="Open scene {s.title || 'Untitled scene'}" class="scene-row" href="/create/scene?id={encodeURIComponent(s.id)}">
              <b>{s.title || 'Untitled scene'}</b>
              <span class="sub">{s.origin === 'imported' ? 'imported · ' : ''}{s.roles} {s.roles === 1 ? 'role' : 'roles'}{s.logline ? ` · ${s.logline}` : ''}</span>
            </a>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="empty">None yet. Start one, or import a Glass Table scenario (.yaml).</p>
    {/if}
  </main>
{:else}
  {#key scene.id}
    <CreateShell matCount={uses.length} note="Kyma suggests, you accept · situations come from the catalog" material={materialCol}>
      {#snippet bar()}
        <a aria-label="Back to Scenes" class="back" href="/create/scene">← Scenes</a>
        <span class="state" aria-live="polite">{saved === 'saved' ? 'Saved' : saved === 'saving' ? 'Saving…' : 'Editing'}</span>
        <span class="spacer"></span>
        <button aria-label="Play this scene"
          class="k-primary play"
          onclick={play}
          disabled={!canPlay || busy}
          title={canPlay ? 'Start a session with whoever fills the seats' : 'Fill a seat with someone from your library to play this'}>▶ Play</button
        >
      {/snippet}

      {#snippet profile()}
      {#if scene}
      {#if error}<p class="error" role="alert">✕ {error} <button aria-label="Dismiss the error" class="x" onclick={() => (error = '')}>dismiss</button></p>{/if}
      <InPlace bind:this={titleBox} label="Title" big multiline={false} placeholder="Untitled scene" value={scene.title} onchange={(v) => (scene!.title = v)} />
      <InPlace label="Logline" multiline={false} placeholder="One line: what this scene is about" value={scene.logline} onchange={(v) => (scene!.logline = v)} />
      {#if scene.origin === 'imported'}<p class="note">Imported from {scene.source || 'a scenario file'}.</p>{/if}

      <!-- Roles -->
      <section class="block" aria-labelledby="h-roles">
        <h2 id="h-roles">Roles</h2>
        <p class="why">Seats in the scene. Fill a seat with someone from your library or the sample cast to see the charge between them.</p>
        {#each scene.roles as r, i (i)}
          <div class="card">
            <div class="row3">
              <label>Name<input aria-label="Role {i + 1} name" bind:value={r.name} placeholder="the host" /></label>
              <label
                >Kind<select aria-label="Role {i + 1} kind" bind:value={r.kind}>
                  {#each KINDS as k (k.v)}<option value={k.v}>{k.label}</option>{/each}
                </select></label
              >
              <label
                >Filled by<select aria-label="Role {i + 1} seat" value={keyOf(r.bound)} onchange={(e) => bind(i, e.currentTarget.value)}>
                  <option value="">Open seat</option>
                  {#if library.cards.length}
                    <optgroup label="Your library">
                      {#each library.cards as c (c.id)}<option value="library:{c.id}">{c.name}</option>{/each}
                    </optgroup>
                  {/if}
                  <optgroup label="Sample cast">
                    {#each samples as s (s.id)}<option value="sample:{s.id}">{s.name}</option>{/each}
                  </optgroup>
                </select></label
              >
              <button class="x" aria-label="Remove role {r.name || i + 1}" onclick={() => scene!.roles.splice(i, 1)}>✕</button>
            </div>
            <div class="field"><span>Role note</span><InPlace label="Role {i + 1} note" placeholder="What this person is doing here, in your words" value={r.note ?? ''} onchange={(v) => (r.note = v)} /></div>
            <div class="field gm"><span>Knows <span class="tier">GM only · never shown to the model</span></span><InPlace label="Role {i + 1} knows" value={r.knows ?? ''} onchange={(v) => (r.knows = v)} /></div>
            <div class="wants">
              <span class="small">Should bring</span>
              {#each r.wants as w, j (w)}
                <span class="chip">{primName(w)}<button class="x" aria-label="Remove {primName(w)}" onclick={() => r.wants.splice(j, 1)}>✕</button></span>
              {/each}
              {#if catalog}
                <select bind:value={wantPick[i]} onchange={() => addWant(i)} aria-label="Role {i + 1}: add a primitive this role should bring">
                  <option value="">+ add</option>
                  {#each catalog.primitives as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
                </select>
              {/if}
            </div>
          </div>
        {/each}
        <button aria-label="Add a role" class="add" onclick={() => scene!.roles.push(api.blankRole())}>+ Add a role</button>
      </section>

      <!-- Context -->
      <section class="block" aria-labelledby="h-context">
        <h2 id="h-context">Context {#if noContext}<span class="tier">No context declared</span>{/if}</h2>
        <div class="row3">
          <label>Place<input aria-label="Place" bind:value={scene.context.place} placeholder="a glasshouse dining room" /></label>
          <label>Time<input aria-label="Time" bind:value={scene.context.time} placeholder="late, after the storm" /></label>
          <label>Mood<input aria-label="Mood" bind:value={scene.context.mood} placeholder="polite, brittle" /></label>
        </div>
        <div class="field"><span>Setting</span><InPlace label="Setting" placeholder="The room: what's there, the ways out, what someone might reach for" value={scene.context.setting ?? ''} onchange={(v) => (scene!.context.setting = v)} /></div>
        <label
          >Tags<input aria-label="Tags"
            value={scene.context.tags.join(', ')}
            onchange={(e) => (scene!.context.tags = tags(e.currentTarget.value))}
            placeholder="formal dinner, isolated, night"
          /></label
        >
      </section>

      <!-- Tension -->
      <section class="block" aria-labelledby="h-tension">
        <h2 id="h-tension">Tension</h2>
        <div class="field"><span>Stakes</span><InPlace label="Stakes" placeholder="What's at stake, in your words" value={scene.tension.stakes ?? ''} onchange={(v) => (scene!.tension.stakes = v)} /></div>
        <div class="sits">
          <span class="small">Situations</span>
          {#each scene.tension.situations as id, j (id)}
            {@const s = sitById.get(id)}
            <span class="chip" title={s?.essence}>{s?.name ?? id} <span class="meta">{s?.intensity} · {s?.escalation_pattern}</span><button class="x" aria-label="Remove {s?.name ?? id}" onclick={() => scene!.tension.situations.splice(j, 1)}>✕</button></span>
          {/each}
          {#each scene.tension.unlisted as id, j (id)}
            <span class="chip unlisted" title="Not in the catalog: kept, adds no pressure">{id} <span class="meta">not in the catalog</span><button class="x" aria-label="Remove {id}" onclick={() => scene!.tension.unlisted.splice(j, 1)}>✕</button></span>
          {/each}
          <select bind:value={sitPick} onchange={addSituation} aria-label="Add a situation">
            <option value="">+ add a situation</option>
            {#each categories as cat (cat)}
              <optgroup label={cat}>
                {#each sits.filter((s) => s.category === cat) as s (s.id)}<option value={s.id} disabled={scene.tension.situations.includes(s.id)}>{s.name} ({s.intensity})</option>{/each}
              </optgroup>
            {/each}
          </select>
        </div>
        <div class="field gm"><span>Secret <span class="tier">GM only · never shown to the model</span></span><InPlace label="Secret" value={scene.tension.secret ?? ''} onchange={(v) => (scene!.tension.secret = v)} /></div>
      </section>

      <!-- Charge -->
      <section class="block" aria-labelledby="h-charge">
        <h2 id="h-charge">Charge</h2>
        <label>Intent<input aria-label="Charge intent" bind:value={scene.charge.intent} placeholder="everyone performs; someone is lying" /></label>
        {#if charge}
          <table class="pairs" aria-label="How the filled roles meet">
            <tbody>
              {#each charge.pairs as p (p.a + p.b)}
                <tr>
                  <td>{roleName(p.a, p.a_name)} · {roleName(p.b, p.b_name)}</td>
                  <td><b>{p.label.label}</b></td>
                  <td class="nums"><span class="t">T {p.t.toFixed(2)}</span> <span class="c">C {p.c.toFixed(2)}</span> <span class="v">V {p.v.toFixed(2)}</span></td>
                </tr>
              {/each}
            </tbody>
          </table>
          {#if charge.unread.length}<p class="note">{charge.unread.length === 1 ? 'One person has' : `${charge.unread.length} people have`} no reading yet, so they're left out.</p>{/if}
        {:else}
          <p class="note">Fill two or more roles to see how they meet.</p>
        {/if}
        <span class="small">What you want between two roles</span>
        {#each scene.charge.targets as t, j (j)}
          {@const got = t.between[0] && t.between[1] ? pairFor(t.between[0], t.between[1]) : null}
          <div class="target">
            <select bind:value={t.between[0]} aria-label="Want {j + 1}: first role"><option value="">role</option>{#each roleNames as n (n)}<option>{n}</option>{/each}</select>
            <span>and</span>
            <select bind:value={t.between[1]} aria-label="Want {j + 1}: second role"><option value="">role</option>{#each roleNames as n (n)}<option>{n}</option>{/each}</select>
            <select bind:value={t.want} aria-label="Want {j + 1}: want"><option value="">want…</option>{#each LABELS as l (l)}<option>{l}</option>{/each}</select>
            {#if got}<span class="got" class:match={got.label.label === t.want}>{got.label.label === t.want ? '✓ reads that way' : `reads as ${got.label.label}`}</span>{/if}
            <button class="x" aria-label="Remove want {j + 1}" onclick={() => scene!.charge.targets.splice(j, 1)}>✕</button>
          </div>
        {/each}
        <button aria-label="Add a want" class="add" onclick={() => scene!.charge.targets.push({ between: ['', ''], want: '' })} disabled={roleNames.length < 2}>+ Add a want</button>
      </section>

      <!-- Opener -->
      <section class="block" aria-labelledby="h-opener">
        <h2 id="h-opener">Opener</h2>
        <div class="field"><span>First message</span><InPlace label="First message" placeholder={'How the scene opens. {{char}} and {{user}} work here.'} value={scene.opener.text} onchange={(v) => (scene!.opener.text = v)} /></div>
        {#each scene.opener.alternates as _, j (j)}
          <div class="alt">
            <div class="field"><span>Another opening</span><InPlace label="Another opening {j + 1}" value={scene.opener.alternates[j] ?? ''} onchange={(v) => (scene!.opener.alternates[j] = v)} /></div>
            <button class="x" aria-label="Remove another opening {j + 1}" onclick={() => scene!.opener.alternates.splice(j, 1)}>✕</button>
          </div>
        {/each}
        <button aria-label="Add another opening" class="add" onclick={() => scene!.opener.alternates.push('')}>+ Another opening</button>
      </section>

      <!-- Tracks -->
      <section class="block" aria-labelledby="h-tracks">
        <h2 id="h-tracks">Tracks</h2>
        <p class="why">Things that run up or down as the scene goes: patience, oxygen, trust.</p>
        {#each scene.tracks as t, j (j)}
          <div class="card">
            <div class="row3">
              <label>Name<input aria-label="Track {j + 1} name" bind:value={t.name} placeholder="The host's patience" /></label>
              <label class="n">Start<input aria-label="Track {j + 1} start" type="number" bind:value={t.start} /></label>
              <label class="n">Min<input aria-label="Track {j + 1} min" type="number" bind:value={t.min} /></label>
              <label class="n">Max<input aria-label="Track {j + 1} max" type="number" bind:value={t.max} /></label>
              <label class="n">Per turn<input aria-label="Track {j + 1} drift" type="number" step="any" bind:value={t.drift} /></label>
              <button class="x" aria-label="Remove track {t.name}" onclick={() => scene!.tracks.splice(j, 1)}>✕</button>
            </div>
            <div class="row3">
              <label class="n">High above<input aria-label="Track {j + 1} high above" value={t.high_above ?? ''} onchange={(e) => (t.high_above = num(e.currentTarget.value))} /></label>
              <label class="n">Low below<input aria-label="Track {j + 1} low below" value={t.low_below ?? ''} onchange={(e) => (t.low_below = num(e.currentTarget.value))} /></label>
              <label class="n">Empty below<input aria-label="Track {j + 1} empty below" value={t.empty_below ?? ''} onchange={(e) => (t.empty_below = num(e.currentTarget.value))} /></label>
              <label>Note<input aria-label="Track {j + 1} note" bind:value={t.note} /></label>
            </div>
          </div>
        {/each}
        <button aria-label="Add a track" class="add" onclick={() => scene!.tracks.push(api.blankTrack())}>+ Add a track</button>
      </section>

      <!-- Beats -->
      <section class="block" aria-labelledby="h-beats">
        <h2 id="h-beats">Beats</h2>
        <p class="why">Things that happen: on a turn, or when a track enters a band.</p>
        {#each scene.beats as b, j (j)}
          <div class="card">
            <div class="row3">
              <label>Name<input aria-label="Beat {j + 1} name" bind:value={b.name} placeholder="The lights go out" /></label>
              <label
                >When<select aria-label="Beat {j + 1} trigger" bind:value={b.trigger.kind}>
                  <option value="turn">On a turn</option>
                  <option value="band" disabled={!scene.tracks.length}>When a track…</option>
                </select></label
              >
              {#if b.trigger.kind === 'band'}
                <label
                  >Track<select aria-label="Beat {j + 1} track" bind:value={b.trigger.track}>
                    {#each scene.tracks as t (t.id || t.name)}<option value={t.id || t.name}>{t.name || t.id}</option>{/each}
                  </select></label
                >
                <label
                  >Is<select aria-label="Beat {j + 1} band" bind:value={b.trigger.band}><option value="high">high</option><option value="low">low</option><option value="empty">empty</option></select></label
                >
              {:else}
                <label class="n">Turn<input aria-label="Beat {j + 1} turn" value={b.trigger.turn ?? ''} onchange={(e) => (b.trigger.turn = num(e.currentTarget.value))} /></label>
              {/if}
              <label class="check"><input aria-label="Beat {j + 1} repeatable" type="checkbox" bind:checked={b.repeatable} /> can recur</label>
              <button class="x" aria-label="Remove beat {b.name}" onclick={() => scene!.beats.splice(j, 1)}>✕</button>
            </div>
            {#if b.trigger.kind === 'band' && !edgeOf(b)}
              <p class="note warn">{trackName(b.trigger.track)} has no “{b.trigger.band === 'high' ? 'high above' : b.trigger.band === 'low' ? 'low below' : 'empty below'}” edge yet, so this never happens. Set one under Tracks.</p>
            {/if}
            <div class="field"><span>What happens</span><InPlace label="Beat {j + 1}: what happens" value={b.text ?? ''} onchange={(v) => (b.text = v)} /></div>
            {#if scene.tracks.length}
              <div class="changes">
                <span class="small">Changes</span>
                {#each b.changes as c, k (k)}
                  <span class="change">
                    <select bind:value={c.track} aria-label="Beat {j + 1} change {k + 1}: track">{#each scene.tracks as t (t.id || t.name)}<option value={t.id || t.name}>{t.name || t.id}</option>{/each}</select>
                    <input type="number" step="any" bind:value={c.delta} aria-label="Beat {j + 1} change {k + 1}: by" />
                    <button class="x" aria-label="Remove beat {j + 1} change {k + 1}" onclick={() => b.changes.splice(k, 1)}>✕</button>
                  </span>
                {/each}
                <button aria-label="Beat {j + 1}: add a change" class="add small-add" onclick={() => b.changes.push({ track: scene!.tracks[0].id || scene!.tracks[0].name, delta: 0 })}>+ change</button>
              </div>
            {/if}
          </div>
        {/each}
        <button aria-label="Add a beat" class="add" onclick={() => scene!.beats.push(api.blankBeat())}>+ Add a beat</button>
      </section>

      <!-- Clock -->
      <section class="block" aria-labelledby="h-clock">
        <h2 id="h-clock">Clock</h2>
        <div class="row3">
          <label class="n">Turns<input aria-label="Clock turns" value={scene.clock.turns ?? ''} onchange={(e) => (scene!.clock.turns = num(e.currentTarget.value))} placeholder="12" /></label>
          <label class="shape"
            >Shape<select aria-label="Clock shape" value={scene.clock.shape ?? ''} onchange={(e) => (scene!.clock.shape = (e.currentTarget.value || null) as Shape | null)}>
              <option value="">From the situations</option>
              {#each SHAPES as s (s.v)}<option value={s.v}>{s.label}</option>{/each}
            </select></label
          >
        </div>
        {#if clock}
          <figure class="curve">
            <svg viewBox="0 0 240 48" width="240" height="48" role="img" aria-label="Pressure over {clock.curve.length} turns, {clock.shape}">
              <path d={curvePath(clock.curve, 240, 46)} />
            </svg>
            <figcaption><b>{clock.shape}</b> · {fromLine}</figcaption>
          </figure>
        {/if}
      </section>

      <!-- Ends -->
      <section class="block" aria-labelledby="h-ends">
        <h2 id="h-ends">How it ends</h2>
        {#each scene.ends as _, j (j)}
          <div class="alt">
            <input bind:value={scene.ends[j]} placeholder="The thief is named, or slips away" aria-label="Ending {j + 1}" />
            <button class="x" aria-label="Remove ending {j + 1}" onclick={() => scene!.ends.splice(j, 1)}>✕</button>
          </div>
        {/each}
        <button aria-label="Add an ending" class="add" onclick={() => scene!.ends.push('')}>+ Add an ending</button>
      </section>

      <footer class="foot">
        {#if confirmDelete}
          <span>Delete “{scene.title || 'Untitled scene'}”? This can't be undone.</span>
          <button aria-label="Delete the scene for good" class="k-outline danger" onclick={remove}>Delete</button>
          <button aria-label="Keep the scene" class="k-outline" onclick={() => (confirmDelete = false)}>Keep it</button>
        {:else}
          <button aria-label="Delete this scene" class="link" onclick={() => (confirmDelete = true)}>Delete this scene</button>
        {/if}
      </footer>
      {/if}
      {/snippet}

      {#snippet kyma()}
        <AssistPanel
          ops={sceneOps(scene!.id)} draftKey={`assist:scene:${scene!.id}`}
          labels={api.SCENE_ASSIST_LABELS}
          initial={scene!.id === sayFor ? say : ''}
          beforeChange={settle}
          onchange={(v: api.SceneAssistView) => {
            take(v.scene);
            refreshList();
          }}
        />
      {/snippet}
    </CreateShell>
  {/key}
{/if}

{#snippet materialCol()}
  <Materials {uses} options={materials} selfId={scene?.id ?? ''} selfKind="scene" selfName={scene?.title ?? ''} onchange={pullIn} />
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
  .back {
    font-size: 13px;
    color: var(--ink2);
    text-decoration: none;
    white-space: nowrap;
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
  .scene-row {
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
  .why {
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
  .play {
    padding: 7px 16px;
    align-self: center;
  }
  .play:disabled {
    opacity: 0.5;
  }
  .state {
    font: 500 11px var(--mono);
    color: var(--muted);
    letter-spacing: 0.08em;
  }
  .block {
    border-top: 1px solid var(--line);
    padding-top: 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  h2 {
    font: 500 11px var(--mono);
    letter-spacing: 0.16em;
    text-transform: uppercase;
    color: var(--ink2);
    margin: 0;
  }
  .tier {
    font: 12px var(--ui);
    letter-spacing: 0;
    text-transform: none;
    color: var(--muted);
    margin-left: 6px;
  }
  label,
  .field {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 12.5px;
    color: var(--ink2);
    flex: 1;
    min-width: 0;
  }
  label.n {
    flex: 0 0 92px;
  }
  label.shape {
    flex: 0 1 320px;
  }
  label.check {
    flex-direction: row;
    align-items: center;
    flex: 0 0 auto;
    gap: 6px;
  }
  .block input:not([type='checkbox']),
  .block select {
    padding: 6px 9px;
    border: 1px solid var(--edge);
    border-radius: var(--r-input);
    background: var(--raise);
    color: var(--ink);
    font: 14px var(--ui);
  }
  .block input:not([type='checkbox']),
  .block select {
    height: 32px;
    padding: 0 9px;
  }
  .gm {
    color: var(--gm);
  }
  .row3 {
    display: flex;
    gap: 10px;
    align-items: flex-end;
    flex-wrap: wrap;
  }
  .card {
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .x {
    flex: none;
    padding: 2px 7px;
    color: var(--muted);
    font-size: 13px;
  }
  .add {
    align-self: flex-start;
    padding: 4px 12px;
    border: 1px dashed var(--edge);
    border-radius: var(--r-chip);
    font-size: 13px;
    color: var(--ink2);
  }
  .add:disabled {
    opacity: 0.45;
  }
  .small {
    font-size: 12.5px;
    color: var(--ink2);
  }
  .wants select,
  .sits select,
  .changes select {
    width: auto;
    max-width: 280px;
  }
  .wants,
  .sits,
  .changes {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 4px 2px 10px;
    border: 1px solid var(--edge);
    border-radius: var(--r-chip);
    font-size: 13px;
    background: var(--raise);
  }
  .chip.unlisted {
    border-style: dashed;
    color: var(--muted);
  }
  .meta {
    font-size: 11.5px;
    color: var(--muted);
  }
  .pairs {
    border-collapse: collapse;
    font-size: 13.5px;
  }
  .pairs td {
    padding: 4px 14px 4px 0;
    border-bottom: 1px solid var(--line);
  }
  .nums {
    font: 12px var(--mono);
  }
  .t {
    color: var(--tension);
  }
  .c {
    color: var(--complement);
  }
  .v {
    color: var(--volatile);
  }
  .target,
  .alt,
  .change {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .alt {
    align-items: flex-end;
  }
  .alt input {
    flex: 1;
  }
  .change input {
    width: 72px;
  }
  .got {
    font-size: 12.5px;
    color: var(--muted);
  }
  .got.match {
    color: var(--kyma);
  }
  .curve {
    margin: 0;
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .curve svg {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 6px;
  }
  .curve path {
    fill: none;
    stroke: var(--hostile);
    stroke-width: 2;
  }
  figcaption {
    font-size: 13px;
    color: var(--ink2);
  }
  .foot {
    border-top: 1px solid var(--line);
    padding-top: 14px;
    display: flex;
    gap: 10px;
    align-items: center;
    font-size: 13.5px;
  }
  .foot button {
    padding: 5px 12px;
  }
  .link {
    color: var(--muted);
    text-decoration: underline dotted;
  }
  .danger {
    color: var(--hostile);
  }
  .warn {
    color: var(--hostile);
  }
  .error {
    color: var(--hostile);
    font-size: 13.5px;
    margin: 0;
  }
</style>
