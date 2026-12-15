<script lang="ts">
  // The lineage view (slice 7): one asset's own chain in Kyma (character versions, a bundle and
  // the one it branched from, a world's versions) set beside what the Seams node holds for each
  // step. Where the two disagree it says so in words. It asks the node when it opens; it never
  // sends anything unless you press the button.
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import { seamsLineage, seamsEmit, communityShare, words, type View } from '$lib/kyma/seams';
  import { makeTwin, editCharacter } from '$lib/kyma/create/api';

  const kind = $derived(page.url.searchParams.get('kind') ?? '');
  const id = $derived(page.url.searchParams.get('id') ?? '');
  let view = $state<View | null>(null);
  let err = $state('');
  let busy = $state(false);
  let note = $state('');
  // Per-step actions (F4): Make a twin on the version in use, Branch from here
  // on an earlier step. Character steps only.
  let twinNote = $state('');
  let branchBusy = $state(false);

  async function load() {
    err = '';
    try {
      view = await seamsLineage(kind, id);
    } catch (e) {
      err = words(e);
    }
  }
  $effect(() => {
    if (kind && id) load();
  });

  async function send() {
    busy = true;
    note = '';
    try {
      if (kind === 'session') {
        const o = await seamsEmit(kind, id);
        note = o.status === 'deposited' ? `Deposited${o.creator_verified ? ' and verified' : ''}: ${o.receipt}.` : `Refused by the node: ${o.code} — ${o.words}`;
      } else {
        // a character, bundle or world goes through Share: the same package, the hook points, and for a copy you took, the fork check
        const o = await communityShare(kind, id);
        const tf = o.node.includes('test fork') ? ` [${o.node}]` : '';
        note =
          o.state === 'shared' && o.outcome
            ? `Shared${o.fork ? ' as a changed version' : ''}${tf}: receipt ${o.outcome.receipt}${o.outcome.creator_verified ? ', creator verified' : ''}.`
            : o.state === 'blocked'
              ? `${o.blocked}${tf}`
              : `Refused by the node${tf}: ${o.outcome?.http} ${o.outcome?.code} — ${o.outcome?.words}`;
      }
    } catch (e) {
      note = words(e);
    } finally {
      busy = false;
      await load();
    }
  }
  const short = (h: string | null | undefined) => (h ? h.replace('sha256:', '').slice(0, 10) : '');
  const label: Record<string, string> = { deposited: 'Deposited', refused: 'Refused', notchecked: 'Not checked', local: 'Local only' };

  /** Make a twin (F4, the head-branch case): a new active version child of the
   *  version in use, WITHOUT superseding it - the twin is its own character
   *  (D-101), starting from this card. */
  async function makeTwinOf(stepId: string) {
    if (branchBusy) return;
    branchBusy = true;
    twinNote = '';
    try {
      const twin = await makeTwin(stepId);
      twinNote = `Made a twin: ${twin.name} - it's its own character now, starting from this card.`;
      await load();
    } catch (e) {
      twinNote = `✕ ${e}`;
    } finally {
      branchBusy = false;
    }
  }
  /** Branch from here (F4, an earlier step): draft that version and open the
   *  editor; saving makes an active child of it (the A/B pair), the head
   *  untouched. */
  async function branchFrom(stepId: string) {
    if (branchBusy) return;
    branchBusy = true;
    twinNote = '';
    try {
      const d = await editCharacter(stepId);
      goto(`/create/workbench?draft=${encodeURIComponent(d.id)}`);
    } catch (e) {
      twinNote = `✕ ${e}`;
      branchBusy = false;
    }
  }
</script>

<TopBar active="create" crumb="Lineage" />

<main class="page">
  <div class="col">
    <h1>Lineage{view ? `: ${view.title}` : ''}</h1>
    {#if err}
      <p class="warn" role="alert">{err}</p>
    {:else if !view}
      <p class="lead">Reading the lineage…</p>
    {:else}
      <p class="lead">
        On the left, the versions Kyma holds for this {view.kind}, newest first. On the right, what the Seams node at this address holds for each.
        {#if view.node.reachable}The node speaks <code>{view.node.wire}</code> and holds {view.node.entries} deposits in all.{:else}The node could not be asked just now.{/if}
      </p>
      <div class="grid" role="list" aria-label="Versions, Kyma beside Seams">
        <div class="h k-label">In Kyma</div>
        <div class="h k-label">In Seams</div>
        {#each view.steps as s (s.kyma.id)}
          <div class="cell kyma" role="listitem" aria-label="Kyma version {s.kyma.label}">
            <b>{s.kyma.label}</b>{#if s.kyma.current} <span class="chip">in use</span>{/if}
            <div class="small">hash <code>{short(s.kyma.hash)}</code></div>
            <div class="small">{s.kyma.parent_hash ? `came from ${short(s.kyma.parent_hash)}` : 'first version, no parent'}</div>
            {#if s.kyma.at}<div class="small">{s.kyma.at.slice(0, 16).replace('T', ' ')}</div>{/if}
            {#if kind === 'character'}
              <div class="step-actions">
                {#if s.kyma.current}
                  <button
                    aria-label="Make a twin of {s.kyma.label}"
                    class="step-act"
                    title="A separate character starting from this card - the version in use is not superseded, so the twin is its own root"
                    disabled={branchBusy}
                    onclick={() => makeTwinOf(s.kyma.id)}
                    >Make a twin</button
                  >
                {:else}
                  <button
                    aria-label="Branch from {s.kyma.label}"
                    class="step-act"
                    title="A variant of this character - draft it, edit, and save; the head stays as it is"
                    disabled={branchBusy}
                    onclick={() => branchFrom(s.kyma.id)}
                    >Branch from here</button
                  >
                {/if}
              </div>
            {/if}
          </div>
          <div class="cell seams {s.seams.state}" role="listitem" aria-label="Seams for {s.kyma.label}">
            <b>{label[s.seams.state]}</b>
            {#if s.seams.state === 'refused' && s.seams.attempt}
              <div class="small">Tried as <code>{s.seams.attempt.wire_kind}</code>; the node answered {s.seams.attempt.http} <code>{s.seams.attempt.code}</code>: {s.seams.attempt.words}</div>
              <div class="small">Kyma sent parents {s.seams.attempt.parents.length ? s.seams.attempt.parents.map(short).join(', ') : '[]'}.</div>
            {:else if s.seams.state === 'deposited' && s.seams.attempt}
              <div class="small">receipt <code>{s.seams.attempt.receipt}</code>{s.seams.attempt.duplicate ? ' (a replay of an earlier deposit)' : ''}</div>
              {#if s.seams.held}
                <div class="small">the node holds it as <code>{s.seams.held.kind}</code> v{s.seams.held.v}, hash <code>{short(s.seams.held.deposit_hash)}</code></div>
                <div class="small">key <code>{s.seams.held.fingerprint ?? ''}</code>, creator_verified <b>{s.seams.held.creator_verified}</b>{#if s.seams.rechecked !== null}; Kyma’s own signature check: <b>{s.seams.rechecked ? 'verifies' : 'does not verify'}</b>{/if}</div>
                <div class="small">parents in Seams: {s.seams.held.parents.length ? s.seams.held.parents.map(short).join(', ') : '[]'}</div>
              {:else}
                <div class="small">The node’s export has no entry for it.</div>
              {/if}
            {:else if s.seams.state === 'notchecked' && s.seams.attempt}
              <div class="small">{s.seams.attempt.words}</div>
            {:else}
              <div class="small">Never sent. Making something does not publish it.</div>
            {/if}
          </div>
        {/each}
      </div>

      {#if view.notes.length}
        <h2 class="k-label">Where they differ</h2>
        <ul class="notes" aria-label="Differences and notes">
          {#each view.notes as n, i (i)}
            <li class={n.level}>{n.text}</li>
          {/each}
        </ul>
      {/if}

      <div class="actions">
        <button aria-label="Send the version in use to the node" type="button" class="k-primary btn" disabled={busy} onclick={send}>Send the version in use</button>
        <button aria-label="Ask the node again" type="button" class="k-outline btn" disabled={busy} onclick={load}>Ask again</button>
        <a class="k-outline btn" href="/settings" aria-label="Open Settings, Account">Account</a>
      </div>
      {#if note}<p class="small" role="status">{note}</p>{/if}
      {#if twinNote}<p class="small" role="status">{twinNote}</p>{/if}
    {/if}
  </div>
</main>

<style>
  .page { flex: 1; min-height: 0; overflow-y: auto; padding: 28px 24px 60px; }
  .col { max-width: 900px; margin: 0 auto; display: flex; flex-direction: column; gap: 18px; }
  h1 { margin: 0; font-family: var(--prose); font-size: 26px; }
  .lead { margin: 0; color: var(--ink2); font-size: 14px; line-height: 1.5; }
  .warn { color: var(--hostile); }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 8px 14px; }
  .h { padding: 0 2px; }
  .cell { border: 1.5px solid var(--edge); border-radius: 10px; padding: 10px 12px; background: var(--raise); display: flex; flex-direction: column; gap: 3px; min-width: 0; overflow-wrap: anywhere; }
  .cell.deposited { border-color: var(--kyma); }
  .cell.refused { border-color: var(--hostile); }
  .cell.refused > b { color: var(--hostile); }
  .small { font-size: 12.5px; color: var(--ink2); line-height: 1.45; }
  code { font-family: var(--mono, ui-monospace, monospace); font-size: 12px; }
  .chip { font-size: 11px; padding: 1px 8px; border: 1px solid var(--edge); border-radius: 999px; color: var(--ink2); }
  .notes { margin: 0; padding-left: 20px; display: flex; flex-direction: column; gap: 6px; font-size: 13.5px; line-height: 1.5; }
  .notes .differ { color: var(--hostile); }
  .notes .info { color: var(--ink2); }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; }
  .btn { padding: 7px 14px; font-size: 13px; text-decoration: none; display: inline-block; }
  .btn:disabled { opacity: 0.5; }
  .actions a.btn { color: inherit; }
  .step-actions { display: flex; margin-top: 6px; }
  .step-act { padding: 3px 9px; font-size: 11.5px; font-weight: 700; border-radius: 7px; border: 1.5px solid var(--edge); color: var(--ink); }
  .step-act:disabled { opacity: 0.5; }
  @media (max-width: 640px) { .page { padding: 20px 16px 60px; } .grid { grid-template-columns: 1fr; } .h:nth-child(2) { display: none; } }
</style>
