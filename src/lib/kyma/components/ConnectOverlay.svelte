<script lang="ts">
  // The Connect card centred over the page, for the first-run connect in a
  // session and in New session. Cancel is the only way out, so a setup in
  // progress is never dropped by a stray click or key.
  import SetupForm from './SetupForm.svelte';
  import type { ModelSetup } from '$lib/kyma/chat';

  const { lead, ondone, oncancel }: { lead: string; ondone: (s: ModelSetup) => void; oncancel: () => void } = $props();
</script>

<div class="overlay">
  <SetupForm {lead} doneLabel="Continue" {ondone} {oncancel} />
</div>

<style>
  /* Rendered outside any transformed dialog, so fixed positioning centres on the window. */
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 60;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
    background: color-mix(in srgb, var(--bg) 70%, transparent);
  }
</style>
