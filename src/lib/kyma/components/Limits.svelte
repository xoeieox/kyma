<script lang="ts">
  // What's on and off the table (D-065): each character's lines, known before
  // a session starts, so nobody invests time and finds a wall later.
  import type { Holds } from '$lib/kyma/encounter';

  let { holds, compact = false }: { holds: Holds[]; compact?: boolean } = $props();

  const lines = $derived([...new Set(holds.flatMap((h) => h.never_goes))]);
  const held = $derived(holds.filter((h) => h.wont_do.length));
  const unknown = $derived(holds.filter((h) => !h.declared));
  const none = $derived(!lines.length && !held.length);
</script>

<div class="lim" class:compact>
  {#if lines.length}
    <p><b>Lines</b> · nothing in this session goes here, not even hinted at: {lines.join(' · ')}.</p>
  {/if}
  {#each held as h (h.id)}
    <p><b>{h.name}</b> sits out, and won't have it done to them: {h.wont_do.join(' · ')}.</p>
  {/each}
  {#if unknown.length}
    <p class="soft">No consent declared by {unknown.map((h) => h.name).join(', ')}: nothing is known, so nothing is held.</p>
  {/if}
  {#if none && !unknown.length}<p class="soft">Nobody here has set a line.</p>{/if}
</div>

<style>
  .lim {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12.5px;
    line-height: 1.4;
    color: var(--ink2);
  }
  .lim p {
    margin: 0;
  }
  .lim b {
    color: var(--ink);
  }
  .soft {
    opacity: 0.85;
  }
  .compact {
    font-size: 12px;
  }
</style>
