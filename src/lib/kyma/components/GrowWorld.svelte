<script lang="ts">
  // Grow a world from this (D-264): always offered, on every character, item,
  // setting, scene and monster, with no test of whether it's big enough. A
  // new world opens in Create › World with this pulled in as Link material,
  // and Kyma reads it for a center.
  import { goto } from '$app/navigation';
  import { growWorldFrom } from '$lib/kyma/grow';

  const { kind, id, name, label = 'Grow a world' }: { kind: string; id: string; name: string; label?: string } = $props();

  let busy = $state(false);
  let note = $state('');

  async function go() {
    busy = true;
    note = '';
    try {
      const wid = await growWorldFrom(kind, id);
      await goto(`/create/world?id=${encodeURIComponent(wid)}`);
    } catch (e) {
      note = `✕ ${e}`;
      busy = false;
    }
  }
</script>

<button aria-label="Grow a world from {name}" class="k-outline grow" title="A new world with {name} pulled in; Kyma reads it for a center" onclick={go} disabled={busy || !id}>{label}</button>
{#if note}<span class="note" role="status">{note}</span>{/if}

<style>
  .note {
    font: 12px var(--ui);
    color: var(--muted);
  }
</style>
