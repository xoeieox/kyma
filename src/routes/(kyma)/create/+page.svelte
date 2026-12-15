<script lang="ts">
  // Create front page (Create handoff screen 1, build plan r5 C1). "What are
  // we making?": a bar with pulled-in tokens, type chips with a local guess you
  // can override, and live results before anything is sent. Typing never
  // sends; Start ↵ opens a character draft in By hand with your line as an
  // authored description. Works with no model connected.
  import { clearDraft, draft as keep } from '$lib/kyma/drafts';
  import { onMount } from 'svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import Portrait from '$lib/kyma/components/Portrait.svelte';
  import KindGlyph from '$lib/kyma/components/create/KindGlyph.svelte';
  import KymaMark from '$lib/kyma/components/create/KymaMark.svelte';
  import { library } from '$lib/kyma/library-store.svelte';
  import { isTauri, listParts, archiveCharacter, restoreCharacter, portrait as fetchPortrait, type CardView, type PartView } from '$lib/kyma/library';
  import { prefs } from '$lib/kyma/prefs.svelte';
  import * as api from '$lib/kyma/create/api';
  import { blankRole, newScene, saveScene } from '$lib/kyma/scenes/api';
  import { newThing } from '$lib/kyma/things/api';
  import { newKind } from '$lib/kyma/monsters/api';
  import { newWorld } from '$lib/kyma/worlds/api';
  import { setUses } from '$lib/kyma/create/materials';
  import type { CharacterFields, DraftSummary, EntityKind } from '$lib/kyma/create/contracts';
  import { guessKind, keywords, matchScore } from '$lib/kyma/create/intent';

  type Chip = { kind: EntityKind; label: string; soon: boolean };
  // Scenes, items, settings and worlds are built in their own forms (S3,
  // D-059, D-205).
  const CHIPS: Chip[] = [
    { kind: 'character', label: 'Character', soon: false },
    { kind: 'scene', label: 'Scene', soon: false },
    { kind: 'world', label: 'World', soon: false },
    { kind: 'item', label: 'Item', soon: false },
    { kind: 'setting', label: 'Setting', soon: false },
    { kind: 'monster', label: 'Monster', soon: false }
  ];

  let query = $state('');
  let tokens = $state<CardView[]>([]);
  let override = $state<EntityKind | null>(null);
  const initialPanel = page.url.searchParams.get('panel');
  let panel = $state<'drafts' | 'library' | 'parts' | null>(initialPanel === 'drafts' ? 'drafts' : initialPanel === 'parts' ? 'parts' : null);
  let drafts = $state<DraftSummary[]>([]);
  // Parts bin (F1): met-in-play generations land here, not the roster.
  let parts = $state<PartView[]>([]);
  let partsQuery = $state('');
  let showArchived = $state(false);
  let openGroups = $state<Record<string, boolean>>({});
  let partsError = $state('');
  let partsNote = $state('');
  let partsBusy = $state(false);
  let partPortraits = $state<Record<string, string | null>>({});
  let error = $state('');
  let busy = $state(false);
  let chooser = $state<null | 'kit' | 'scenario' | 'greeting'>(null);
  let input: HTMLInputElement;

  onMount(() => {
    library.load();
    api.listDrafts().then((d) => (drafts = d)).catch((e) => (error = String(e)));
    loadParts();
    input?.focus();
  });

  const guess = $derived(guessKind(query, tokens.length, tokens.map(() => 'character' as EntityKind)));
  const kind = $derived<EntityKind | null>(override ?? guess.kind);
  const chosen = $derived(CHIPS.find((c) => c.kind === (kind ?? 'character'))!);
  const typed = $derived(query.trim().length > 0 || tokens.length > 0);
  const words = $derived(keywords(query));

  const fromLibrary = $derived(
    words.length
      ? library.cards
          .filter((c) => !tokens.some((t) => t.id === c.id))
          .map((c) => ({ c, s: matchScore(words, c.name, `${c.tags.join(' ')} ${c.description}`) }))
          .filter((x) => x.s > 0)
          .sort((a, b) => b.s - a.s)
          // Long descriptions brush against most words; keep the close matches.
          .filter((x, _, all) => x.s * 2 >= all[0].s)
          .slice(0, 4)
          .map((x) => x.c)
      : []
  );
  const matchingDrafts = $derived(
    prefs.suggestDrafts && words.length
      ? drafts
          .map((d) => ({ d, s: matchScore(words, d.name, d.description) }))
          .filter((x) => x.s > 0)
          .sort((a, b) => b.s - a.s)
          .slice(0, 3)
          .map((x) => x.d)
      : []
  );

  const guessLine = $derived(
    override ? (guess.kind === override || !guess.kind ? 'your pick' : `your pick · ${guess.line}`) : guess.line
  );

  // ── Parts bin (F1): the third top-level panel. Met-in-play generations are
  // deliberately unfinished parts; they are finished here (graduate) or set
  // aside (archive, reversible). Never auto-landed in the play roster. ──
  const pendingCount = $derived(parts.filter((p) => p.status === 'pending').length);
  const archivedCount = $derived(parts.filter((p) => p.status === 'archived').length);
  /** Parts grouped by the session they were met in; search filters across groups. */
  const partsGroups = $derived.by(() => {
    const q = partsQuery.trim().toLowerCase();
    const visible = parts.filter((p) => p.status === (showArchived ? 'archived' : 'pending'));
    const filtered = q
      ? visible.filter(
          (p) => p.name.toLowerCase().includes(q) || p.description.toLowerCase().includes(q) || (p.met_in ?? '').toLowerCase().includes(q)
        )
      : visible;
    const map = new Map<string, PartView[]>();
    for (const p of filtered) {
      const k = p.met_in ?? '(no session)';
      if (!map.has(k)) map.set(k, []);
      map.get(k)!.push(p);
    }
    return [...map.entries()].map(([session, ps]) => ({ session, parts: ps }));
  });
  /** Searching expands every matching group; otherwise the per-group toggle rules. */
  const groupOpen = (session: string) => (partsQuery.trim() ? true : !!openGroups[session]);
  function toggleGroup(session: string) {
    openGroups[session] = !openGroups[session];
  }
  async function loadParts() {
    try {
      parts = await listParts();
      partsError = '';
    } catch (e) {
      partsError = String(e);
    }
    for (const p of parts) {
      if (p.has_portrait && !(p.id in partPortraits)) {
        partPortraits[p.id] = null;
        fetchPortrait(p.id)
          .then((src) => (partPortraits[p.id] = src))
          .catch(() => (partPortraits[p.id] = null));
      }
    }
  }
  function toggleParts() {
    panel = panel === 'parts' ? null : 'parts';
    if (panel === 'parts') loadParts();
  }
  /** Finish = draft the part (create::draft_from_character) and open the editor; saving graduates it to an active head, and the met line survives. */
  async function finishPart(p: PartView) {
    if (partsBusy) return;
    partsBusy = true;
    try {
      const d = await api.editCharacter(p.id);
      goto(`/create/workbench?draft=${encodeURIComponent(d.id)}`);
    } catch (e) {
      partsError = String(e);
      partsBusy = false;
    }
  }
  /** Set aside = archive (F5), reversible: the button says so, and the Archived toggle restores it. */
  async function setPartAside(p: PartView) {
    if (partsBusy) return;
    partsBusy = true;
    partsNote = '';
    try {
      await archiveCharacter(p.id);
      await loadParts();
      partsNote = `Set ${p.name} aside - restore it from the Archived toggle.`;
    } catch (e) {
      partsError = String(e);
    } finally {
      partsBusy = false;
    }
  }
  async function restorePart(p: PartView) {
    if (partsBusy) return;
    partsBusy = true;
    partsNote = '';
    try {
      await restoreCharacter(p.id);
      await loadParts();
      partsNote = `Restored ${p.name} to the bin.`;
    } catch (e) {
      partsError = String(e);
    } finally {
      partsBusy = false;
    }
  }

  function pickChip(k: EntityKind) {
    override = override === k ? null : k;
  }

  function pullIn(c: CardView) {
    tokens = [...tokens, c];
    input?.focus();
  }

  function dropToken(id: string) {
    tokens = tokens.filter((t) => t.id !== id);
    input?.focus();
  }

  const blurb = (c: CardView) =>
    c.description.replaceAll('{{char}}', c.name).replaceAll('{{user}}', 'you').replace(/\s+/g, ' ').trim();

  /** Off to the new thing: your line went with it, so it is no longer a draft. */
  function leave(url: string) {
    clearDraft('create-home');
    goto(url);
  }

  async function start() {
    if (busy || chosen.soon) return;
    busy = true;
    try {
      if (chosen.kind === 'scene') {
        // Your line goes to Kyma; the title is yours to name.
        // People pulled in take seats in it.
        const v = await newScene('');
        const roles = tokens.map((t) => ({ ...blankRole(), name: t.name, bound: { kind: 'library' as const, id: t.id } }));
        await saveScene({ ...v.scene, roles: [...v.scene.roles, ...roles] });
        // Start makes it with Kyma, who answers what you typed.
        leave(`/create/scene?id=${encodeURIComponent(v.scene.id)}&kyma=1&say=${encodeURIComponent(query.trim())}`);
        return;
      }
      if (chosen.kind === 'monster') {
        // Your line names it; Kyma drafts what a loaded mod needs from its words.
        const v = await newKind(query.trim().slice(0, 60));
        leave(`/create/monster?id=${encodeURIComponent(v.kind.id)}`);
        return;
      }
      if (chosen.kind === 'world') {
        // A world starts from its center (D-205): your line is the center, in
        // your words. People pulled in come along as materials (Inspire).
        const v = await newWorld('', query.trim());
        if (tokens.length)
          await setUses('world', v.world.id, tokens.map((t) => ({ materialId: t.id, kind: 'character', verb: 'inspire' as const, name: t.name })));
        leave(`/create/world?id=${encodeURIComponent(v.world.id)}`);
        return;
      }
      if (chosen.kind === 'item' || chosen.kind === 'setting') {
        // Your line goes to Kyma, who answers it; the name is yours to give.
        const v = await newThing(chosen.kind);
        leave(`/create/thing?kind=${chosen.kind}&id=${encodeURIComponent(v.thing.id)}&kyma=1&say=${encodeURIComponent(query.trim())}`);
        return;
      }
      // With Kyma: the line is what you said to Kyma, not the description.
      const d = await api.newDraft('');
      if (tokens.length) {
        // Pulled-in material inspires by default (mood and style only); the
        // use is recorded so a later publish can say what shaped her.
        const fields: CharacterFields = {
          ...d.fields,
          uses: tokens.map((t) => ({ materialId: t.id, verb: 'inspire' as const, name: t.name }))
        };
        await api.updateDraft(d.id, fields, d.provenance);
      }
      // Start ↵ makes it with Kyma; By hand stays a form.
      leave(`/create/workbench?draft=${encodeURIComponent(d.id)}&mode=kyma&say=${encodeURIComponent(query.trim())}`);
    } catch (e) {
      error = String(e);
      busy = false;
    }
  }

  async function byHand() {
    if (busy) return;
    busy = true;
    try {
      const d = await api.newDraft('');
      goto(`/create/workbench?draft=${encodeURIComponent(d.id)}`);
    } catch (e) {
      error = String(e);
      busy = false;
    }
  }

  /** The "can't yet" offers: put the line into a character you already have,
   *  as your own words, in a draft you review before saving. */
  async function giveTo(c: CardView) {
    const how = chooser;
    chooser = null;
    if (!how || busy) return;
    busy = true;
    try {
      const d = await api.editCharacter(c.id);
      const line = query.trim();
      const f = { ...d.fields };
      const prov = { ...d.provenance };
      const para = (old: string) => (old.trim() ? `${old.trim()}\n\n${line}` : line);
      if (how === 'kit') {
        f.description = para(f.description);
        prov.description = 'authored';
      } else if (how === 'scenario') {
        f.scenario = para(f.scenario);
        prov.scenario = 'authored';
      } else if (!f.first_mes.trim()) {
        f.first_mes = line;
        prov.first_mes = 'authored';
      } else {
        f.alternate_greetings = [...f.alternate_greetings, line];
        prov.alternate_greetings = 'authored';
      }
      await api.updateDraft(d.id, f, prov);
      goto(`/create/workbench?draft=${encodeURIComponent(d.id)}`);
    } catch (e) {
      error = String(e);
      busy = false;
    }
  }

  async function importCards() {
    if (!isTauri()) {
      goto('/play');
      return;
    }
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ multiple: true, filters: [{ name: 'Character cards', extensions: ['png', 'json', 'charx'] }] });
    if (!picked) return;
    await library.importPaths(Array.isArray(picked) ? picked : [picked]);
    const added = library.lastImport?.added.map((a) => a.id) ?? [];
    if (added.length) goto(`/create/import?ids=${added.map(encodeURIComponent).join(',')}`);
    else goto('/play');
  }

  async function setAside(id: string) {
    await api.abandonDraft(id).catch((e) => (error = String(e)));
    drafts = drafts.filter((d) => d.id !== id);
    confirmAside = null;
  }
  let confirmAside = $state<string | null>(null);

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.isComposing) {
      e.preventDefault();
      start();
    } else if (e.key === 'Backspace' && !query && tokens.length) {
      tokens = tokens.slice(0, -1);
    }
  }

  function onWindowKey(e: KeyboardEvent) {
    if (e.key !== 'Escape') return;
    if (chooser) chooser = null;
    else if (panel) panel = null;
  }

  type Offer = { title: string; sub: string; glyph: EntityKind; act: string; go: () => void };
  const offers = $derived.by<Offer[]>(() => {
    const k = chosen.kind;
    if (k === 'character') return [];
    if (k === 'item')
      return [
        { title: 'Give it to someone', sub: 'it goes into a character’s description, in your words', glyph: 'character', act: 'Choose…', go: () => (chooser = 'kit') }
      ];
    if (k === 'setting' || k === 'world')
      return [
        { title: 'Make it where someone’s sessions start', sub: 'it goes into a character’s scenario', glyph: 'character', act: 'Choose…', go: () => (chooser = 'scenario') }
      ];
    return [
      { title: 'Or make it someone’s opening scene', sub: 'a first message, or another greeting if they have one', glyph: 'character', act: 'Choose…', go: () => (chooser = 'greeting') }
    ];
  });
</script>

<svelte:window onkeydown={onWindowKey} />

<TopBar active="create" />

<main class="front">
  <button aria-label="Drafts"
    class="edge-pill left"
    aria-expanded={panel === 'drafts'}
    onclick={() => (panel = panel === 'drafts' ? null : 'drafts')}>Drafts <span class="n">{drafts.length}</span> ▸</button
  >
  <button aria-label="Parts bin"
    class="edge-pill parts"
    aria-expanded={panel === 'parts'}
    onclick={toggleParts}>Parts bin · <span class="n">{pendingCount}</span> ▸</button
  >
  <button aria-label="Library"
    class="edge-pill right"
    aria-expanded={panel === 'library'}
    onclick={() => (panel = panel === 'library' ? null : 'library')}>◂ Library <span class="n">{library.cards.length}</span></button
  >

  {#if panel === 'drafts'}
    <aside class="edge-panel left" aria-label="Drafts">
      <span class="k-label">Drafts · not in your roster yet</span>
      {#if drafts.length}
        <ul>
          {#each drafts as d (d.id)}
            <li class="panel-row">
              <KindGlyph kind="character" name={d.name} draft size={30} />
              <a aria-label="Open draft {d.name || 'Untitled'}" class="panel-main" href="/create/workbench?draft={encodeURIComponent(d.id)}">
                <b>{d.name || 'Untitled'}</b>
                <span class="why">{d.parent_id ? 'editing a roster character' : d.description || 'no description yet'}</span>
              </a>
              {#if confirmAside === d.id}
                <button aria-label="Set {d.name || 'this draft'} aside for sure" class="aside-btn sure" onclick={() => setAside(d.id)}>Set aside</button>
              {:else}
                <button class="aside-btn" aria-label="Set {d.name || 'this draft'} aside" onclick={() => (confirmAside = d.id)}>✕</button>
              {/if}
            </li>
          {/each}
        </ul>
        <p class="panel-foot">Set aside keeps a draft out of this list. Nothing is deleted.</p>
      {:else}
        <p class="panel-empty">No drafts. Start one below, and Close keeps it here.</p>
      {/if}
    </aside>
  {:else if panel === 'library'}
    <aside class="edge-panel right" aria-label="Library">
      <span class="k-label">Your library</span>
      {#if library.cards.length}
        <ul>
          {#each library.cards as c (c.id)}
            <li class="panel-row">
              <Portrait card={c} size={30} />
              <span class="panel-main">
                <b>{c.name}</b>
                <span class="why">character · {blurb(c)}</span>
              </span>
              <button aria-label="Pull in {c.name}" class="pull small" onclick={() => pullIn(c)} disabled={tokens.some((t) => t.id === c.id)}>+ Pull in</button>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="panel-empty">Nothing yet. Import a card or make someone.</p>
      {/if}
    </aside>
  {:else if panel === 'parts'}
    <aside class="edge-panel parts" aria-label="Parts bin">
      <span class="k-label">Parts bin · {pendingCount}</span>
      <p class="panel-foot parts-copy">A part, not a character - finish it here, or set it aside.</p>
      <label class="search parts-search">
        <span aria-hidden="true">⌕</span>
        <span class="sr-only">Search parts</span>
        <input aria-label="Search parts" type="search" placeholder="Search parts" bind:value={partsQuery} />
      </label>
      <label class="archived-toggle">
        <input type="checkbox" bind:checked={showArchived} aria-label="Show set-aside parts" />
        Archived ({archivedCount})
      </label>
      {#if partsError}<p class="error">✕ {partsError}</p>{/if}
      {#if partsNote}<p class="panel-foot" role="status">{partsNote}</p>{/if}
      {#if partsGroups.length}
        <div class="part-groups">
          {#each partsGroups as g (g.session)}
            <div class="part-group-wrap">
              <button class="part-group" aria-label="{g.session} · {g.parts.length} parts" aria-expanded={groupOpen(g.session)} onclick={() => toggleGroup(g.session)}>
                <span class="part-group-caret" aria-hidden="true">{groupOpen(g.session) ? '▾' : '▸'}</span>
                <span class="part-group-name">{g.session}</span>
                <span class="part-group-count">{g.parts.length}</span>
              </button>
              {#if groupOpen(g.session)}
                <ul class="part-list">
                  {#each g.parts as p (p.id)}
                    <li class="part-row">
                      {#if p.has_portrait && partPortraits[p.id]}
                        <img class="part-face" src={partPortraits[p.id]} alt="" />
                      {:else}
                        <span class="part-face init" aria-hidden="true">{p.name.trim()[0] ?? '?'}</span>
                      {/if}
                      <span class="part-main">
                        <span class="part-name-row">
                          <b>{p.name}</b>
                          {#if p.finished_elsewhere}<span class="part-badge" title="The lineage already has a finished version">finished elsewhere</span>{/if}
                        </span>
                        <span class="part-met">met in {p.met_in ?? 'no session'}{#if p.met_at} · {p.met_at.slice(0, 10)}{/if}</span>
                        <span class="part-desc">{p.description}</span>
                        <span class="part-tagline">A part, not a character - finish it here, or set it aside.</span>
                      </span>
                      {#if showArchived}
                        <button class="part-act restore" aria-label="Restore {p.name} to the bin" onclick={() => restorePart(p)} disabled={partsBusy}>Restore</button>
                      {:else}
                        <button class="part-act finish" aria-label="Finish {p.name}" title="Finish it in Create - complete the fields and save, and it graduates to your roster" onclick={() => finishPart(p)} disabled={partsBusy}>Finish</button>
                        <button class="part-act aside" aria-label="Set {p.name} aside" title="Archive, not delete - you can restore it from the Archived toggle" onclick={() => setPartAside(p)} disabled={partsBusy}>Set aside</button>
                      {/if}
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>
          {/each}
        </div>
      {:else}
        <p class="panel-empty">{showArchived ? 'Nothing set aside.' : 'No parts. The story hasn’t brought anyone in yet.'}</p>
      {/if}
    </aside>
  {/if}

  <div class="centre">
    <KymaMark />
    <h1>What are we making?</h1>

    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="bar" role="presentation" onclick={() => input?.focus()}>
      {#each tokens as t (t.id)}
        <span class="token">
          <KindGlyph kind="character" name={t.name} size={20} />
          <b>{t.name}</b>
          <button class="token-x" aria-label="Remove {t.name}" onclick={() => dropToken(t.id)}>✕</button>
        </span>
      {/each}
      <input
        bind:this={input}
        bind:value={query}
        use:keep={{ key: 'create-home', value: query }}
        onkeydown={onKey}
        placeholder={tokens.length ? '' : 'a lighthouse keeper’s apprentice who…'}
        aria-label="What are we making?"
      />
      <span class="keycap" aria-hidden="true">↵</span>
    </div>

    <div class="chips" role="group" aria-label="What kind of thing">
      {#each CHIPS as c (c.kind)}
        <button aria-label={c.label}
          class="chip"
          class:soon={c.soon}
          class:on={kind === c.kind}
          class:dim={!!kind && kind !== c.kind}
          aria-pressed={kind === c.kind}
          onclick={() => pickChip(c.kind)}
        >
          <span class="chip-g" aria-hidden="true">{c.kind === 'character' ? '◉' : c.kind === 'scene' ? '▤' : c.kind === 'world' ? '◍' : c.kind === 'item' ? '◆' : c.kind === 'monster' ? '✷' : '⌂'}</span>
          {c.label}{#if c.soon}<span class="soon-tag">soon</span>{/if}
        </button>
      {/each}
      <span class="guess" aria-live="polite">{typed ? guessLine : ''}</span>
    </div>

    {#if error}<p class="error">✕ {error}</p>{/if}

    {#if typed}
      <section class="group" aria-label="Make">
        <span class="k-label">Make</span>
        {#if !chosen.soon}
          <div class="make-row">
            <KindGlyph kind={chosen.kind} size={32} />
            <span class="row-main">
              <b>Start {chosen.kind === 'item' ? 'an' : 'a'} {chosen.label.toLowerCase()}</b>
              {#if query.trim()}<span class="quote">“{query.trim()}”</span>{/if}
            </span>
            <button aria-label="Start" class="k-primary start" onclick={start} disabled={busy}>Start ↵</button>
          </div>
        {:else}
          <div class="make-row stub">
            <KindGlyph kind={chosen.kind} size={32} />
            <span class="row-main">
              <b>{chosen.label}s aren’t buildable yet</b>
              {#if query.trim()}<span class="quote">“{query.trim()}”</span>{/if}
            </span>
          </div>
        {/if}
        {#each offers as o (o.title)}
          <div class="row">
            <KindGlyph kind={o.glyph} size={32} />
            <span class="row-main"><b>{o.title}</b><span class="why">{o.sub}</span></span>
            <span class="anchor">
              <button aria-label="{o.act}: {o.title}" class="pull" onclick={o.go} disabled={busy || (o.act === 'Choose…' && !query.trim())}>{o.act}</button>
            </span>
          </div>
        {/each}
        {#if chooser}
          <div class="chooser" role="dialog" aria-label="Choose a character">
            <span class="k-label">Who gets it?</span>
            {#if library.cards.length}
              <ul>
                {#each library.cards as c (c.id)}
                  <li>
                    <button aria-label="Give it to {c.name}" class="choose-row" onclick={() => giveTo(c)}>
                      <Portrait card={c} size={26} /><b>{c.name}</b>
                    </button>
                  </li>
                {/each}
              </ul>
            {:else}
              <p class="panel-empty">Your roster is empty. Make someone first.</p>
            {/if}
            <p class="panel-foot">It opens as a draft of them: nothing changes until you save.</p>
          </div>
        {/if}
      </section>

      {#if fromLibrary.length}
        <section class="group" aria-label="From your library">
          <span class="k-label">{chosen.kind === 'item' ? 'Ideas you already have' : 'From your library'}</span>
          {#each fromLibrary as c (c.id)}
            <div class="row">
              <Portrait card={c} size={32} />
              <span class="row-main"><b>{c.name}</b><span class="why">character · {blurb(c)}</span></span>
              <button aria-label="Pull in {c.name} from your library" class="pull" onclick={() => pullIn(c)}>+ Pull in</button>
            </div>
          {/each}
        </section>
      {/if}

      {#if matchingDrafts.length}
        <section class="group" aria-label="Drafts that match">
          <span class="k-label">Drafts that match</span>
          {#each matchingDrafts as d (d.id)}
            <div class="row">
              <KindGlyph kind="character" name={d.name} draft size={32} />
              <span class="row-main"><b>{d.name || 'Untitled'}</b><span class="why">draft · {d.description}</span></span>
              <a aria-label="Open the matching draft {d.name || 'Untitled'}" class="pull" href="/create/workbench?draft={encodeURIComponent(d.id)}">Open</a>
            </div>
          {/each}
        </section>
      {/if}
    {/if}

    <div class="foot">
      <button aria-label="Import a card" class="foot-link" onclick={importCards}>⇪ Import a card</button>
      <span aria-hidden="true">·</span>
      <button aria-label="Fill in a form by hand" class="foot-link" onclick={byHand}>✎ Fill in a form by hand</button>
      <span aria-hidden="true">·</span>
      <a aria-label="Try a cast" class="foot-link" href="/create/cast">⚖ Try a cast</a>
      <span aria-hidden="true">·</span>
      <a aria-label="Scenes" class="foot-link" href="/create/scene">▤ Scenes</a>
      <span aria-hidden="true">·</span>
      <a aria-label="Items" class="foot-link" href="/create/thing?kind=item">◆ Items</a>
      <span aria-hidden="true">·</span>
      <a aria-label="Settings" class="foot-link" href="/create/thing?kind=setting">⌂ Settings</a>
      <span aria-hidden="true">·</span>
      <a aria-label="Monsters" class="foot-link" href="/create/monster">✷ Monsters</a>
      <span aria-hidden="true">·</span>
      <a aria-label="Worlds" class="foot-link" href="/create/world">◍ Worlds</a>
    </div>
  </div>
</main>

<style>
  .front {
    flex: 1;
    position: relative;
    overflow-y: auto;
  }
  .edge-pill {
    position: absolute;
    top: 12px;
    z-index: 4;
    padding: 4px 12px !important;
    border-radius: 999px;
    border: 1px solid var(--line) !important;
    background: color-mix(in srgb, var(--panel) 80%, transparent) !important;
    font-size: 13px;
    color: var(--ink2);
  }
  .edge-pill.left {
    left: 16px;
  }
  .edge-pill.parts {
    top: 48px;
    left: 16px;
  }
  .edge-pill.right {
    right: 16px;
  }
  .n {
    font: 11px var(--mono);
    color: var(--muted);
    margin-left: 2px;
  }
  .edge-panel {
    position: absolute;
    top: 48px;
    width: 300px;
    max-height: calc(100% - 64px);
    overflow-y: auto;
    z-index: 5;
    padding: 14px;
    border-radius: 14px;
    border: 1px solid var(--line);
    background: color-mix(in srgb, var(--panel) 88%, transparent);
    backdrop-filter: blur(10px);
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.14);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .edge-panel.left {
    top: 88px;
    left: 16px;
  }
  .edge-panel.parts {
    top: 88px;
    left: 16px;
    width: 380px;
  }
  .edge-panel.right {
    right: 16px;
  }
  .edge-panel ul,
  .chooser ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .panel-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 0;
  }
  .panel-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    color: var(--ink) !important;
    text-decoration: none;
    font-size: 13.5px;
  }
  .why {
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .panel-empty,
  .panel-foot {
    margin: 0;
    font-size: 12.5px;
    color: var(--muted);
    line-height: 1.45;
  }
  .aside-btn {
    color: var(--muted);
    font-size: 12px;
    padding: 2px 6px !important;
    border-radius: 6px;
  }
  .aside-btn.sure {
    color: var(--hostile);
    border: 1.5px solid var(--hostile) !important;
    font-weight: 700;
  }

  .centre {
    max-width: 720px;
    margin: 0 auto;
    padding: 13vh 16px 48px;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 18px;
  }
  .centre > :global(.mark) {
    align-self: center;
  }
  h1 {
    margin: -6px 0 6px;
    text-align: center;
    font: 400 40px var(--prose);
    letter-spacing: -0.01em;
  }
  .bar {
    min-height: 54px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 8px 12px 8px 14px;
    border-radius: 14px;
    background: var(--panel);
    border: 1.5px solid var(--edge);
    cursor: text;
  }
  .bar:focus-within {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .bar input {
    flex: 1;
    min-width: 200px;
    border: 0;
    outline: 0;
    background: none;
    font: 18px var(--prose);
    color: var(--ink);
  }
  .bar input::placeholder {
    font-style: italic;
    color: var(--muted);
  }
  .keycap {
    font: 11px var(--mono);
    color: var(--muted);
    border: 1px solid var(--line);
    border-radius: 5px;
    padding: 2px 6px;
  }
  .token {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 3px 6px 3px 4px;
    border-radius: 999px;
    border: 1.5px solid var(--kyma);
    font-size: 13.5px;
  }
  .token-x {
    color: var(--muted);
    font-size: 11px;
    padding: 0 3px !important;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .chip {
    display: inline-flex !important;
    align-items: center;
    gap: 6px;
    padding: 5px 11px !important;
    border-radius: 999px;
    border: 1.5px solid var(--edge) !important;
    font-size: 13px;
    font-weight: 700;
  }
  .chip.soon {
    border-style: dashed !important;
    color: var(--muted);
    font-weight: 400;
  }
  .chip.on {
    background: var(--ink) !important;
    border-color: var(--ink) !important;
    color: var(--bg);
    border-style: solid !important;
  }
  .chip.dim {
    opacity: 0.55;
  }
  .chip-g {
    font-size: 11px;
  }
  .soon-tag {
    font: 10px var(--mono);
    letter-spacing: 0.06em;
    opacity: 0.85;
  }
  .guess {
    margin-left: auto;
    white-space: nowrap;
    font-size: 12.5px;
    font-style: italic;
    color: var(--muted);
  }
  .error {
    margin: 0;
    color: var(--hostile);
    border: 1.5px dashed var(--hostile);
    border-radius: 8px;
    padding: 8px 12px;
  }
  .group {
    display: flex;
    flex-direction: column;
    gap: 8px;
    position: relative;
  }
  .row,
  .make-row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 10px;
    border-radius: 10px;
  }
  .make-row {
    border: 1.5px solid var(--ink);
    background: var(--panel);
  }
  .make-row.stub {
    border-style: dashed;
    border-color: var(--edge);
  }
  .row-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 14px;
  }
  .quote {
    font: italic 14px var(--prose);
    color: var(--ink2);
  }
  .start {
    padding: 6px 12px;
    font-size: 13px;
  }
  .pull {
    padding: 4px 10px !important;
    border-radius: 7px;
    border: 1.5px solid var(--edge) !important;
    font-size: 12.5px;
    font-weight: 700;
    color: var(--ink) !important;
    text-decoration: none;
    white-space: nowrap;
  }
  .pull.small {
    font-size: 12px;
  }
  .pull:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .chooser {
    align-self: flex-end;
    width: 300px;
    max-height: 320px;
    overflow-y: auto;
    padding: 12px;
    border-radius: 12px;
    background: var(--raise);
    border: 1.5px solid var(--edge);
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.16);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .choose-row {
    width: 100%;
    display: flex !important;
    align-items: center;
    gap: 10px;
    padding: 5px 6px !important;
    border-radius: 6px;
    font-size: 13.5px;
  }
  .choose-row:hover {
    background: var(--panel) !important;
  }
  .foot {
    display: flex;
    justify-content: center;
    gap: 10px;
    margin-top: 10px;
    font-size: 13px;
    color: var(--muted);
  }
  .foot-link {
    color: var(--pc) !important;
    text-decoration: none;
  }
  .foot-link:hover {
    color: var(--ink) !important;
  }

  /* ── Parts bin (F1) ── */
  .parts-copy {
    font-style: italic;
  }
  .parts-search {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 8px;
    border-radius: 8px;
    border: 1.5px solid var(--edge);
    background: var(--panel);
  }
  .parts-search input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: 0;
    background: none;
    font: 13px var(--prose);
    color: var(--ink);
  }
  .archived-toggle {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12.5px;
    color: var(--ink2);
    cursor: pointer;
  }
  .part-groups {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .part-group-wrap {
    border: 1px solid var(--line);
    border-radius: 8px;
    overflow: hidden;
  }
  .part-group {
    width: 100%;
    display: flex !important;
    align-items: center;
    gap: 6px;
    padding: 6px 8px !important;
    background: var(--panel);
    font-size: 12.5px;
    font-weight: 700;
    color: var(--ink) !important;
    text-align: left;
  }
  .part-group-caret {
    font-size: 10px;
    color: var(--muted);
  }
  .part-group-name {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .part-group-count {
    font: 11px var(--mono);
    color: var(--muted);
  }
  .part-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
  }
  .part-row {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 7px 8px;
    border-top: 1px solid var(--line);
  }
  .part-face {
    flex: none;
    width: 30px;
    height: 30px;
    border-radius: 50%;
    object-fit: cover;
    object-position: center top;
    background: var(--raise);
  }
  .part-face.init {
    display: flex;
    align-items: center;
    justify-content: center;
    font: 400 13px var(--prose);
    color: var(--muted);
  }
  .part-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .part-name-row {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }
  .part-name-row b {
    font-size: 13px;
    color: var(--ink);
  }
  .part-badge {
    font: 600 9.5px var(--mono);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--kyma);
    border: 1px solid var(--kyma);
    border-radius: 999px;
    padding: 0 5px;
  }
  .part-met {
    font-size: 11px;
    color: var(--muted);
  }
  .part-desc {
    font-size: 12px;
    color: var(--ink2);
    line-height: 1.35;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .part-tagline {
    font-size: 10.5px;
    font-style: italic;
    color: var(--muted);
    line-height: 1.3;
  }
  .part-act {
    flex: none;
    align-self: center;
    padding: 3px 8px !important;
    border-radius: 7px;
    border: 1.5px solid var(--edge) !important;
    font-size: 11.5px;
    font-weight: 700;
    color: var(--ink) !important;
    white-space: nowrap;
  }
  .part-act.finish {
    border-color: var(--kyma) !important;
    color: var(--kyma) !important;
  }
  .part-act.aside {
    color: var(--muted) !important;
  }
  .part-act:disabled {
    opacity: 0.45;
    cursor: default;
  }
</style>
