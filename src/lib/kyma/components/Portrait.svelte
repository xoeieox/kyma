<script lang="ts">
  // Circle (or 2:3 box) portrait: the card's PNG when it has one, else the
  // initial letter placeholder from the handoff.
  import { library } from '$lib/kyma/library-store.svelte';
  import type { CardView } from '$lib/kyma/library';

  const {
    card,
    size,
    shape = 'circle',
    ring = '1px solid var(--line)'
  }: { card: CardView; size: number; shape?: 'circle' | 'box'; ring?: string } = $props();

  const src = $derived(library.portraits[card.id] ?? null);
  const width = $derived(shape === 'box' ? size : size);
  const height = $derived(shape === 'box' ? Math.round((size * 3) / 2) : size);
</script>

<div
  class="portrait"
  class:box={shape === 'box'}
  style:width="{width}px"
  style:height="{height}px"
  style:border={ring}
  style:font-size="{Math.round(size * (shape === 'box' ? 0.43 : 0.37))}px"
  aria-hidden="true"
>
  {#if src}
    <img {src} alt="" />
  {:else}
    {card.name.trim()[0] ?? '?'}
  {/if}
</div>

<style>
  .portrait {
    flex: none;
    border-radius: 50%;
    background: var(--raise);
    display: flex;
    align-items: center;
    justify-content: center;
    font-family: var(--prose);
    color: var(--muted);
    overflow: hidden;
  }
  .portrait.box {
    border-radius: 8px;
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: center top;
  }
</style>
