<script lang="ts">
  // Settings → Account (slice 7): this install's Seams identity and its link to a node on this
  // machine. A key is minted here, on this device; the private half stays in Kyma's data folder
  // and is never sent. The node's answers are shown as they came, refusal codes included.
  import { onMount } from 'svelte';
  import {
    seamsStatus, seamsMint, seamsRename, seamsRegister, seamsBackup, seamsImport, seamsLog, seamsRaw, seamsCheckUse, seamsRecheck,
    words, type Status, type Log, type Use, type Rechecked
  } from '$lib/kyma/seams';

  let st = $state<Status | null>(null);
  let log = $state<Log | null>(null);
  let err = $state('');
  let note = $state('');
  let busy = $state(false);
  let name = $state('');
  let rename = $state('');
  let raw = $state<{ id: number; sent: string; got: string } | null>(null);
  let work = $state('');
  let cap = $state('view');
  let asked = $state<Use | null>(null);
  let rechecked = $state<Rechecked | null>(null);
  let confirmReplace = $state(false);

  async function load() {
    try {
      st = await seamsStatus();
      log = await seamsLog();
      rename = st.identity?.display_name ?? '';
    } catch (e) {
      err = words(e);
    }
  }
  onMount(load);

  async function run(f: () => Promise<unknown>, done = '') {
    busy = true;
    err = '';
    note = '';
    try {
      await f();
      note = done;
    } catch (e) {
      err = words(e);
    } finally {
      busy = false;
      await load();
    }
  }
  const mint = () => run(() => seamsMint(name), 'Your key is made. It lives in Kyma’s data folder on this device.');
  const doRename = () => run(() => seamsRename(rename), 'Name changed here. Register again so the node hears it.');
  const register = () =>
    run(async () => {
      const o = await seamsRegister();
      note = o.status === 'deposited' ? `The node registered your key${o.creator_verified ? ' and verified it' : ''} (${o.receipt ?? ''}).` : `The node answered ${o.http} ${o.code}: ${o.words}`;
    });
  async function backup() {
    await run(async () => {
      const { save } = await import('@tauri-apps/plugin-dialog');
      const p = await save({ defaultPath: 'kyma-seams-identity.json' });
      if (typeof p !== 'string') return;
      const at = await seamsBackup(p);
      note = `Saved ${at}. Anyone who holds this file can sign as you.`;
    });
  }
  async function importKey() {
    await run(async () => {
      const { open } = await import('@tauri-apps/plugin-dialog');
      const p = await open({ multiple: false, directory: false });
      if (typeof p !== 'string') return;
      const who = await seamsImport(p, confirmReplace);
      confirmReplace = false;
      note = `Brought in ${who.display_name} (${who.fingerprint}).`;
    });
  }
  async function showRaw(id: number) {
    if (raw?.id === id) {
      raw = null;
      return;
    }
    const [sent, got] = await seamsRaw(id);
    raw = { id, sent, got };
  }
  const ask = () =>
    run(async () => {
      asked = await seamsCheckUse(work.trim(), 'asked from Settings', cap);
    });
  const check = () =>
    run(async () => {
      rechecked = await seamsRecheck();
    });
  const when = (s: string) => s.replace('T', ' ').replace('Z', '').slice(0, 16);
</script>

<div class="acct">
  {#if !st}
    <p class="lead">{err || 'Reading your account…'}</p>
  {:else if !st.identity}
    <p class="lead">
      Seams is where work you choose to keep is deposited with your name on it. To deposit anything Kyma needs a key to sign with. It is made
      here, on this device, and the private half never leaves Kyma’s data folder. One install has one identity; a second install is a second one.
      Nothing is sent until you ask.
    </p>
    <label class="row">
      <span>Display name</span>
      <input aria-label="Display name for your Seams identity" type="text" bind:value={name} maxlength="40" placeholder="How your work is credited" />
    </label>
    <div class="actions">
      <button aria-label="Create my Seams identity" type="button" class="k-primary btn" disabled={busy || !name.trim()} onclick={mint}>Create my identity</button>
      <button aria-label="Bring in a saved identity" type="button" class="k-outline btn" disabled={busy} onclick={importKey}>Bring in a saved identity…</button>
    </div>
  {:else}
    <dl class="who">
      <dt>Name</dt>
      <dd>
        <input aria-label="Display name" type="text" bind:value={rename} maxlength="40" />
        <button aria-label="Save the display name" type="button" class="k-outline btn" disabled={busy || rename.trim() === st.identity.display_name} onclick={doRename}>Change</button>
      </dd>
      <dt>Fingerprint</dt>
      <dd><code data-testid="fingerprint">{st.identity.fingerprint}</code> <span class="small">first 8 characters of your public key</span></dd>
      <dt>Public key</dt>
      <dd><code class="wrapkey">{st.identity.node_key}</code></dd>
      <dt>Private key</dt>
      <dd><span class="small">stays on this device in <code>{st.identity.key_file}</code> (readable by you only). It is never sent.</span></dd>
    </dl>

    <div class="actions">
      <button aria-label="Register my key with the node" type="button" class="k-primary btn" disabled={busy} onclick={register}>
        {st.registered?.status === 'deposited' ? 'Register again' : 'Register with the node'}
      </button>
      <button aria-label="Save a backup of my identity" type="button" class="k-outline btn" disabled={busy} onclick={backup}>Back up my key…</button>
      <button aria-label="Bring in a saved identity" type="button" class="k-outline btn" disabled={busy} onclick={importKey}>Bring in a saved identity…</button>
    </div>
    <label class="check-row">
      <input aria-label="Replace this identity when bringing one in" type="checkbox" bind:checked={confirmReplace} />
      <span class="small">Let “bring in” replace this identity. The one here is kept in a <code>retired</code> folder, never deleted.</span>
    </label>
    <p class="warn small">
      A backup file is your key. Anyone who holds it can sign as you, and nobody can take that back. Keep it somewhere private. If you lose the key and
      have no backup, what you deposited stays under a name you can no longer sign as.
    </p>

    {#if st.registered}
      <p class="state {st.registered.status}">
        {#if st.registered.status === 'deposited'}
          Registered{st.registered.creator_verified ? ' and verified' : ' (not verified)'} on {when(st.registered.at)}, receipt <code>{st.registered.receipt}</code>.
        {:else}
          Last try {when(st.registered.at)}: {st.registered.code} — {st.registered.words}
        {/if}
      </p>
    {:else}
      <p class="state">Not registered with this node yet. A key that has not registered still signs, but the node will not call it verified.</p>
    {/if}
  {/if}

  {#if st}
    <h3 class="k-label">The node</h3>
    <p class="small">Address <code>{st.node_url}</code> (change it under Node, below). Loopback only: Kyma does not talk to a public node.</p>
    {#if st.hello}
      {#if st.hello.test_fork}
        <p class="warn small" data-test-fork><b>{st.hello.test_fork}.</b> This is a VM-only test copy of the node that accepts the kinds the real one refuses. Nothing it says is a Seams answer.</p>
      {/if}
      <ul class="plain">
        <li>{st.hello.node} speaks <code>{st.hello.wire}</code>; Kyma is built for <code>{st.wire_pin}</code>.</li>
        <li class:warn={st.hello.compat.state === 'refused'}>
          {#if st.hello.compat.state === 'match'}This is the wire the paper contract names.{:else}{st.hello.compat.note}{/if}
        </li>
        <li>It accepts {st.hello.kinds.map((k) => k).join(', ')} and nothing else; its text limit is {st.hello.max_text} characters. A character, bundle, world or pack is still tried with its own kind and the answer kept. Sharing and taking live under <a href="/community" aria-label="Open Community">Community</a>.</li>
      </ul>
    {:else if st.problem}
      <p class="state refused">{st.problem.words}</p>
    {/if}

    <h3 class="k-label">Asking before use</h3>
    <p class="small">
      Before Kyma uses someone else’s work beyond playing it, it asks the node. Today the node’s consent door answers “not built” (501), which Kyma reads as
      <b>undeclared</b>: local play (view) stays allowed, and fork, remix or anything else waits.
    </p>
    <div class="actions">
      <input aria-label="Hash of the work to ask about" type="text" bind:value={work} placeholder="sha256:… of the work" />
      <select aria-label="What you want to do with it" bind:value={cap}>
        {#each ['view', 'context', 'fork', 'remix', 'redistribution', 'training'] as c (c)}<option value={c}>{c}</option>{/each}
      </select>
      <button aria-label="Ask the node" type="button" class="k-outline btn" disabled={busy || !work.trim()} onclick={ask}>Ask</button>
    </div>
    {#if asked}
      <p class="state {asked.allowed ? 'deposited' : 'refused'}" data-testid="asked">
        {asked.capability}: <b>{asked.verdict}</b> ({asked.http} {asked.code}) — {asked.allowed ? 'allowed' : 'not allowed'}.
        {#if asked.words}The node said: {asked.words}{/if}
      </p>
    {/if}

    <h3 class="k-label">Check the node’s signatures</h3>
    <div class="actions">
      <button aria-label="Verify every exported signature here" type="button" class="k-outline btn" disabled={busy} onclick={check}>Verify them here</button>
      {#if rechecked}
        <span class="small" data-testid="rechecked">{rechecked.verified_here} of {rechecked.signed} signed entries verify with Kyma’s own check; the node called {rechecked.node_said_verified} of {rechecked.entries} verified{rechecked.failed.length ? `; did not verify: v${rechecked.failed.join(', v')}` : ''}.</span>
      {/if}
    </div>

    {#if log && (log.emits.length || log.uses.length)}
      <h3 class="k-label">What the node answered</h3>
      <table class="t" aria-label="Attempts and the node's answers">
        <thead><tr><th>When</th><th>What</th><th>Sent as</th><th>Answer</th><th></th></tr></thead>
        <tbody>
          {#each log.emits.slice(0, 20) as r (r.id)}
            <tr>
              <td class="mono">{when(r.at)}</td>
              <td>{r.asset_kind} {r.asset_label}</td>
              <td><code>{r.wire_kind}</code></td>
              <td class={r.status}>{r.status === 'deposited' ? `deposited${r.duplicate ? ' (duplicate)' : ''}${r.creator_verified === null ? '' : r.creator_verified ? ', verified' : ', not verified'}` : `${r.code} — ${r.words.slice(0, 90)}`}</td>
              <td><button aria-label="Show the raw exchange for {r.asset_kind} {r.asset_label} at {when(r.at)}" type="button" class="btn" onclick={() => showRaw(r.id)}>raw</button></td>
            </tr>
            {#if raw?.id === r.id}
              <tr class="sub"><td colspan="5"><b>sent (signed)</b><pre>{raw.sent}</pre><b>the node’s answer</b><pre>{raw.got}</pre></td></tr>
            {/if}
          {/each}
          {#each log.uses.slice(0, 5) as u (u.id)}
            <tr>
              <td class="mono">{when(u.at)}</td>
              <td>asked: {u.capability} {u.label || u.work.slice(0, 18)}</td>
              <td><code>check_use</code></td>
              <td>{u.verdict} ({u.http} {u.code})</td>
              <td></td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  {/if}
  {#if note}<p class="small ok" role="status">{note}</p>{/if}
  {#if err}<p class="small warn" role="alert">{err}</p>{/if}
</div>

<style>
  .acct { display: flex; flex-direction: column; gap: 10px; }
  .lead { margin: 0; color: var(--ink2); font-size: 14px; line-height: 1.5; }
  .small { font-size: 12.5px; color: var(--ink2); line-height: 1.45; margin: 0; }
  .warn { color: var(--hostile); }
  .ok { color: var(--kyma); }
  .row { display: flex; flex-direction: column; gap: 4px; font-size: 13px; }
  input[type='text'], select { padding: 6px 8px; border: 1.5px solid var(--edge); border-radius: 8px; background: var(--raise); color: var(--ink); font: inherit; min-width: 0; }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
  .btn { padding: 6px 12px; font-size: 13px; }
  .btn:disabled { opacity: 0.5; cursor: default; }
  .who { display: grid; grid-template-columns: max-content 1fr; gap: 6px 14px; margin: 0; font-size: 13.5px; }
  .who dt { color: var(--muted); }
  .who dd { margin: 0; display: flex; gap: 8px; align-items: center; flex-wrap: wrap; min-width: 0; }
  .wrapkey { word-break: break-all; font-size: 12px; }
  code { font-family: var(--mono, ui-monospace, monospace); font-size: 12.5px; }
  .state { margin: 0; font-size: 13px; padding: 6px 10px; border-left: 3px solid var(--edge); background: var(--raise); }
  .state.deposited { border-color: var(--kyma); }
  .state.refused { border-color: var(--hostile); }
  .plain { margin: 0; padding-left: 18px; font-size: 13px; color: var(--ink2); line-height: 1.5; }
  .check-row { display: flex; gap: 8px; align-items: flex-start; }
  .t { width: 100%; border-collapse: collapse; font-size: 12.5px; }
  .t th, .t td { padding: 4px 6px; text-align: left; border-bottom: 1px solid var(--edge); vertical-align: top; }
  .t th { color: var(--ink2); font-weight: 600; }
  .t td.refused { color: var(--hostile); }
  .t pre { white-space: pre-wrap; word-break: break-all; font-size: 11.5px; margin: 4px 0; max-height: 220px; overflow: auto; }
  .sub td { background: var(--raise); }
  .mono { font-family: var(--mono, ui-monospace, monospace); white-space: nowrap; }
  @media (max-width: 640px) { .t { display: block; overflow-x: auto; } .who { grid-template-columns: 1fr; } }
</style>
