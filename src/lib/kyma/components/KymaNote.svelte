<script lang="ts">
  // A Kyma notice: the app's own voice, never in-fiction. A hollow teal
  // diamond and a KYMA label, then the message. `role="alert"` for failures.
  import type { Snippet } from 'svelte';

  const { children, role }: { children: Snippet; role?: 'alert' } = $props();
</script>

<div class="kyma" {role}>
  <span class="hollow" aria-hidden="true"></span>
  <div>
    <span class="klabel">KYMA</span>
    {@render children()}
  </div>
</div>

<style>
  .kyma {
    display: flex;
    gap: 14px;
    font-family: var(--ui);
    font-size: 14px;
    line-height: 1.5;
    flex: none;
  }
  .kyma :global(p) {
    margin: 2px 0 0;
    color: var(--ink);
    overflow-wrap: anywhere;
  }
  .hollow {
    width: 10px;
    height: 10px;
    flex: none;
    border: 2px solid var(--kyma);
    transform: rotate(45deg);
    margin: 6px 11px 0 11px;
  }
  .klabel {
    font: 500 10px var(--mono);
    letter-spacing: 0.14em;
    color: var(--kyma);
  }
</style>
