<script lang="ts">
  // Community (slice 8): what other people shared on the Seams node, and what became of what you
  // shared. It reads the node's own record (its export) when it opens and when you press
  // Refresh; nothing is downloaded or installed until you press Take. Looking at a work
  // asks nothing and installs nothing. Taking a copy asks the node first (it is a view, which is
  // free), makes the copy here with the shared work's hash as its base, and, if you leave the
  // box ticked, tells the node you picked it up (a signed note). A refusal or a "not allowed
  // yet" is shown in the node's own words.
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import { communityList, communityDetail, communityTake, words, type Community, type Detail, type Listing, type TakeOut } from '$lib/kyma/seams';

  let c = $state<Community | null>(null);
  let err = $state('');
  let tab = $state<'others' | 'mine'>('others');
  let open = $state<Detail | null>(null);
  let opening = $state('');
  let announce = $state(true);
  let took = $state<TakeOut | null>(null);
  let busy = $state(false);

  async function load() {
    err = '';
    try {
      c = await communityList();
    } catch (e) {
      err = words(e);
      c = null;
    }
  }
  $effect(() => {
    load();
  });

  const others = $derived((c?.works ?? []).filter((w) => !w.mine));
  const mine = $derived((c?.works ?? []).filter((w) => w.mine));
  const shown = $derived(tab === 'others' ? others : mine);
  const short = (h: string) => h.replace('sha256:', '').slice(0, 10);
  const kindWord: Record<string, string> = { character: 'Character', bundle: 'Bundle', world: 'World' };

  async function look(w: Listing) {
    opening = w.deposit_hash;
    took = null;
    open = null;
    try {
      open = await communityDetail(w.deposit_hash);
    } catch (e) {
      err = words(e);
    } finally {
      opening = '';
    }
  }
  async function take(w: Listing) {
    busy = true;
    took = null;
    err = '';
    try {
      took = await communityTake(w.deposit_hash, announce);
      await load();
    } catch (e) {
      err = words(e);
    } finally {
      busy = false;
    }
  }
</script>

<TopBar active="community" />

<main class="page">
  <div class="col">
    <h1>Community</h1>
    {#if c?.test_fork}
      <p class="fork" role="note" data-test-fork><b>{c.node}.</b> This is a VM-only test copy of the node that accepts what the real one refuses. Nothing it says is a Seams answer, and it is never shipped.</p>
    {/if}
    <p class="lead">
      What other people shared on the Seams node, with who made it, whether the node checked their signature, and where it came from. Looking costs nothing and installs nothing. A copy is made only when you press Take.
      <button type="button" class="k-outline btn" onclick={load} aria-label="Read the node again">Refresh</button>
    </p>

    {#if err}
      <p class="warn" role="alert">{err}</p>
    {:else if !c}
      <p class="lead">Reading the node…</p>
    {:else}
      <div class="tabs" role="tablist" aria-label="Community">
        <button type="button" role="tab" aria-label="Shared by others" aria-selected={tab === 'others'} class:on={tab === 'others'} onclick={() => (tab = 'others')}>Shared by others ({others.length})</button>
        <button type="button" role="tab" aria-label="Yours" aria-selected={tab === 'mine'} class:on={tab === 'mine'} onclick={() => (tab = 'mine')}>Yours ({mine.length})</button>
      </div>

      {#if shown.length === 0}
        <p class="lead">
          {#if tab === 'others'}Nothing has been shared by anyone else on this node.{:else}Nothing of yours is on this node. Share from a card, a bundle or a world.{/if}
          {#if c.other}The node also holds {c.other} other deposit{c.other === 1 ? '' : 's'} (session logs and key announcements), which are not shared works.{/if}
        </p>
      {/if}

      <ul class="list" aria-label={tab === 'others' ? 'Works shared by others' : 'Your shared works'}>
        {#each shown as w (w.deposit_hash)}
          <li class="card" aria-label="{kindWord[w.kind]} {w.label}">
            <div class="top">
              <b>{w.label}</b> <span class="chip">{kindWord[w.kind] ?? w.kind}</span>
              {#if w.derivation !== 'original'}<span class="chip fork">changed version</span>{/if}
              {#if w.taken_here}<span class="chip">you have a copy</span>{/if}
            </div>
            <div class="small">
              by <b>{w.by.name}</b> · key <code>{w.by.fingerprint}</code> ·
              {#if w.by.verified}<span class="ok">creator verified by the node</span>{:else}<span class="warn">creator NOT verified</span>{/if}
              · {w.origin === 'played' ? 'changed through play' : w.origin}
            </div>
            {#if w.came_from.length}
              <div class="small">
                From:
                {#each w.came_from as s, i (s.kyma_hash)}{i ? ' → ' : ''}{s.label}{s.by ? ` (${s.by})` : ''}{/each}
                → <b>{w.label}</b>
              </div>
            {/if}
            {#if w.changes}<div class="small">{w.changes}</div>{/if}
            <div class="small" data-reach>
              Picked up by <b>{w.picked_up_by.length}</b>{#if w.picked_up_by.length} ({w.picked_up_by.map((p) => p.name).join(', ')}){/if}, changed by <b>{w.changed_by.length}</b>{#if w.changed_by.length} ({w.changed_by.map((x) => `${x.who.name}: ${x.label}`).join('; ')}){/if}
            </div>
            <div class="acts">
              <button type="button" class="k-outline btn" onclick={() => look(w)} disabled={opening === w.deposit_hash} aria-label="Look at {w.label} without taking it">Look</button>
              {#if !w.mine}
                <button type="button" class="k-primary btn" onclick={() => take(w)} disabled={busy || w.taken_here} aria-label="Take a copy of {w.label}">{w.taken_here ? 'Taken' : 'Take a copy'}</button>
              {/if}
            </div>
          </li>
        {/each}
      </ul>

      {#if tab === 'others' && others.length}
        <label class="small"><input type="checkbox" aria-label="Tell the node I picked it up" bind:checked={announce} /> When I take a copy, tell the node I picked it up (a signed note; it is how “picked up by” is counted).</label>
      {/if}

      {#if c.unreadable.length}
        <details>
          <summary class="small" aria-label="Unreadable deposits">{c.unreadable.length} deposit{c.unreadable.length === 1 ? '' : 's'} named a work kind but Kyma could not read {c.unreadable.length === 1 ? 'it' : 'them'}</summary>
          <ul class="small">{#each c.unreadable as u (u)}<li>{u}</li>{/each}</ul>
        </details>
      {/if}
    {/if}

    {#if took}
      <section class="panel" aria-label="What happened when you took it">
        {#if took.node.includes('test fork')}<p class="fork">{took.node}</p>{/if}
        {#if took.state === 'blocked'}
          <p class="warn">{took.blocked}</p>
        {:else if took.installed}
          <p class="ok">Took <b>{took.installed.name}</b> as a {took.installed.kind}: {took.installed.local_ref}.</p>
          {#if took.verdict}<p class="small">The node was asked first (a view): {took.verdict.verdict} ({took.verdict.http} {took.verdict.code}); Kyma {took.verdict.allowed ? 'let it go on' : 'stopped it'}. {took.verdict.words}</p>{/if}
          {#each took.installed.notes as n}<p class="small">{n}</p>{/each}
          {#if took.announced}<p class="small">Pick-up note: {took.announced.status === 'deposited' ? `deposited, receipt ${took.announced.receipt}` : `refused ${took.announced.http} ${took.announced.code} — ${took.announced.words}`}</p>{/if}
          <p class="small">Your copy keeps <code>{short(took.listing.kyma_hash)}</code> as its base. Change it and it can be published as a changed version.</p>
        {/if}
      </section>
    {/if}

    {#if open}
      <section class="panel" aria-label="Looking at {open.listing.label}">
        <h2 class="k-label">{open.listing.label}</h2>
        {#each open.summary as line}<p class="small">{line}</p>{/each}
        <p class="small">
          Signature: {open.rechecked === true ? 'verifies with Kyma’s own check' : open.rechecked === false ? 'does NOT verify with Kyma’s own check' : 'nothing Kyma can check'}.
          {open.listing.bytes} characters on the node. Nothing was installed or announced.
        </p>
        {#if open.files.length}
          <details><summary class="small" aria-label="Files carried">{open.files.length} files carried</summary><ul class="small">{#each open.files as f (f[0])}<li><code>{f[0]}</code> ({f[1]})</li>{/each}</ul></details>
        {/if}
        {#if open.changes.length}
          <h3 class="k-label">Changed from the version it was taken from</h3>
          <ul class="small">{#each open.changes.slice(0, 20) as ch}<li><code>{ch.path}</code>: {JSON.stringify(ch.before)} → {JSON.stringify(ch.after)}</li>{/each}</ul>
        {/if}
        <button type="button" class="k-outline btn" aria-label="Close" onclick={() => (open = null)}>Close</button>
      </section>
    {/if}
  </div>
</main>

<style>
  .page { flex: 1; min-height: 0; overflow-y: auto; padding: 28px 24px 60px; }
  .col { max-width: 900px; margin: 0 auto; display: flex; flex-direction: column; gap: 16px; }
  h1 { margin: 0; font-family: var(--prose); font-size: 26px; }
  .lead { margin: 0; color: var(--ink2); font-size: 14px; line-height: 1.5; }
  .warn { color: var(--hostile); }
  .ok { color: var(--kyma); }
  .fork { color: var(--hostile); border: 1.5px solid var(--hostile); border-radius: 8px; padding: 8px 12px; margin: 0; font-size: 13px; }
  .tabs { display: flex; gap: 6px; }
  .tabs button { padding: 6px 14px; border: 1px solid var(--line); border-radius: 999px; background: transparent; color: var(--ink2); font-size: 13.5px; }
  .tabs button.on { background: var(--panel); color: var(--ink); font-weight: 700; }
  .list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 10px; }
  .card { border: 1.5px solid var(--edge); border-radius: 10px; padding: 10px 12px; background: var(--raise); display: flex; flex-direction: column; gap: 4px; overflow-wrap: anywhere; }
  .top { display: flex; flex-wrap: wrap; gap: 8px; align-items: baseline; }
  .small { font-size: 12.5px; color: var(--ink2); line-height: 1.45; }
  code { font-family: var(--mono, ui-monospace, monospace); font-size: 12px; }
  .chip { font-size: 11px; padding: 1px 8px; border: 1px solid var(--edge); border-radius: 999px; color: var(--ink2); }
  .chip.fork { border-color: var(--hostile); color: var(--hostile); }
  .acts { display: flex; gap: 8px; margin-top: 4px; }
  .btn { padding: 6px 14px; font-size: 13px; }
  .btn:disabled { opacity: 0.5; }
  .panel { border: 1.5px solid var(--edge); border-radius: 10px; padding: 12px 14px; background: var(--panel); display: flex; flex-direction: column; gap: 6px; }
  .panel p { margin: 0; }
  @media (max-width: 640px) { .page { padding: 20px 16px 60px; } }
</style>
