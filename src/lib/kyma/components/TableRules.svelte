<script lang="ts">
  // The session's table rules: what its mods let it switch (engine/rules.rs).
  // A preset sets several together; your own pick on top of it wins. Each value
  // says where it came from, and a preset says what it replaced.
  import type { Fight } from '$lib/kyma/fight.svelte';

  const { fight }: { fight: Fight } = $props();

  const source = (s: string) => (s === 'default' ? 'default' : s === 'session' ? 'your pick' : s === 'app' ? 'your default' : s.startsWith('world:') ? 'the world' : s.startsWith('bundle:') ? `bundle ${s.slice(7)}` : `preset ${fight.rules?.presets.find((p) => `preset:${p.id}` === s)?.label ?? s.slice(7)}`);
  const label = (id: string) => fight.rules?.rules.find((r) => r.id === id)?.label ?? id;
</script>

{#if fight.rules}
  <details class="rules">
    <summary aria-label="Table rules">Table rules</summary>
    <label class="row">
      <span>Preset</span>
      <select aria-label="Apply a preset" disabled={fight.busy} onchange={(e) => { if (e.currentTarget.value) fight.usePreset(e.currentTarget.value); e.currentTarget.value = ''; }}>
        <option value="">Choose…</option>
        {#each fight.rules.presets as p (p.id)}<option value={p.id}>{p.label}</option>{/each}
      </select>
    </label>
    {#each fight.rules.rules as r (r.id)}
      <label class="row">
        <span>{r.label} <small>({source(r.source)})</small></span>
        <select aria-label={r.label} value={r.value} disabled={fight.busy} onchange={(e) => fight.setRule(r.id, e.currentTarget.value)}>
          {#each r.options as o (o)}<option value={o}>{o}</option>{/each}
        </select>
      </label>
      {#if r.source === 'session'}<button class="lk" aria-label="Back to the default for {r.label}" onclick={() => fight.setRule(r.id, null)} disabled={fight.busy}>Back to default</button>{/if}
    {/each}
    {#each fight.ruleChanges as c (c.rule)}
      <p class="note">{label(c.rule)}: {c.from} → {c.to}{c.replaced ? ` (replaced ${source(c.replaced)})` : ''}</p>
    {/each}
  </details>
{/if}

<style>
  .rules {
    font: 12px var(--ui);
    color: var(--ink2);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    margin: 4px 0;
  }
  small,
  .note {
    color: var(--muted);
    margin: 0;
  }
  select {
    font: 12px var(--ui);
  }
</style>
