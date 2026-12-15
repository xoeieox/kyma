<script lang="ts">
  import SeamsLine from './SeamsLine.svelte';
  import ShareButton from './ShareButton.svelte';
  // Settings > Content: mods, packs and bundles on one screen (slice 2). A mod is
  // rules and their switches, compiled in. A pack is content (and saved settings)
  // for a mod, loaded from a folder. A bundle is mods, packs and settings shipped
  // together, and behaves like a cartridge: run it in a world or a session, switch
  // its parts off, swap or add packs, and "Save as bundle" makes a new one branched
  // from the old. What is broken is shown with its reason and never blocks.
  import { onMount } from 'svelte';
  import { bodyPacksReload, packsSetOn, settingsPacksGet, settingsPacksSet, type PacksFolder } from '$lib/kyma/body';
  import {
    bundleApply,
    bundleAssets,
    bundleEdit,
    bundleExport,
    bundleImport,
    bundleRemove,
    bundleSaveAs,
    contentGet,
    type AppliedRow,
    type BundleRow,
    type ContentView,
    type Health,
    type PartOp
  } from '$lib/kyma/bundles';
  import { listSessions, type SessionSummary } from '$lib/kyma/chat';
  import { listWorlds } from '$lib/kyma/worlds/api';
  import ImagesPanel from './ImagesPanel.svelte';

  interface Props {
    /** Called after anything that changes which packs are loaded. */
    onpacks?: () => void;
  }
  let { onpacks }: Props = $props();

  type Tab = 'mods' | 'packs' | 'bundles' | 'plugins';
  const TABS: { id: Tab; label: string; line: string }[] = [
    { id: 'mods', label: 'Mods', line: 'Rules and their switches, built into Kyma. A mod changes what is true or allowed: combat, bodies, dice, psychology.' },
    { id: 'packs', label: 'Packs', line: 'Content for a mod, with its saved settings, loaded from your packs folder: a game system, body parts, items.' },
    { id: 'bundles', label: 'Bundles', line: 'Mods, packs and settings shipped together, like a cartridge. Run one in a world or a session, change its parts, and save your version as a new bundle.' },
    { id: 'plugins', label: 'Plugins', line: 'Programs that sit outside Kyma: they read what it recorded and hand things back only as input, through the same gate as you. Images makes portraits.' }
  ];
  let tab = $state<Tab>('bundles');
  let view = $state<ContentView | null>(null);
  let folder = $state<PacksFolder | null>(null);
  let err = $state('');
  let note = $state('');
  let worlds = $state<{ id: string; name: string }[]>([]);
  let sessions = $state<SessionSummary[]>([]);
  // The target a bundle is run in, per bundle row.
  let target = $state<Record<string, string>>({});
  let saveName = $state<Record<string, string>>({});
  let addPack = $state<Record<string, string>>({});

  async function load() {
    try {
      view = await contentGet();
      folder = await settingsPacksGet();
      worlds = (await listWorlds()).map((w) => ({ id: w.id, name: w.name }));
      sessions = await listSessions();
    } catch (e) {
      err = String(e);
    }
  }
  onMount(load);

  async function run<T>(f: () => Promise<T>, done?: (r: T) => void) {
    err = '';
    note = '';
    try {
      const r = await f();
      done?.(r);
      await load();
      onpacks?.();
    } catch (e) {
      err = String(e);
    }
  }

  async function choosePacks(reset = false) {
    await run(async () => {
      let dir: string | null = null;
      if (!reset) {
        const { open } = await import('@tauri-apps/plugin-dialog');
        const picked = await open({ directory: true, multiple: false, defaultPath: folder?.dir });
        if (typeof picked !== 'string') return;
        dir = picked;
      }
      await settingsPacksSet(dir);
    });
  }
  async function showPacks() {
    if (!folder) return;
    try {
      const { revealItemInDir } = await import('@tauri-apps/plugin-opener');
      await revealItemInDir(folder.dir);
    } catch (e) {
      err = String(e);
    }
  }

  const bad = (h: Health) => h.problems.filter((p) => p.kind !== 'note' && p.kind !== 'off');
  function split(v: string): ['session' | 'world', string] {
    const [k, ...rest] = v.split(':');
    return [k as 'session' | 'world', rest.join(':')];
  }

  function use(b: BundleRow) {
    const v = target[b.place];
    if (!v) {
      err = 'Pick a world or a session to run it in.';
      return;
    }
    const [kind, id] = split(v);
    run(
      () => bundleApply(kind, id, b.place),
      (a) => {
        note = a.line + (a.health.needs_on.length ? `. Switch on ${a.health.needs_on.join(', ')} under Packs for it to work fully.` : '');
      }
    );
  }
  async function exportBundle(b: BundleRow) {
    await run(async () => {
      const { open } = await import('@tauri-apps/plugin-dialog');
      const dest = await open({ directory: true, multiple: false });
      if (typeof dest !== 'string') return;
      note = `Exported to ${await bundleExport(b.place, dest)}`;
    });
  }
  async function installBundle() {
    await run(async () => {
      const { open } = await import('@tauri-apps/plugin-dialog');
      const src = await open({ directory: true, multiple: false });
      if (typeof src !== 'string') return;
      const m = await bundleImport(src);
      note = `Installed ${m.name} ${m.version}`;
    });
  }
  const edit = (a: AppliedRow, part: 'pack' | 'asset' | 'mod', name: string, op: PartOp, withName?: string) => run(() => bundleEdit(a.id, part, name, op, withName));
  function removeFrom(a: AppliedRow, p: { kind: 'session' | 'world'; id: string }) {
    run(async () => {
      try {
        return await bundleRemove(p.kind, p.id, false);
      } catch (e) {
        if (confirm(`${e}\n\nDiscard the edits and remove it?`)) return bundleRemove(p.kind, p.id, true);
        throw e;
      }
    });
  }
  const pending = (n: string) => (view?.packs.packs ?? []).filter((p) => p.name === n && p.state === 'off').length > 0;
</script>

<div class="content">
  <div class="tabs" role="tablist" aria-label="Mods, packs and bundles">
    {#each TABS as t (t.id)}
      <button type="button" role="tab" id={`tab-${t.id}`} class="tab" aria-selected={tab === t.id} aria-controls={`panel-${t.id}`} aria-label={t.label} onclick={() => (tab = t.id)}>{t.label}</button>
    {/each}
  </div>
  <p class="lead">{TABS.find((t) => t.id === tab)?.line}</p>
  {#if err}<p class="small warn" role="alert">{err}</p>{/if}
  {#if note}<p class="small" role="status">{note}</p>{/if}

  {#if tab === 'plugins'}
    <div id="panel-plugins" role="tabpanel" aria-labelledby="tab-plugins"><ImagesPanel /></div>
  {:else if view}
    {#if tab === 'mods'}
      <div id="panel-mods" role="tabpanel" aria-labelledby="tab-mods">
      <ul class="rows">
        {#each view.mods as m (m.id)}
          <li>
            <b>{m.id}</b>
            <span class="lead">{m.about}</span>
            <span class="small">
              Rules: {m.rules.length ? m.rules.join(', ') : 'none'} · needs: {m.needs.length ? m.needs.join(', ') : 'nothing'} · packs for it: {m.packs.length ? m.packs.join(', ') : 'none'} · used by: {m.bundles.length ? m.bundles.join(', ') : 'no bundle'}
            </span>
          </li>
        {/each}
      </ul>
      <p class="small">Mods are part of the app, so they are listed here and not switched off one by one. Bundles say which ones they need.</p>
      </div>
    {:else if tab === 'packs'}
      <div id="panel-packs" role="tabpanel" aria-labelledby="tab-packs">
        {#if folder}<p class="mono small">{folder.dir}{folder.chosen ? '' : " (Kyma's own folder)"}</p>{/if}
        <div class="actions">
          <button type="button" class="btn" aria-label="Choose a packs folder" onclick={() => choosePacks()}>Choose a folder…</button>
          <button type="button" class="btn" aria-label="Show the packs folder" disabled={!folder} onclick={showPacks}>Show the folder</button>
          {#if folder?.chosen}<button type="button" class="btn" aria-label="Use Kyma's own packs folder" onclick={() => choosePacks(true)}>Use Kyma's own folder</button>{/if}
          <button type="button" class="btn" aria-label="Read the packs again" onclick={() => run(bodyPacksReload)}>Read the packs again</button>
        </div>
        <ul class="rows">
          {#each view.packs.packs as p (p.name + p.place)}
            <li>
              <label class="check">
                <input type="checkbox" checked={p.state !== 'off'} disabled={p.required} aria-label={`Use the ${p.name} pack`} onchange={(e) => run(() => packsSetOn(p.name, e.currentTarget.checked))} />
                <span>
                  <b>{p.name}{p.version ? ` ${p.version}` : ''}</b>
                  <span class="lead">
                    {p.for_mod ? `for ${p.for_mod}` : 'data'}{p.extends ? ` · extends ${p.extends}` : ''}{p.needs.length ? ` · needs ${p.needs.join(', ')}` : ''} · {p.builtin ? 'comes with Kyma' : p.place} · {p.required ? 'always on' : p.state}
                  </span>
                  {#if p.provenance}<span class="small">From: {p.provenance}</span>{/if}
                  {#if p.why && p.state !== 'loaded'}<span class="small" class:warn={p.state === 'problem'}>{p.state === 'problem' ? 'Problem: ' : ''}{p.why}</span>{/if}
                </span>
              </label>
            </li>
          {/each}
        </ul>
        <p class="small">
          Loaded: {view.packs.loaded.length ? view.packs.loaded.join(', ') : 'none'}{view.packs.held_back.length ? ` · held back (gated content is off): ${view.packs.held_back.length}` : ''}{view.packs.errors.length ? ` · problems: ${view.packs.errors.join('; ')}` : ''}{view.packs.warnings?.length ? ` · notes: ${view.packs.warnings.join('; ')}` : ''}
        </p>
      </div>
    {:else}
      <div id="panel-bundles" role="tabpanel" aria-labelledby="tab-bundles">
        <h3>Running now</h3>
        {#if view.applied.length === 0}
          <p class="small">No bundle runs in any world or session yet. Choose one below.</p>
        {/if}
        {#each view.applied as a (a.id)}
          <div class="cart">
            <p>
              <b>{a.manifest.name}</b> {a.manifest.version}
              {#if a.changed}<span class="chip">edited</span>{/if}
              {#if a.lineage !== `${a.manifest.name} ${a.manifest.version}`}<span class="small">{a.lineage}</span>{/if}
            </p>
            <SeamsLine kind="bundle" id={`copy:${a.id}`} />
            <ShareButton kind="bundle" id={`copy:${a.id}`} />
            <p class="small">
              Runs in:
              {#each a.placed as p (p.kind + p.id)}
                <span class="chip">{p.kind} {p.name} <button type="button" class="lk" aria-label={`Take ${a.manifest.name} off ${p.name}`} onclick={() => removeFrom(a, p)}>remove</button></span>
              {:else}
                nowhere
              {/each}
            </p>
            <p class="small">Mods it needs: {a.manifest.mods.join(', ') || 'none'}</p>
            <ul class="parts">
              {#each a.manifest.packs as p (p.name)}
                <li>
                  <label class="check">
                    <input type="checkbox" checked={!p.off} aria-label={`Use ${p.name} in this bundle`} onchange={(e) => edit(a, 'pack', p.name, e.currentTarget.checked ? 'on' : 'off')} />
                    <span>pack <b>{p.name}</b>{p.version ? ` ${p.version}` : ''}{pending(p.name) ? ' (switched off in this app)' : ''}</span>
                  </label>
                  <button type="button" class="lk" aria-label={`Swap ${p.name} for another pack`} onclick={() => {
                    const n = prompt(`Swap ${p.name} for which pack?`);
                    if (n) edit(a, 'pack', p.name, 'swap', n);
                  }}>swap</button>
                  <button type="button" class="lk" aria-label={`Remove ${p.name} from this bundle`} onclick={() => edit(a, 'pack', p.name, 'remove')}>remove</button>
                </li>
              {/each}
              {#each a.manifest.assets ?? [] as s (s.kind + s.file + s.name)}
                <li>
                  <label class="check">
                    <input type="checkbox" checked={!s.off} aria-label={`Use ${s.name || s.file} in this bundle`} onchange={(e) => edit(a, 'asset', s.file || s.name, e.currentTarget.checked ? 'on' : 'off')} />
                    <span>{s.kind} <b>{s.name || s.file}</b></span>
                  </label>
                  <button type="button" class="lk" aria-label={`Remove ${s.name || s.file} from this bundle`} onclick={() => edit(a, 'asset', s.file || s.name, 'remove')}>remove</button>
                </li>
              {/each}
              {#each Object.entries(a.manifest.settings) as [k, v] (k)}
                <li><span class="small">setting <b>{k}</b>: {v}</span></li>
              {/each}
            </ul>
            <div class="actions">
              <input type="text" placeholder="Add a pack by name" aria-label={`Add a pack to ${a.manifest.name}`} bind:value={addPack[a.id]} />
              <button type="button" class="btn" aria-label={`Add the pack to ${a.manifest.name}`} disabled={!addPack[a.id]} onclick={() => edit(a, 'pack', addPack[a.id], 'add').then(() => (addPack[a.id] = ''))}>Add</button>
            </div>
            {#if bad(a.health).length}
              <ul class="broken" aria-label="What is broken in this bundle">
                {#each bad(a.health) as p (p.part)}<li><b>{p.part}</b>: {p.why}</li>{/each}
              </ul>
              <p class="small">It still runs. Fix a part here or install what is missing; nothing is blocked.</p>
            {/if}
            {#if a.health.needs_on.length}
              <p class="small">
                Off in this app: {a.health.needs_on.join(', ')}.
                <button type="button" class="lk" aria-label={`Switch on the packs ${a.manifest.name} uses`} onclick={() => run(async () => { for (const n of a.health.needs_on) await packsSetOn(n, true); })}>Switch them on</button>
              </p>
            {/if}
            <div class="actions">
              <input type="text" placeholder={`Name for ${a.changed ? 'your version' : 'a new bundle'}`} aria-label={`Name for the bundle saved from ${a.manifest.name}`} bind:value={saveName[a.id]} />
              <button type="button" class="btn" aria-label={`Save ${a.manifest.name} as a new bundle`} disabled={!saveName[a.id]} onclick={() => run(() => bundleSaveAs(a.id, saveName[a.id]), (s) => (note = `Saved ${s.lineage} in ${s.folder}`))}>Save as bundle</button>
              {#if a.manifest.assets?.length}
                <button type="button" class="btn" aria-label={`Bring the starter characters and world of ${a.manifest.name} into the library`} onclick={() => run(() => bundleAssets(a.id), (d) => (note = `Brought in ${[...d.characters, ...d.worlds].join(', ') || 'nothing'}${d.problems.length ? `; problems: ${d.problems.join('; ')}` : ''}`))}>Bring in its characters and world</button>
              {/if}
            </div>
          </div>
        {/each}

        <h3>Installed</h3>
        <div class="actions">
          <button type="button" class="btn" aria-label="Install a bundle folder" onclick={installBundle}>Install a bundle folder…</button>
        </div>
        {#each view.bundles as b (b.place)}
          <div class="cart">
            <p>
              <b>{b.name}</b> {b.version}
              <span class="small">{b.builtin ? 'comes with Kyma' : b.place}{b.parent ? ` · a branch of ${b.parent.name} ${b.parent.version}` : ''}</span>
            </p>
            {#if b.description}<p class="lead">{b.description}</p>{/if}
            <SeamsLine kind="bundle" id={`${b.name}@${b.version}`} />
            <ShareButton kind="bundle" id={`${b.name}@${b.version}`} />
            <p class="small">
              Mods: {b.mods.join(', ') || 'none'} · packs: {b.packs.map((p) => p.name).join(', ') || 'none'} · settings: {Object.keys(b.settings).length}{b.assets?.length ? ` · starter: ${b.assets.map((s) => s.name || s.file).join(', ')}` : ''}
            </p>
            {#if bad(b.health).length}
              <ul class="broken" aria-label={`What is broken in ${b.name}`}>
                {#each bad(b.health) as p (p.part)}<li><b>{p.part}</b>: {p.why}</li>{/each}
              </ul>
            {/if}
            <div class="actions">
              <select aria-label={`Where to run ${b.name}`} bind:value={target[b.place]}>
                <option value="">Run it in…</option>
                <optgroup label="A world">
                  {#each worlds as w (w.id)}<option value={`world:${w.id}`}>{w.name}</option>{/each}
                </optgroup>
                <optgroup label="A session">
                  {#each sessions as s (s.id)}<option value={`session:${s.id}`}>{s.title}</option>{/each}
                </optgroup>
              </select>
              <button type="button" class="btn" aria-label={`Run ${b.name}`} onclick={() => use(b)}>Run</button>
              <button type="button" class="btn" aria-label={`Export ${b.name} as a folder`} onclick={() => exportBundle(b)}>Export…</button>
            </div>
          </div>
        {/each}
        {#if view.broken.length}
          <h3>Could not be read</h3>
          <ul class="broken" aria-label="Bundle folders that could not be read">
            {#each view.broken as b (b.place)}<li><b>{b.place}</b>: {b.why}</li>{/each}
          </ul>
        {/if}
      </div>
    {/if}
  {:else if !err}
    <p class="small">Reading…</p>
  {/if}
</div>

<style>
  .content { display: flex; flex-direction: column; gap: 10px; }
  .tabs { display: flex; gap: 6px; }
  .tab { padding: 4px 12px; border: 1px solid currentColor; border-radius: 999px; background: none; cursor: pointer; font-size: 13.5px; color: inherit; }
  .tab[aria-selected='true'] { background: var(--ink); color: var(--bg, #fff); }
  .lead { margin: 0; color: var(--ink2, #666); font-size: 14px; line-height: 1.5; }
  .small { font-size: 13px; overflow-wrap: anywhere; }
  .mono { font-family: var(--mono, monospace); }
  .warn { color: var(--hostile); }
  h3 { margin: 12px 0 2px; font-size: 14px; }
  .rows, .parts { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 10px; }
  .rows li { display: flex; flex-direction: column; gap: 2px; }
  .parts li { display: flex; gap: 10px; align-items: baseline; }
  .check { display: flex; gap: 10px; align-items: flex-start; cursor: pointer; }
  .check > span { display: flex; flex-direction: column; gap: 3px; }
  .check input { margin-top: 3px; width: 16px; height: 16px; accent-color: var(--pc); }
  .cart { border: 1px solid var(--line, #ccc); border-radius: 8px; padding: 10px 12px; display: flex; flex-direction: column; gap: 6px; margin-bottom: 8px; }
  .cart p { margin: 0; }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
  .btn { padding: 5px 12px; border: 1px solid currentColor; border-radius: 6px; background: none; cursor: pointer; color: inherit; font-size: 13px; }
  .btn:disabled { opacity: 0.5; cursor: default; }
  .chip { display: inline-block; padding: 1px 8px; border: 1px solid var(--line, #ccc); border-radius: 999px; font-size: 12px; margin-right: 4px; }
  .lk { background: none; border: none; padding: 0; font-size: 12px; text-decoration: underline; cursor: pointer; color: inherit; }
  .broken { margin: 0; padding-left: 18px; font-size: 13px; color: var(--hostile); }
  input[type='text'], select { max-width: 240px; }
</style>
