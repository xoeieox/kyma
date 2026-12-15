<script lang="ts">
  // Kyma's own voice: a hollow diamond plus KYMA, with an optional tag.
  const { tag = '' }: { tag?: string } = $props();
</script>

<span class="mark"><span class="diamond" aria-hidden="true"></span>KYMA{tag ? ` · ${tag}` : ''}</span>

<style>
  .mark {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font: 500 10.5px var(--mono);
    letter-spacing: 0.16em;
    color: var(--kyma);
  }
  .diamond {
    width: 10px;
    height: 10px;
    border: 2px solid var(--kyma);
    transform: rotate(45deg);
  }
</style>
