<script lang="ts">
  // Kind glyph: the shape carries the kind (circle for people and worlds,
  // radius 3 for scenes, lore, packs, items). Drafts get a dashed border.
  import { KIND_GLYPH, type EntityKind } from '$lib/kyma/create/contracts';

  const {
    kind,
    size = 32,
    name = '',
    draft = false
  }: { kind: EntityKind; size?: number; name?: string; draft?: boolean } = $props();

  const k = $derived(KIND_GLYPH[kind]);
  const person = $derived(kind === 'character' && !!name.trim());
</script>

<span
  class="glyph"
  class:round={k.round}
  class:person
  class:draft
  style:width="{size}px"
  style:height="{size}px"
  style:font-size="{Math.round(size * (person ? 0.45 : 0.42))}px"
  aria-hidden="true">{person ? name.trim()[0] : k.g}</span
>

<style>
  .glyph {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1.5px solid var(--edge);
    border-radius: 3px;
    background: var(--raise);
    color: var(--ink2);
    line-height: 1;
  }
  .round {
    border-radius: 50%;
  }
  .person {
    font-family: var(--prose);
  }
  .draft {
    border-style: dashed;
  }
</style>
