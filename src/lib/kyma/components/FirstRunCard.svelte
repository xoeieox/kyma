<script lang="ts">
  // First run (Erah 11-04): connect a model, import or create a character, start.
  // A world is never required. Shown until the two required steps are done.
  import type { FirstRun } from '$lib/kyma/settings';
  const { firstRun }: { firstRun: FirstRun | null } = $props();
</script>

{#if firstRun && !firstRun.ready}
  <div class="card first" role="region" aria-label="Getting started">
    <h2 class="k-label">Getting started</h2>
    <ol>
      {#each firstRun.steps as s (s.id)}
        <li class:done={s.done}>
          <span class="mark" aria-hidden="true">{s.done ? '✓' : '○'}</span>
          <a aria-label={s.label} href={s.go}>{s.label}</a>{#if !s.required}<span class="opt"> · you can skip this</span>{/if}
        </li>
      {/each}
    </ol>
    <p class="small">With a model and a character you can start a session. Worlds can come later.</p>
  </div>
{/if}

<style>
  .first ol { list-style: none; margin: 8px 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .done a { text-decoration: line-through; opacity: 0.65; }
  .opt { font-size: 12.5px; opacity: 0.7; }
  .mark { display: inline-block; width: 1.4em; }
</style>
