<script lang="ts">
  // One layout for everything made in Create (D-191, Erah 10-22): the profile
  // of the thing on the left, Kyma in the center, material to pull in on the
  // right (Inspire, Link; Re-root once worlds exist). Characters, items,
  // settings, scenes and monsters all use it, so each column means the same
  // thing everywhere.
  import type { Snippet } from 'svelte';

  let {
    bar,
    profile,
    kymaHead,
    kyma,
    material,
    note = '',
    matCount = 0,
    matOpen = $bindable(true),
    profileEl = $bindable(),
    centerEl = $bindable()
  }: {
    /** The profile column's top row: back, state, save or close. */
    bar: Snippet;
    profile: Snippet;
    /** Replaces the center's heading (the workbench's With Kyma / By hand). */
    kymaHead?: Snippet;
    kyma: Snippet;
    material?: Snippet;
    /** A short line beside the center's heading. */
    note?: string;
    matCount?: number;
    matOpen?: boolean;
    profileEl?: HTMLElement;
    centerEl?: HTMLElement;
  } = $props();
</script>

<div class="shell">
  <section class="profile-col" aria-label="Profile" bind:this={profileEl}>
    <div class="bar">{@render bar()}</div>
    {@render profile()}
  </section>

  <section class="kyma-col" aria-label="Kyma" bind:this={centerEl}>
    <div class="kyma-head">
      {#if kymaHead}
        {@render kymaHead()}
      {:else}
        <span class="title">◇ With Kyma</span>
      {/if}
      <span class="src">{note}</span>
      {#if material}
        <button aria-label="Materials" class="mat-toggle" class:on={matOpen} onclick={() => (matOpen = !matOpen)} aria-pressed={matOpen}>
          Materials{matCount ? ` · ${matCount}` : ''}
        </button>
      {/if}
    </div>
    <div class="kyma-body">{@render kyma()}</div>
  </section>

  {#if material && matOpen}
    <aside class="mat-col" aria-label="Materials">
      {@render material()}
    </aside>
  {/if}
</div>

<style>
  .shell {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .profile-col {
    width: min(540px, 40%);
    flex: none;
    background: var(--panel);
    border-right: 1px solid var(--line);
    overflow-y: auto;
    padding: 18px 28px 32px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .profile-col > :global(*) {
    flex: none;
  }
  .bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
  }
  .kyma-col {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    padding: 18px 36px 0;
  }
  .kyma-head {
    display: flex;
    align-items: baseline;
    gap: 14px;
    padding-bottom: 6px;
    border-bottom: 1px solid var(--line);
    max-width: 760px;
  }
  .title {
    font-size: 13px;
    font-weight: 700;
    padding: 4px 12px;
    border-radius: 9px;
    background: var(--kyma);
    color: var(--bg);
    white-space: nowrap;
  }
  .src {
    flex: 1;
    min-width: 0;
    font-size: 12.5px;
    color: var(--muted);
  }
  .mat-toggle {
    font-size: 12.5px;
    font-weight: 600;
    padding: 3px 10px;
    border-radius: 9px;
    border: 1px solid var(--edge);
    color: var(--ink2);
    white-space: nowrap;
  }
  .mat-toggle.on {
    border-color: var(--kyma);
    color: var(--kyma);
  }
  .kyma-body {
    flex: 1;
    min-height: 0;
    max-width: 760px;
    overflow-y: auto;
    padding: 12px 0 24px;
    display: flex;
    flex-direction: column;
  }
  .mat-col {
    width: 270px;
    flex: none;
    border-left: 1px solid var(--line);
    background: var(--panel);
    overflow-y: auto;
    padding: 18px 18px 32px;
  }
</style>
