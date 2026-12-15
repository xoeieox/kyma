<script lang="ts">
  // Settings drawn from the registry (engine/registry.rs). Which level a change
  // lands on is always explicit: for this session only, for a world, or as your
  // default. Every value says where it came from, and a level that holds a value
  // offers to go back to what is beneath it.
  import { onMount } from 'svelte';
  import {
    CLIENT_KEYS,
    clientValue,
    setClient,
    settingsGet,
    settingsSet,
    sourceWords,
    type Group,
    type Level,
    type Setting
  } from '$lib/kyma/settings';
  import { prefs } from '$lib/kyma/prefs.svelte';

  interface Props {
    /** The level a change lands on. */
    level: Level;
    /** The session, world or bundle id for that level (none at the app level). */
    levelId?: string | null;
    /** A session whose world and bundle the values are read through. */
    sessionId?: string | null;
    worldName?: string | null;
    groups?: Group[];
    /** Only these sections (by name), in the order given. */
    sections?: string[];
    query?: string;
    /** Called with the fresh list after a change. */
    onchange?: (list: Setting[]) => void;
  }
  let { level, levelId = null, sessionId = null, worldName = null, groups, sections, query = '', onchange }: Props = $props();

  let list = $state<Setting[]>([]);
  let err = $state('');

  async function load() {
    try {
      list = await settingsGet(
        level === 'session' ? { sessionId: levelId ?? sessionId } : level === 'world' ? { worldId: levelId } : level === 'bundle' ? { bundleId: levelId } : {}
      );
      onchange?.(list);
    } catch (e) {
      err = String(e);
    }
  }
  onMount(load);
  $effect(() => {
    // Reload when the level being edited changes.
    void [level, levelId, sessionId];
    load();
  });

  const q = $derived(query.trim().toLowerCase());
  const shown = $derived(
    list.filter(
      (s) =>
        s.ui === 'generic' &&
        !s.gated &&
        s.scopes.includes(level) &&
        (!groups || groups.includes(s.group)) &&
        (!sections || sections.includes(s.section)) &&
        (!q || `${s.label} ${s.help} ${s.section}`.toLowerCase().includes(q))
    )
  );
  const bySection = $derived.by(() => {
    const m = new Map<string, Setting[]>();
    const order = sections ?? [];
    for (const s of shown) m.set(s.section, [...(m.get(s.section) ?? []), s]);
    return [...m.entries()].sort((a, b) => (order.length ? order.indexOf(a[0]) - order.indexOf(b[0]) : 0));
  });

  /** Does the level being edited hold this value itself. */
  const holds = (s: Setting) => s.layers.some((l) => l.scope === level);

  function value(s: Setting): string {
    return s.store === 'client' ? clientValue(s) : s.value;
  }

  async function change(s: Setting, v: string | null) {
    err = '';
    try {
      if (s.store === 'client') setClient(s, v);
      else await settingsSet(level, level === 'app' ? null : (levelId ?? sessionId), s.id, v);
      await load();
    } catch (e) {
      err = String(e);
    }
  }

  const numPlaceholder = (s: Setting) => (s.default ? s.default : (s.help.match(/Blank: ([\d,]+)/)?.[1] ?? ''));
  const where = (s: Setting) => (s.store === 'client' ? 'this window' : sourceWords(s.source, worldName, s.source_label));
  void prefs;
  void CLIENT_KEYS;
</script>

{#each bySection as [section, items] (section)}
  <div class="card list">
    <h3 class="k-label">{section}</h3>
    {#each items as s (s.id)}
      <div class="row">
        <div class="lbl">
          <b>{s.label}</b>
          {#if s.help}<span class="lead">{s.help}</span>{/if}
          <span class="src" aria-label="{s.label} comes from {where(s)}">from {where(s)}</span>
        </div>
        <div class="ctl">
          {#if s.kind === 'bool'}
            <input
              type="checkbox"
              aria-label={s.label}
              checked={value(s) === 'on'}
              onchange={(e) => change(s, e.currentTarget.checked ? 'on' : 'off')}
            />
          {:else if s.kind === 'choice'}
            <select aria-label={s.label} value={value(s)} onchange={(e) => change(s, e.currentTarget.value)}>
              {#each s.options as o (o)}<option value={o}>{o}</option>{/each}
            </select>
          {:else if s.kind === 'int'}
            <input
              type="number"
              aria-label={s.label}
              min={s.lo ?? undefined}
              max={s.hi ?? undefined}
              placeholder={numPlaceholder(s)}
              value={value(s)}
              onchange={(e) => change(s, e.currentTarget.value.trim() === '' ? null : e.currentTarget.value)}
            />
          {:else}
            <input type="text" aria-label={s.label} value={value(s)} onchange={(e) => change(s, e.currentTarget.value.trim() === '' ? null : e.currentTarget.value)} />
          {/if}
          {#if s.store === 'engine' && holds(s)}
            <button class="lk" type="button" aria-label="Back to what is beneath for {s.label}" onclick={() => change(s, null)}>Back to {level === 'app' ? 'default' : 'the level beneath'}</button>
          {/if}
        </div>
      </div>
    {/each}
  </div>
{/each}
{#if !bySection.length && q}<p class="small">Nothing here matches “{query}”.</p>{/if}
{#if err}<p class="small" role="alert">{err}</p>{/if}

<style>
  .list {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .row {
    display: flex;
    gap: 16px;
    align-items: flex-start;
    justify-content: space-between;
  }
  .lbl {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .lead,
  .src {
    font-size: 12.5px;
    color: var(--muted, #777);
  }
  .src {
    font-style: italic;
  }
  .ctl {
    display: flex;
    flex-direction: column;
    gap: 4px;
    align-items: flex-end;
    flex: none;
  }
  .ctl input[type='number'],
  .ctl input[type='text'],
  .ctl select {
    max-width: 150px;
  }
  .lk {
    background: none;
    border: none;
    padding: 0;
    font-size: 12px;
    text-decoration: underline;
    cursor: pointer;
    color: inherit;
  }
  .small {
    font-size: 13px;
  }
</style>
