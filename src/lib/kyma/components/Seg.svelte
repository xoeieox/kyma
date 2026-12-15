<script lang="ts" generics="T extends string">
  // Segmented control: one choice of a few, as a radiogroup.
  const {
    label,
    options,
    value,
    onpick
  }: { label: string; options: { v: T; n: string }[]; value: T; onpick: (v: T) => void } = $props();
</script>

<div class="k-seg" role="radiogroup" aria-label={label}>
  {#each options as o (o.v)}
    <button aria-label="{label}: {o.n}" type="button" role="radio" aria-checked={value === o.v} onclick={() => onpick(o.v)}>{o.n}</button>
  {/each}
</div>
