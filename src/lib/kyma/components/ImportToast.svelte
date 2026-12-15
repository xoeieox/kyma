<script lang="ts">
  // Result toast pinned to the bottom of the roster pane (roster-import
  // addendum §3). Duplicates never block an import: conflicts wait here for
  // Replace / Keep both, and the toast never auto-dismisses while one waits.
  import { library } from '$lib/kyma/library-store.svelte';

  const r = $derived(library.lastImport);

  const names = (xs: { name: string }[]) => {
    const shown = xs.slice(0, 3).map((x) => x.name);
    const more = xs.length - shown.length;
    if (more > 0) return [...shown, `${more} more`];
    return shown;
  };

  const added = $derived(r ? names(r.added) : []);
  const conflicted = $derived(r ? names(r.conflicts.map((c) => c.incoming)) : []);
  const unchanged = $derived(r ? names(r.unchanged) : []);
  const waiting = $derived(!!r?.conflicts.length);
  const look = $derived(library.lookIds);
  // A toast with something to look at stays until it's dismissed.
  const quiet = $derived(!!r && !r.conflicts.length && !r.failed.length && !look.length && !r.followed?.length && !r.recompiled?.length);
  const lookHref = $derived(`/create/import?ids=${look.map(encodeURIComponent).join(',')}`);

  $effect(() => {
    if (!quiet) return;
    const t = setTimeout(() => library.dismissToast(), 6000);
    return () => clearTimeout(t);
  });

  const join = (xs: string[]) =>
    xs.length <= 1 ? xs.join('') : `${xs.slice(0, -1).join(', ')} and ${xs[xs.length - 1]}`;
</script>

{#snippet bold(xs: string[])}{#each xs as n, i}{#if / more$/.test(n) && i === xs.length - 1 && i > 0}{n}{:else}<b>{n}</b>{/if}{i < xs.length - 2 ? ', ' : i === xs.length - 2 ? ' and ' : ''}{/each}{/snippet}

{#if library.importing}
  <div class="toast" role="status">Importing…</div>
{:else if r}
  <div class="toast" role="status" aria-live="polite">
    <div class="lines">
      {#if added.length || conflicted.length || unchanged.length}
        <span>
          {#if added.length}Added {@render bold(added)}.{/if}
          {#if conflicted.length}
            {@render bold(conflicted)} {conflicted.length === 1 ? 'is' : 'are'} already in your library.
          {/if}
          {#if unchanged.length}
            {join(unchanged)} {unchanged.length === 1 ? 'was' : 'were'} already here, unchanged.
          {/if}
        </span>
      {/if}
      {#each r.recompiled ?? [] as rc (rc.incoming.id)}
        <span>
          <b>{rc.incoming.name}</b> came in again from {rc.incoming.name}'s agent with new material ({rc.changed.slice(0, 4).join('; ')}{rc.changed.length > 4 ? `; ${rc.changed.length - 4} more` : ''}): {rc.incoming.name} is now the next version.
          {#if rc.set_aside && !rc.carry_ask?.length}Your edits in Kyma stay in {rc.incoming.name}'s history.{/if}
          {#if rc.carried?.length}Your edits in Kyma are carried over on top ({rc.carried.join('; ')}).{/if}
        </span>
        {#if rc.carry_ask?.length && !library.carryAnswers[rc.incoming.id]}
          <span class="ask">
            {rc.incoming.name}'s agent changed {rc.carry_ask.join(' and ')} too, where you had your own hand on {rc.carry_ask.length === 1 ? 'it' : 'them'} in Kyma. Carry your edits into the new casting?
            <button aria-label="Carry {rc.incoming.name}'s Kyma edits into the new version" class="k-outline act" onclick={() => library.carryResolve(rc.incoming.id, true)}>Carry over</button>
            <button aria-label="Leave {rc.incoming.name}'s edits in history" class="k-outline act" onclick={() => library.carryResolve(rc.incoming.id, false)}>Stay in history</button>
          </span>
        {:else if library.carryAnswers[rc.incoming.id] === 'carried'}
          <span class="note">Your edits are back on top, under {rc.incoming.name}'s new casting.</span>
        {:else if library.carryAnswers[rc.incoming.id] === 'stayed'}
          <span class="note">Your edits stay in {rc.incoming.name}'s history, where the new version left them.</span>
        {/if}
      {/each}
      {#if r.rechecked?.length}
        <span>{join(names(r.rechecked))} came in again from {r.rechecked.length === 1 ? `${r.rechecked[0].name}'s agent` : 'their agents'} with nothing new.</span>
      {/if}
      {#each r.followed ?? [] as f (f.id)}
        <span>
          <b>{f.name}</b> now follows the card of that name: the card is the first version.
          <button aria-label="Undo: keep {f.name} and the card apart" class="undo" onclick={() => library.unfollow(f.id)}>Undo</button>
        </span>
      {/each}
      {#each r.failed as f}
        <span class="fail">✕ Couldn't read {f.file}: {f.reason}.</span>
      {/each}
      {#if r.skipped}
        <span class="note">Skipped {r.skipped} other {r.skipped === 1 ? 'file' : 'files'}.</span>
      {/if}
      {#if !added.length && !conflicted.length && !unchanged.length && !r.failed.length && !r.followed?.length && !r.recompiled?.length && !r.rechecked?.length}
        <span>Nothing to import there.</span>
      {/if}
    </div>
    {#if look.length && !waiting}
      <a aria-label="Imports that need a look" class="look" href={lookHref}>{look.length} {look.length === 1 ? 'needs' : 'need'} a look ▸</a>
    {/if}
    {#if waiting}
      <button aria-label="Replace the card" class="k-outline act" onclick={() => library.resolve('replace')}>Replace</button>
      <button aria-label="Keep both cards" class="k-outline act" onclick={() => library.resolve('keep_both')}>Keep both</button>
    {/if}
    <button class="close" aria-label="Dismiss" onclick={() => library.dismissToast()}>✕</button>
  </div>
{/if}

<style>
  .undo {
    background: none;
    border: 0;
    padding: 0 0 0 4px;
    color: var(--kyma);
    font: inherit;
    cursor: pointer;
    text-decoration: underline;
  }
  .toast {
    position: absolute;
    left: 22px;
    right: 22px;
    bottom: 14px;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 14px;
    border-radius: 10px;
    background: var(--raise);
    border: 1.5px solid var(--edge);
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.18);
    font-size: 14px;
    z-index: 7;
  }
  .lines {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .fail {
    color: var(--hostile);
    border: 1.5px dashed var(--hostile);
    border-radius: 6px;
    padding: 3px 8px;
    align-self: flex-start;
  }
  .note {
    color: var(--muted);
    font-size: 13px;
  }
  .ask {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  .look {
    flex: none;
    font-size: 13px;
    font-weight: 700;
    text-decoration: none;
    white-space: nowrap;
  }
  .act {
    font-size: 13px;
    padding: 5px 12px;
    flex: none;
  }
  .close {
    color: var(--muted);
    padding: 0 4px;
    flex: none;
  }
</style>
