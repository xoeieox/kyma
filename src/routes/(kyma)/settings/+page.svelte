<script lang="ts">
  // Settings: reading and page defaults (the Aa menu), and the models. Saved
  // setups are kept inside Kyma (ruling of 13 Oct); each lane either uses one
  // of them or stays on .env. Keys are never read back here, only their hint.
  import { onMount } from 'svelte';
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import ReadingMenu from '$lib/kyma/components/ReadingMenu.svelte';
  import SetupForm from '$lib/kyma/components/SetupForm.svelte';
  import {
    laneBind,
    llmCheck,
    llmStatus,
    guideNotesDefaultDir,
    message,
    setupHide,
    setupList,
    setupTest,
    type LaneStatus,
    type LlmStatus,
    type ModelSetup
  } from '$lib/kyma/chat';
  import { CTX_DEFAULTS, prefs, setPref, testerOn } from '$lib/kyma/prefs.svelte';
  import SettingsList from '$lib/kyma/components/SettingsList.svelte';
  import FirstRunCard from '$lib/kyma/components/FirstRunCard.svelte';
  import ContentScreen from '$lib/kyma/components/ContentScreen.svelte';
  import BudgetPanel from '$lib/kyma/components/BudgetPanel.svelte';
  import SeamsAccount from '$lib/kyma/components/SeamsAccount.svelte';
  import { GROUPS, applyClient, clientEntries, firstRunState, settingsExport, settingsGet, settingsImport, type FirstRun, type Setting } from '$lib/kyma/settings';
  import { listWorlds } from '$lib/kyma/worlds/api';

  import {
    bodyPacksReload,
    settingsAdultGet,
    settingsAdultSet,
    type AdultSetting,
    type PacksLoaded
  } from '$lib/kyma/body';

  // Gated families (the adult overlay): off until you say you're an adult.
  let adult = $state<AdultSetting | null>(null);
  let attest = $state(false);
  let packs = $state<PacksLoaded | null>(null);
  let adultErr = $state('');
  $effect(() => {
    settingsAdultGet()
      .then((a) => (adult = a))
      .catch(() => {});
    bodyPacksReload()
      .then((p) => (packs = p))
      .catch(() => {});
  });

  // Linked agents (D-313): whether Kyma edits to an agent's character carry over its next recompile, unless that character says otherwise.
  let carryDefault = $state(false);
  async function setCarryDefault(on: boolean) {
    try {
      const { carrySet } = await import('$lib/kyma/create/api');
      await carrySet(null, on);
      carryDefault = on;
    } catch (e) {
      digestErr = String(e);
    }
  }
  // Session digests (R2, D-314): written to a folder you pick when a chapter ends; nothing is sent anywhere.
  let digestFolder = $state('');
  let digestErr = $state('');
  // The will beside the folder (REVIEW-D 2c): off until the person says so.
  let digestAutoWrite = $state(false);
  async function setDigestAutoWrite(on: boolean) {
    digestErr = '';
    try {
      const { digestAutoWriteSet } = await import('$lib/kyma/lore');
      await digestAutoWriteSet(on);
      digestAutoWrite = on;
    } catch (e) {
      digestErr = String(e);
    }
  }
  async function chooseDigestFolder(off = false) {
    digestErr = '';
    try {
      let dir = '';
      if (!off) {
        const { open } = await import('@tauri-apps/plugin-dialog');
        const picked = await open({ directory: true, multiple: false, defaultPath: digestFolder || undefined });
        if (typeof picked !== 'string') return;
        dir = picked;
      }
      const { digestFolderSet } = await import('$lib/kyma/lore');
      await digestFolderSet(dir);
      digestFolder = dir;
    } catch (e) {
      digestErr = String(e);
    }
  }

  async function setAdult(on: boolean) {
    adultErr = '';
    try {
      adult = await settingsAdultSet(on, on && attest);
      attest = false;
      packs = await bodyPacksReload();
    } catch (e) {
      adultErr = String(e);
    }
  }


  // The registry: search, group tabs, the level changes land on, and the settings profile.
  let query = $state('');
  let group = $state<'all' | 'connect' | 'play' | 'content' | 'agents' | 'account' | 'advanced'>('all');
  let levelPick = $state('app');
  let worlds = $state<{ id: string; name: string }[]>([]);
  let firstRun = $state<FirstRun | null>(null);
  let profileMsg = $state('');
  /** A section shows when its group is picked (or All) and the search matches its words. */
  function vis(g: string, words: string) {
    if (group !== 'all' && group !== g) return false;
    const q = query.trim().toLowerCase();
    return !q || words.includes(q) || q.split(/\s+/).every((w) => words.includes(w));
  }
  async function exportProfile() {
    profileMsg = '';
    try {
      const p = await settingsExport(true);
      p.client = clientEntries(await settingsGet());
      const url = URL.createObjectURL(new Blob([JSON.stringify(p, null, 2)], { type: 'application/json' }));
      const a = document.createElement('a');
      a.href = url;
      a.download = 'kyma-settings.json';
      a.click();
      URL.revokeObjectURL(url);
      profileMsg = 'Saved kyma-settings.json. Gated content and per-session choices are never included.';
    } catch (e) {
      profileMsg = String(e);
    }
  }
  async function importProfile(e: Event) {
    profileMsg = '';
    const input = e.currentTarget as HTMLInputElement;
    const f = input.files?.[0];
    input.value = '';
    if (!f) return;
    try {
      const prof = JSON.parse(await f.text());
      const r = await settingsImport(prof, false);
      applyClient(r.client, await settingsGet());
      profileMsg = `Applied ${r.applied + Object.keys(r.client).length} settings.${r.skipped.length ? ` Skipped ${r.skipped.length}: ${r.skipped.map((x) => `${x.id} (${x.why})`).join('; ')}` : ''}`;
      levelPick = 'app';
    } catch (err) {
      profileMsg = `That didn't read as a Kyma settings profile: ${String(err)}`;
    }
  }
  onMount(() => {
    listWorlds().then((w) => (worlds = w.map((x) => ({ id: x.id, name: x.name })))).catch(() => {});
    firstRunState().then((f) => (firstRun = f)).catch(() => {});
  });

  // Where Settings was opened from (a session), so there's a way straight back.
  const from = $derived.by(() => {
    const f = page.url.searchParams.get('from') ?? '';
    return f.startsWith('/') && !f.startsWith('//') ? f : null;
  });

  const BUDGETS = [1024, 2048, 4096, 8192, 16384];
  let custom = $state(prefs.maxTokens && !BUDGETS.includes(prefs.maxTokens) ? String(prefs.maxTokens) : '');

  function setBudget(n: number | null) {
    setPref('maxTokens', n);
    if (n === null || BUDGETS.includes(n)) custom = '';
  }
  function setCustom() {
    const n = Math.round(Number(custom));
    if (Number.isFinite(n) && n >= 128 && n <= 32768) setPref('maxTokens', n);
  }

  /** A Context number: blank goes back to its default. */
  type CtxKey = 'ctxLines' | 'ctxTokens' | 'compactMin' | 'compactMax' | 'summaryTokens';
  function setCtx(key: CtxKey, raw: string, lo: number, hi: number) {
    const t = raw.trim();
    if (t === '') return setPref(key, null);
    const n = Math.round(Number(t));
    if (Number.isFinite(n)) setPref(key, Math.min(hi, Math.max(lo, n)));
  }

  type Check = { status: 'idle' | 'testing' | 'ok' | 'fail'; models: string[]; error: string; ms: number };

  let status = $state<LlmStatus | null>(null);
  let loadError = $state('');
  /** Test results, by lane key or by setup id. */
  let checks = $state<Record<string, Check>>({});
  let setups = $state<ModelSetup[]>([]);
  /** Which form is open: "new" for Add a setup, a setup's id for Edit, or null. */
  let editing = $state<string | null>(null);
  /** The setup whose Hide is waiting for a second click. */
  let hideArmed = $state<string | null>(null);
  let setupError = $state('');
  const envBudget = $derived(status?.chat.max_tokens ?? null);

  /** Reads the lanes and the saved setups together. */
  async function reload() {
    const [s, list] = await Promise.all([llmStatus(), setupList()]);
    status = s;
    setups = list;
  }

  /** Where bug notes go when no folder is set (the app's own folder). */
  let notesDefault = $state('');

  onMount(async () => {
    import('$lib/kyma/lore').then((m) => m.digestFolderGet()).then((d) => (digestFolder = d)).catch(() => {});
    import('$lib/kyma/lore').then((m) => m.digestAutoWriteGet()).then((d) => (digestAutoWrite = d === 'on')).catch(() => {});
    import('$lib/kyma/create/api').then((m) => m.carryGet(null)).then((c) => (carryDefault = c.default)).catch(() => {});
    guideNotesDefaultDir().then((d) => (notesDefault = d)).catch(() => {});
    try {
      await reload();
      if (status?.chat.configured) check(status.chat);
    } catch (e) {
      loadError = message(e);
    }
  });

  async function check(l: LaneStatus) {
    checks[l.lane] = { status: 'testing', models: [], error: '', ms: 0 };
    const t0 = performance.now();
    try {
      const models = await llmCheck(l.lane);
      checks[l.lane] = { status: 'ok', models, error: '', ms: Math.round(performance.now() - t0) };
    } catch (e) {
      checks[l.lane] = { status: 'fail', models: [], error: message(e), ms: 0 };
    }
  }

  /** Point a lane at a saved setup, or at .env when `value` is empty. */
  async function bindLane(lane: 'chat' | 'utility', value: string) {
    setupError = '';
    try {
      await laneBind(lane, value || null);
      delete checks[lane];
    } catch (e) {
      setupError = message(e);
    }
    await reload().catch(() => {});
  }

  async function testSetup(id: string) {
    checks[id] = { status: 'testing', models: [], error: '', ms: 0 };
    try {
      const models = await setupTest(id);
      checks[id] = { status: 'ok', models, error: '', ms: 0 };
    } catch (e) {
      checks[id] = { status: 'fail', models: [], error: message(e), ms: 0 };
    }
  }

  /** First click arms "Hide?"; the second hides. Nothing is deleted. */
  async function hide(id: string) {
    if (hideArmed !== id) {
      hideArmed = id;
      return;
    }
    hideArmed = null;
    setupError = '';
    try {
      await setupHide(id);
    } catch (e) {
      setupError = message(e);
    }
    await reload().catch(() => {});
  }

  /** A form saved: close it and refresh, so names and lanes show the new values. */
  async function saved(s: ModelSetup) {
    editing = null;
    delete checks[s.id];
    await reload().catch((e) => (setupError = message(e)));
  }

  const LANES: { key: 'chat' | 'utility'; title: string; blurb: string }[] = [
    { key: 'chat', title: 'Chat', blurb: 'Voices the characters in your sessions.' },
    { key: 'utility', title: 'Utility', blurb: 'Background work: Kyma reads new cards here. Without it, the Chat lane does.' }
  ];
  const ENV = (lane: string) => ['PROVIDER', 'BASE_URL', 'MODEL', 'API_KEY', 'MAX_TOKENS', 'AUTH', 'HEADERS'].map((f) => `KYMA_LLM_${lane.toUpperCase()}_${f}`);
</script>

<svelte:window onkeydown={(e) => from && e.key === 'Escape' && goto(from)} />

<TopBar active="settings" />

<main class="page">
  <div class="col">
    {#if from}
      <a aria-label="Back to your session" class="back k-primary" href={from}>← Back to your session</a>
    {/if}
    <h1>Settings</h1>
    <FirstRunCard {firstRun} />

    <div class="card finder">
      <input type="search" aria-label="Search settings" placeholder="Search settings" bind:value={query} />
      <div class="tabs" role="group" aria-label="Settings groups">
        <button aria-label="Show all settings" type="button" class="tab" aria-pressed={group === 'all'} onclick={() => (group = 'all')}>All</button>
        {#each GROUPS as g (g.id)}
          <button aria-label="Show {g.label} settings" type="button" class="tab" aria-pressed={group === g.id} title={g.blurb} onclick={() => (group = g.id)}>{g.label}</button>
        {/each}
      </div>
      <label class="lvl">
        <span>Changes here apply to</span>
        <select aria-label="Settings level" bind:value={levelPick}>
          <option value="app">this install (your defaults)</option>
          {#each worlds as w (w.id)}<option value={w.id}>the world {w.name}</option>{/each}
        </select>
      </label>
      <p class="small">A session can still change a setting for itself from its own menu; that wins over the world and over your defaults, and clearing it goes back.</p>
      <div class="actions">
        <button type="button" class="k-outline btn" aria-label="Export my settings" onclick={exportProfile}>Export settings…</button>
        <label class="k-outline btn pick">Import settings…<input type="file" accept="application/json,.json" aria-label="Import settings" onchange={importProfile} hidden /></label>
      </div>
      {#if profileMsg}<p class="small" role="status">{profileMsg}</p>{/if}
    </div>
    {#if vis('play', 'reading text size width skin voices long replies aa')}
    <section>
      <h2 class="k-label">Reading</h2>
      <p class="lead">How sessions read. You can change these from <b class="aa">Aa</b> inside any session too.</p>
      <div class="card reading"><ReadingMenu /></div>
    </section>
    {/if}
    {#if vis('connect', 'models saved setups server lane chat utility key provider')}
    <section id="models">
      <h2 class="k-label">Models</h2>
      <p class="lead">
        Kyma talks to any OpenAI-compatible server (local vLLM, sglang, Ollama, OpenRouter, OpenAI) or Anthropic.
        Save a setup here, then point a lane at it under <b>Uses</b>; the change applies at once. A lane on
        <b>From .env</b> reads <code>.env</code> next to Kyma at start, so a change there needs a restart. Inside a
        session, the model button in the top bar picks a saved setup or a model the server offers.
      </p>
      {#if status}
        <div class="card config-file">
          <b class="config-title">Config file</b>
          {#if status.env_files.cwd}
            <div>Read from <code class="mono">{status.env_files.cwd}</code></div>
          {/if}
          <div>
            App folder: <code class="mono">{status.env_files.app_dir}</code>
            {#if status.env_files.app_dir_found}
              <span class="found">found</span>
            {:else}
              <span class="missing">not found — put your <code>.env</code> here so Kyma finds it however it's launched</span>
            {/if}
          </div>
        </div>
      {/if}
      {#if loadError}
        <div class="status fail"><b>✕</b> {loadError}</div>
      {:else if status}
        <div class="setups">
          <div class="setups-head">
            <h3 class="k-label">Saved setups</h3>
            {#if editing !== 'new'}
              <button aria-label="Add a setup" class="k-outline btn" onclick={() => (editing = 'new')}>Add a setup</button>
            {/if}
          </div>

          {#if editing === 'new'}
            <SetupForm ondone={saved} oncancel={() => (editing = null)} />
          {:else if !setups.length}
            <p class="lead">
              None yet. A setup keeps a server's address, model and key, so a lane can use it.
            </p>
          {/if}

          {#each setups as s (s.id)}
            {@const c = checks[s.id]}
            {#if editing === s.id}
              <SetupForm setup={s} ondone={saved} oncancel={() => (editing = null)} />
            {:else}
              <div class="card setup">
                <div class="setup-head">
                  <b class="setup-name">{s.name}</b>
                  <span class="pill">{s.wire === 'anthropic' ? 'Anthropic' : 'OpenAI-compatible'}</span>
                </div>
                <dl>
                  <dt>Model</dt><dd class="mono">{s.model}</dd>
                  <dt>Key</dt><dd class="mono">{s.key_hint ?? 'none saved'}</dd>
                </dl>
                {#if c?.status === 'ok'}
                  <div class="status ok">
                    <b>✓ Connected.</b>
                    {#if c.models.length}Serves {c.models.join(', ')}.{/if}
                  </div>
                {:else if c?.status === 'fail'}
                  <div class="status fail"><b>✕</b> {c.error}</div>
                {/if}
                <div class="actions">
                  <button aria-label="Edit the setup {s.name}" class="k-outline btn" onclick={() => (editing = s.id)}>Edit</button>
                  <button aria-label="Test the setup {s.name}" class="k-outline btn" onclick={() => testSetup(s.id)} disabled={c?.status === 'testing'}>
                    {c?.status === 'testing' ? '◌ Testing…' : 'Test'}
                  </button>
                  <button aria-label="Hide the setup {s.name}"
                    class="k-outline btn hide"
                    class:armed={hideArmed === s.id}
                    onclick={() => hide(s.id)}
                    onblur={() => hideArmed === s.id && (hideArmed = null)}
                    title="Hide this setup. It leaves the lists; nothing is deleted."
                  >
                    {hideArmed === s.id ? 'Hide?' : 'Hide'}
                  </button>
                </div>
              </div>
            {/if}
          {/each}

          {#if setupError}<div class="status fail"><b>✕</b> {setupError}</div>{/if}
        </div>

        {#each LANES as l (l.key)}
          {@const s = status[l.key]}
          {@const c = checks[l.key]}
          <div class="card lane">
            <div class="lane-head">
              <span class="diamond" class:off={!s.configured} aria-hidden="true"></span>
              <b class="lane-title">{l.title}</b>
              <span class="lane-blurb">{l.blurb}</span>
            </div>
            <div class="uses">
              <label>
                <span class="k-label">Uses</span>
                <select aria-label="{l.title} uses"
                  value={s.setup_id ?? ''}
                  onchange={(e) => bindLane(l.key, (e.currentTarget as HTMLSelectElement).value)}
                >
                  <option value="">From .env</option>
                  {#each setups as x (x.id)}
                    <option value={x.id}>{x.name}</option>
                  {/each}
                </select>
              </label>
              <span class="source">Source: <b>{s.source === 'setup' ? (s.setup_name ?? 'a saved setup') : '.env'}</b></span>
            </div>
            {#if s.configured}
              <dl>
                <dt>Kind</dt><dd>{s.kind === 'anthropic' ? 'Anthropic' : 'OpenAI-compatible'}</dd>
                {#if s.base_url}<dt>Base URL</dt><dd class="mono">{s.base_url}</dd>{/if}
                <dt>Model</dt><dd class="mono">{s.model ?? 'whatever the server serves first'}</dd>
                <dt>Key</dt><dd>{s.has_key ? '•••• set' : 'none (fine for local servers)'}</dd>
              </dl>
              {#if c?.status === 'ok'}
                <div class="status ok">
                  <b>✓ Connected.</b>
                  {#if c.models.length}Serves {c.models.join(', ')}.{/if}
                  <span class="mono small">{c.ms} ms</span>
                </div>
              {:else if c?.status === 'fail'}
                <div class="status fail"><b>✕</b> {c.error}</div>
              {/if}
              <div class="actions">
                <button aria-label="Check the {l.title} connection" class="k-outline btn" onclick={() => check(s)} disabled={c?.status === 'testing'}>
                  {c?.status === 'testing' ? '◌ Testing…' : 'Check connection'}
                </button>
              </div>
            {:else}
              <p class="unset">
                Not connected. Save a setup above and pick it under <b>Uses</b>, or set <code>{s.setup_hint}</code>{l.key === 'chat' ? ' and ' : ''}{#if l.key === 'chat'}<code>KYMA_LLM_CHAT_MODEL</code>{/if}
                in <code>.env</code>, then restart Kyma.
              </p>
            {/if}
            <details>
              <summary aria-label="Variables for the {l.title} lane">Variables for this lane</summary>
              <ul class="vars">
                {#each ENV(l.key) as v}<li><code>{v}</code></li>{/each}
              </ul>
            </details>
          </div>
        {/each}
        <details class="card presets">
          <summary aria-label="Provider presets">Provider presets</summary>
          <p class="lead">Set <code>KYMA_LLM_CHAT_PROVIDER</code> to one of these and Kyma fills in the address.</p>
          <ul>
            {#each status.catalog as p (p.id)}
              <li><code>{p.id}</code> {p.label}{#if p.base_url} · <span class="mono">{p.base_url}</span>{/if}{#if p.needs_key} · needs a key{/if}{#if p.auth === 'raw'} · raw auth{/if}</li>
              {#if p.id === 'opencode-go'}
                <li class="lead">
                  The key comes from an <b>OpenCode Go</b> subscription, and prompts transit opencode.ai's relay
                  rather than a direct model host (data-retention caveat). It sends the key without the
                  <code>Bearer</code> prefix, so set <code>{'KYMA_LLM_<LANE>_AUTH'}</code> to <code>raw</code>
                  or pick Raw on the setup form. It also wants two headers: <code>x-opencode-session</code> -
                  copy the session id your own OpenCode install sends (Kyma stores it as a plain value; if
                  OpenCode rotates it, re-paste it here) - and a browser-like <code>user-agent</code>, because
                  Cloudflare rejects generic library agents (403/1010).
                </li>
              {/if}
              {#if p.required_headers?.length}
                {#each p.required_headers as rh (rh.name)}
                  {#if rh.note}<li class="mono small">· {rh.name}: {rh.note}</li>{/if}
                {/each}
              {/if}
            {/each}
          </ul>
          <p class="lead">
            <code>{'KYMA_LLM_<LANE>_AUTH'}</code> is <code>bearer</code> (default) or <code>raw</code> (the key
            sent verbatim, no scheme prefix). <code>{'KYMA_LLM_<LANE>_HEADERS'}</code> takes newline-separated
            <code>NAME=value</code> lines; preset-required headers are hints only, their values are yours to
            enter. <code>.env</code> is gitignored - header values may be secrets.
          </p>
        </details>
      {:else}
        <p class="lead">◌ Reading the lanes…</p>
      {/if}
    </section>
    {/if}
    {#if vis('play', 'group sessions rolls turns canon context who answers lines in view prompt budget summarize table rules')}
      <section id="play">
        <h2 class="k-label">Play{levelPick === 'app' ? '' : ` · ${worlds.find((w) => w.id === levelPick)?.name ?? 'world'}`}</h2>
        <SettingsList
          level={levelPick === 'app' ? 'app' : 'world'}
          levelId={levelPick === 'app' ? null : levelPick}
          worldName={worlds.find((w) => w.id === levelPick)?.name ?? null}
          groups={['play']}
          sections={['Group sessions', 'Rolls', 'Your turns', 'Canon', 'Context', 'Table rules']}
          query={query}
        />
      </section>
    {/if}
    {#if vis('advanced', 'tester test report bug notes')}
    <section id="tester">
      <h2 class="k-label">Tester tools</h2>
      <div class="card">
        <label class="check-row">
          <input aria-label="Tester tools" type="checkbox" checked={testerOn()} disabled={import.meta.env.DEV} onchange={(e) => setPref('tester', e.currentTarget.checked)} />
          <span>
            <b>Help me test what's new</b>
            <span class="lead">Adds Test what's new to Play, which opens a test table: Kyma beside a test character,
              Odile, walking you through what changed and checking what the engine did after each turn. Also adds
              ⚑ Report to any line you select, which files a bug note with what the engine did on that line.{#if import.meta.env.DEV}
              Always on while Kyma runs from the repo.{/if}</span>
          </span>
        </label>
        {#if testerOn()}
          <label class="custom wide-field">
            <span>Bug notes folder</span>
            <input
              type="text"
              placeholder={notesDefault || 'the app’s own folder'}
              value={prefs.notesDir ?? ''}
              onchange={(e) => setPref('notesDir', e.currentTarget.value.trim() || null)}
              aria-label="Folder for bug notes"
            />
          </label>
          <p class="lead small">Each note is one Markdown file. Point this at a folder Claude can read (for example the
            shared Claude_VM/Kyma_Product/test-notes) and the notes become the bug list.</p>
          <BudgetPanel />
        {/if}
      </div>
    </section>
    {/if}
    {#if vis('content', 'gated adult content overlay')}
    <section id="gated">
      <h2 class="k-label">Gated content</h2>
      <div class="card">
        <p class="lead">
          Packs can add body parts, items and contact kinds in gated families (an adult overlay). They stay out of
          Kyma entirely until you switch them on here. Once on, a scene still has to bring a family in, and only
          characters with a stated age of 18 or over take part. Kyma tracks the bodies; the words come from your own models and packs.
        </p>
        {#if adult?.on}
          <p class="lead"><b>On.</b> You confirmed you are an adult{adult.attested_at ? ` on ${new Date(adult.attested_at).toLocaleDateString()}` : ''}.</p>
          <button aria-label="Switch gated content off" type="button" onclick={() => setAdult(false)}>Switch gated content off</button>
        {:else}
          <label class="check-row">
            <input aria-label="I am an adult" type="checkbox" bind:checked={attest} />
            <span><b>I am an adult</b> <span class="lead">(18 or over, or the age of majority where you live), and I choose to allow gated content on this computer.</span></span>
          </label>
          <button aria-label="Switch gated content on" type="button" disabled={!attest} onclick={() => setAdult(true)}>Switch gated content on</button>
        {/if}
        {#if packs?.held_back.length}
          <p class="small">Held back until this is on: {packs.held_back.join(', ')}</p>
        {/if}
        {#if adultErr}<p class="small" role="alert">{adultErr}</p>{/if}
      </div>
    </section>
    {/if}
    {#if vis('content', 'mods packs bundles cartridge content folder body parts game system')}
    <section id="packs">
      <h2 class="k-label">Mods, packs and bundles</h2>
      <div class="card">
        <ContentScreen onpacks={() => bodyPacksReload().then((p) => (packs = p)).catch(() => {})} />
      </div>
    </section>
    {/if}
    {#if vis('agents', 'linked agents carry edits recompile')}
    <section id="linked-agents">
      <h2 class="k-label">Linked agents</h2>
      <div class="card">
        <p class="lead">
          A character compiled by an outside agent can be edited here; Kyma marks where it differs from its source. When the agent sends a
          new version, your edits either stay in the character's history or are carried over on top. Each character's Reader can choose
          for itself; this is the choice for the rest.
        </p>
        <label class="check-row">
          <input aria-label="Carry my Kyma edits over an agent's new version" type="checkbox" checked={carryDefault} onchange={(e) => setCarryDefault(e.currentTarget.checked)} />
          Carry my edits over when an agent sends a new version
        </label>
      </div>
    </section>
    {/if}
    {#if vis('agents', 'digest folder export chapter')}
    <section id="digests">
      <h2 class="k-label">Session digests</h2>
      <div class="card">
        <p class="lead">
          A digest is a session's record as one file another program can read: the full record, and for each character linked to an
          outside agent, what that character saw. Pick a folder, and say whether chapter ends may write on their own; an agent can watch the
          folder. Kyma never sends them anywhere. With gated content on, digests are written only when you export one yourself and say yes.
          Any session's menu can also export one.
        </p>
        <p class="mono small">{digestFolder || 'Off: no folder picked.'}</p>
        <label class="check-row">
          <input aria-label="Write digests on their own when a chapter ends"
            type="checkbox"
            checked={digestAutoWrite}
            onchange={(e) => setDigestAutoWrite(e.currentTarget.checked)}
          />
          <span>
            <b>Write them on their own</b>
            <span class="lead">When a chapter ends, its digests go to the folder without asking first.
              Off, they come only when you export one yourself and say yes.</span>
          </span>
        </label>
        <div class="actions">
          <button aria-label="Choose a digest folder" type="button" class="k-outline btn" onclick={() => chooseDigestFolder()}>Choose a folder…</button>
          {#if digestFolder}
            <button aria-label="Stop writing digests" type="button" class="k-outline btn" onclick={() => chooseDigestFolder(true)}>Stop writing digests</button>
          {/if}
        </div>
        {#if digestErr}<p class="small" role="alert">{digestErr}</p>{/if}
      </div>
    </section>
    {/if}
    {#if vis('account', 'seams account identity key fingerprint node deposit register backup lineage consent')}
    <section id="account">
      <h2 class="k-label">Account</h2>
      <div class="card">
        <SeamsAccount />
      </div>
    </section>
    <section id="seams-node">
      <h2 class="k-label">Node</h2>
      <div class="card">
        <SettingsList level="app" groups={['account']} sections={['Node']} query={query} />
      </div>
    </section>
    {/if}
    {#if vis('advanced', 'create drafts front page suggest')}
    <section id="create">
      <h2 class="k-label">Create</h2>
      <div class="card">
        <label class="check-row">
          <input aria-label="Suggest my drafts on the front page"
            type="checkbox"
            checked={prefs.suggestDrafts}
            onchange={(e) => setPref('suggestDrafts', e.currentTarget.checked)}
          />
          <span>
            <b>Suggest my drafts on the front page</b>
            <span class="lead">When what you type matches a draft, Create lists it under the results. Off, drafts
              only show in the Drafts panel.</span>
          </span>
        </label>
      </div>
    </section>
    {/if}
    {#if vis('advanced', 'advanced reply budget tokens')}
    <section id="advanced">
      <button aria-label="Advanced" class="adv-toggle" aria-expanded={prefs.advanced} onclick={() => setPref('advanced', !prefs.advanced)}>
        <h2 class="k-label">Advanced {prefs.advanced ? '▾' : '▸'}</h2>
      </button>
      {#if prefs.advanced}
        <div class="card adv">
          <div class="row-head">
            <b>Reply budget</b>
            <span class="mono small">
              {prefs.maxTokens ? `${prefs.maxTokens} tokens, set here` : `${envBudget ?? 16384} tokens, from ${envBudget ? '.env or the default' : 'the default'}`}
            </span>
          </div>
          <p class="lead">
            The most a single reply may use. Thinking models spend part of it before they write, so a low budget cuts
            replies off mid-sentence. Higher budgets allow longer replies but can take longer to come back. This
            overrides <code>KYMA_LLM_CHAT_MAX_TOKENS</code> and applies from the next reply.
          </p>
          <div class="k-seg budgets" role="radiogroup" aria-label="Reply budget">
            <button aria-label="Reply budget: default" type="button" role="radio" aria-checked={prefs.maxTokens === null} onclick={() => setBudget(null)}>
              Default
            </button>
            {#each BUDGETS as n (n)}
              <button aria-label="Reply budget: {n >= 1024 ? `${n / 1024}k` : n}" type="button" role="radio" aria-checked={prefs.maxTokens === n} onclick={() => setBudget(n)}>
                {n >= 1024 ? `${n / 1024}k` : n}
              </button>
            {/each}
          </div>
          <label class="custom">
            <span>Or exactly</span>
            <input
              type="number"
              min="128"
              max="32768"
              step="128"
              placeholder="e.g. 6000"
              bind:value={custom}
              onchange={setCustom}
              aria-label="Custom reply budget in tokens"
            />
            <span class="small">tokens (128 to 32,768)</span>
          </label>
          <p class="note-line">
            "Ask the model for" in <b class="aa">Aa</b> shapes how long replies are meant to be; this only sets how far
            one may run before it is cut off.
          </p>
          <SettingsList level="app" groups={['advanced']} sections={['Speed']} query={query} />
        </div>
      {/if}
    </section>
    {/if}
  </div>
</main>

<style>
  .finder { display: flex; flex-direction: column; gap: 10px; }
  .tabs { display: flex; flex-wrap: wrap; gap: 6px; }
  .tab { padding: 4px 10px; border: 1px solid currentColor; border-radius: 999px; background: none; cursor: pointer; font-size: 13px; color: inherit; }
  .tab[aria-pressed='true'] { background: var(--ink); color: var(--bg, #fff); }
  .lvl { display: flex; gap: 8px; align-items: center; font-size: 13.5px; }
  .pick { cursor: pointer; }
  .page {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 28px 24px 60px;
  }
  .col {
    max-width: 680px;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    gap: 30px;
  }
  .back {
    align-self: flex-start;
    padding: 7px 14px;
    font-size: 13.5px;
    text-decoration: none;
    color: var(--bg) !important;
    margin-bottom: -14px;
  }
  h1 {
    margin: 0;
    font-family: var(--prose);
    font-weight: 400;
    font-size: 32px;
  }
  .check-row {
    display: flex;
    gap: 12px;
    align-items: flex-start;
    cursor: pointer;
  }
  .check-row input {
    margin-top: 3px;
    width: 16px;
    height: 16px;
    accent-color: var(--pc);
  }
  .check-row span {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  h2 {
    margin: 0;
  }
  .lead {
    margin: 0;
    color: var(--ink2);
    font-size: 14px;
    line-height: 1.5;
  }
  .aa {
    font-family: var(--prose);
  }
  .card {
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    padding: 16px 18px;
  }
  .reading {
    max-width: 360px;
  }
  .config-file {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13.5px;
    line-height: 1.5;
    color: var(--ink2);
    overflow-wrap: anywhere;
  }
  .config-title {
    color: var(--ink);
  }
  .config-file .found {
    color: var(--hp);
    font-weight: 600;
  }
  .config-file .missing {
    color: var(--hostile);
  }
  .setups {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .setups-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  .setups-head h3 {
    margin: 0;
  }
  .setup {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .setup-head {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .setup-name {
    font-size: 16px;
  }
  .pill {
    font-size: 12px;
    color: var(--ink2);
    border: 1px solid var(--edge);
    border-radius: var(--r-chip);
    padding: 1px 9px;
  }
  .hide.armed {
    color: var(--hostile);
    border-color: var(--hostile);
    font-weight: 700;
  }
  .uses {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    font-size: 13px;
    color: var(--ink2);
  }
  .uses label {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  /* Drawn by us, not the platform: WebKitGTK paints native selects in the
     system theme's colours, which washed the text out on Paper. */
  .uses select {
    appearance: none;
    -webkit-appearance: none;
    height: 34px;
    min-width: 200px;
    padding: 0 30px 0 10px;
    border-radius: 8px;
    border: 1.5px solid var(--edge);
    background-color: var(--raise);
    background-image: linear-gradient(45deg, transparent 50%, var(--ink2) 50%),
      linear-gradient(135deg, var(--ink2) 50%, transparent 50%);
    background-position: calc(100% - 16px) 55%, calc(100% - 11px) 55%;
    background-size: 5px 5px;
    background-repeat: no-repeat;
    color: var(--ink);
    font: 13px var(--ui);
  }
  .source b {
    color: var(--ink);
  }
  .lane {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .lane-head {
    display: flex;
    align-items: baseline;
    gap: 10px;
    flex-wrap: wrap;
  }
  .diamond {
    width: 9px;
    height: 9px;
    border: 2px solid var(--kyma);
    transform: rotate(45deg);
    align-self: center;
  }
  .diamond.off {
    border-color: var(--hostile);
    border-style: dashed;
  }
  .lane-title {
    font-size: 16px;
  }
  .lane-blurb {
    color: var(--muted);
    font-size: 13px;
  }
  dl {
    margin: 0;
    display: grid;
    grid-template-columns: 90px 1fr;
    gap: 6px 12px;
    font-size: 13.5px;
  }
  dt {
    color: var(--muted);
    font-weight: 700;
    font-size: 13px;
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .mono {
    font-family: var(--mono);
    font-size: 12.5px;
  }
  .small {
    font-size: 11px;
    color: var(--muted);
  }
  .status {
    border-radius: 10px;
    padding: 10px 12px;
    font-size: 13.5px;
    line-height: 1.45;
    overflow-wrap: anywhere;
  }
  .status.ok {
    border: 2px solid var(--hp);
  }
  .status.fail {
    border: 2px dashed var(--hostile);
  }
  .actions {
    display: flex;
    gap: 8px;
  }
  .btn {
    font-size: 13px;
    padding: 6px 14px !important;
  }
  .btn:disabled {
    opacity: 0.6;
    cursor: default;
  }
  .unset {
    margin: 0;
    font-size: 13.5px;
    color: var(--ink2);
    line-height: 1.5;
  }
  code {
    font-family: var(--mono);
    font-size: 12px;
  }
  details summary {
    cursor: pointer;
    font-size: 13px;
    color: var(--ink2);
  }
  .vars,
  .presets ul {
    margin: 8px 0 0;
    padding-left: 18px;
    font-size: 13px;
    line-height: 1.7;
  }
  .adv-toggle {
    align-self: flex-start;
  }
  .adv-toggle:hover h2 {
    color: var(--ink);
  }
  .adv {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .row-head {
    display: flex;
    gap: 12px;
    align-items: baseline;
    flex-wrap: wrap;
  }
  .row-head b {
    font-size: 15px;
  }
  .budgets {
    max-width: 440px;
  }
  .custom {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--ink2);
  }
  .custom input {
    width: 110px;
    height: 34px;
    padding: 0 10px;
    border-radius: 8px;
    border: 1.5px solid var(--edge);
    background: var(--raise);
    color: var(--ink);
    font: 13px var(--mono);
  }
  .note-line {
    margin: 0;
    font-size: 12.5px;
    color: var(--muted);
  }
  .presets .lead {
    margin-top: 8px;
  }
  .wide-field input {
    flex: 1;
    min-width: 0;
  }
</style>
