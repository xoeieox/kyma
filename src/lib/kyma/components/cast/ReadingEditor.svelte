<script lang="ts">
  // Write or review a reading (Scene engine S1, S2): primaries with weights
  // (shown as shares of the whole), shadows with their own weights, and the
  // "holds to" lines read from Won't do. A reading Kyma proposed opens as
  // not reviewed, with Kyma's notes; saving it accepts it. The engine
  // validates ids and normalizes on save.
  import { onMount } from 'svelte';
  import type { Catalog, HoldsTo, Reading, Weighted } from '$lib/kyma/cast/contracts';

  const {
    name,
    catalog,
    reading,
    onsave,
    onclear,
    onagain,
    onclose
  }: {
    name: string;
    catalog: Catalog;
    reading: Reading | null;
    onsave: (primary: Weighted[], shadow: Weighted[], holdsTo: HoldsTo[]) => Promise<void>;
    onclear: () => Promise<void>;
    /** Ask Kyma for a fresh reading (only for its own unreviewed one). */
    onagain?: () => Promise<void>;
    onclose: () => void;
  } = $props();

  type Row = { id: string; w: number };
  type Line = { phrase: string; prims: Row[]; why: string; toward: unknown };
  const unreviewed = $derived(reading?.how === 'assisted' && reading.status === 'pending' && !reading.inherited_from);
  // Primaries edit as 0–100 sliders; shadows as 0–100 meaning 0.00–1.00.
  let primary = $state<Row[]>([]);
  let shadow = $state<Row[]>([]);
  let holds = $state<Line[]>([]);
  let error = $state('');
  let busy = $state(false);
  let dialog: HTMLDialogElement;

  // The editor is mounted per open, so it reads the reading once.
  onMount(() => {
    const p = (reading?.primary ?? []).map((w) => ({ id: w.primitive_id, w: Math.round(w.weight * 100) }));
    primary = p.length ? p : [{ id: '', w: 50 }];
    shadow = (reading?.shadow ?? []).map((w) => ({ id: w.primitive_id, w: Math.round(w.weight * 100) }));
    holds = (reading?.holds_to ?? []).map((h) => ({
      phrase: h.phrase,
      prims: h.primitives.map((w) => ({ id: w.primitive_id, w: Math.round(w.weight * 100) })),
      why: h.why ?? '',
      toward: h.toward
    }));
    dialog.showModal();
  });

  const byCategory = $derived(
    [...new Set(catalog.primitives.map((p) => p.category))].sort().map((cat) => ({
      cat,
      prims: catalog.primitives.filter((p) => p.category === cat).sort((a, b) => a.name.localeCompare(b.name))
    }))
  );
  const prim = (id: string) => catalog.primitives.find((p) => p.id === id);
  // Kyma's note on a primitive it proposed: how it shows in them, or what wakes it.
  const note = (id: string, kind: 'primary' | 'shadow') => {
    const n = reading?.notes?.[id];
    if (!n) return '';
    return kind === 'shadow' ? [n.trigger && `Wakes: ${n.trigger}`, n.manifestation].filter(Boolean).join(' · ') : (n.manifestation ?? n.rationale ?? '');
  };
  const proposed = (id: string) => unreviewed && !!id && [...(reading?.primary ?? []), ...(reading?.shadow ?? [])].some((w) => w.primitive_id === id);
  const total = $derived(primary.reduce((s, r) => s + (r.id ? r.w : 0), 0));
  const share = (r: Row) => (total > 0 && r.id ? Math.round((r.w / total) * 100) : 0);
  const used = $derived(new Set([...primary, ...shadow].map((r) => r.id).filter(Boolean)));
  const canSave = $derived(primary.some((r) => r.id && r.w > 0) && !busy);

  async function save() {
    error = '';
    busy = true;
    try {
      await onsave(
        primary.filter((r) => r.id && r.w > 0).map((r) => ({ primitive_id: r.id, weight: r.w })),
        shadow.filter((r) => r.id && r.w > 0).map((r) => ({ primitive_id: r.id, weight: r.w / 100 })),
        holds.map((h) => {
          const primitives = h.prims.filter((r) => r.id && r.w > 0).map((r) => ({ primitive_id: r.id, weight: r.w }));
          return { phrase: h.phrase, primitives, toward: h.toward, state: primitives.length ? 'accepted' : 'written', why: h.why };
        })
      );
      onclose();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function again() {
    if (!onagain) return;
    busy = true;
    try {
      await onagain();
      onclose();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  const lineShare = (h: Line, r: Row) => {
    const t = h.prims.reduce((s, x) => s + (x.id ? x.w : 0), 0);
    return t > 0 && r.id ? Math.round((r.w / t) * 100) : 0;
  };

  async function clear() {
    busy = true;
    try {
      await onclear();
      onclose();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }
</script>

{#snippet picker(row: Row, label: string, inLine = false)}
  <select bind:value={row.id} aria-label={label}>
    <option value="">Choose a primitive…</option>
    {#each byCategory as g (g.cat)}
      <optgroup label={g.cat.replace('-', ' / ')}>
        {#each g.prims as p (p.id)}
          <option value={p.id} disabled={!inLine && used.has(p.id) && p.id !== row.id}>{p.name}{p.body === 'scoring-only' ? ' (no card yet)' : ''}</option>
        {/each}
      </optgroup>
    {/each}
  </select>
{/snippet}

<dialog bind:this={dialog} class="editor" aria-label="Reading for {name}" onclose={onclose}>
  <header>
    <span class="k-label">Reading</span>
    <h2>{name}</h2>
    <p class="note">
      What drives them, as weighted behavioral primitives. It sits beside the card and never changes it.
      {#if reading?.inherited_from}<br /><b>This version uses the reading of an earlier one.</b> Saving gives it its own.{/if}
    </p>
    {#if unreviewed}
      <p class="review">
        <b>Kyma’s reading, not reviewed.</b> It already counts in casts. Change anything you read differently, then accept it.
        <span class="method">Read from the card{reading?.method?.model ? ` by ${reading.method.model}` : ''}.</span>
      </p>
    {/if}
  </header>

  <section>
    <span class="k-label">Primaries · 1 to 7 · shares of the whole</span>
    {#each primary as row, i (i)}
      <div class="row">
        {@render picker(row, `Primary ${i + 1}`)}
        <input type="range" min="0" max="100" bind:value={row.w} aria-label="Weight of primary {i + 1}" />
        <span class="pct">{share(row)}%</span>
        <button class="x" aria-label="Remove primary {i + 1}" onclick={() => (primary = primary.filter((_, j) => j !== i))}>✕</button>
      </div>
      {#if row.id && note(row.id, 'primary')}<p class="kyma-note" class:proposed={proposed(row.id)}>{note(row.id, 'primary')}</p>
      {:else if row.id && prim(row.id)}<p class="desc">{prim(row.id)?.description}</p>{/if}
    {/each}
    {#if primary.length < 7}
      <button aria-label="Add a primary" class="add" onclick={() => (primary = [...primary, { id: '', w: 30 }])}>+ Add a primary</button>
    {/if}
  </section>

  <section>
    <span class="k-label">Shadows · up to 4 · how strongly each can surface</span>
    {#each shadow as row, i (i)}
      <div class="row">
        {@render picker(row, `Shadow ${i + 1}`)}
        <input type="range" min="0" max="100" bind:value={row.w} aria-label="Weight of shadow {i + 1}" />
        <span class="pct">{(row.w / 100).toFixed(2)}</span>
        <button class="x" aria-label="Remove shadow {i + 1}" onclick={() => (shadow = shadow.filter((_, j) => j !== i))}>✕</button>
      </div>
      {#if row.id && note(row.id, 'shadow')}<p class="kyma-note" class:proposed={proposed(row.id)}>{note(row.id, 'shadow')}</p>
      {:else if row.id && prim(row.id)}<p class="desc">{prim(row.id)?.description}</p>{/if}
    {/each}
    {#if shadow.length < 4}
      <button aria-label="Add a shadow" class="add" onclick={() => (shadow = [...shadow, { id: '', w: 15 }])}>+ Add a shadow</button>
    {/if}
  </section>

  {#if holds.length}
    <section>
      <span class="k-label">Holds to · from Won’t do · counts like a primary</span>
      {#each holds as h, i (i)}
        <div class="line">
          <span class="phrase">Won’t <q>{h.phrase}</q></span>
          {#if !h.prims.length}<span class="written">written, not yet read into primitives</span>{/if}
          {#each h.prims as row, j (j)}
            <div class="row">
              {@render picker(row, `Holds to ${i + 1}, primitive ${j + 1}`, true)}
              <input type="range" min="0" max="100" bind:value={row.w} aria-label="Weight of holds to {i + 1}, primitive {j + 1}" />
              <span class="pct">{lineShare(h, row)}%</span>
              <button class="x" aria-label="Remove primitive {j + 1} from holds to {i + 1}" onclick={() => (h.prims = h.prims.filter((_, k) => k !== j))}>✕</button>
            </div>
          {/each}
          {#if h.why}<p class="kyma-note" class:proposed={unreviewed}>{h.why}</p>{/if}
          {#if h.prims.length < 3}
            <button aria-label="Add a primitive to holds to {i + 1}" class="add" onclick={() => (h.prims = [...h.prims, { id: '', w: 50 }])}>+ Add a primitive</button>
          {/if}
        </div>
      {/each}
    </section>
  {/if}

  {#if error}<p class="error">✕ {error}</p>{/if}

  <footer>
    {#if reading && !reading.inherited_from}
      <button aria-label="Remove reading" class="k-outline" onclick={clear} disabled={busy}>Remove reading</button>
    {/if}
    {#if unreviewed && onagain}
      <button aria-label="Ask Kyma again" class="k-outline" onclick={again} disabled={busy}>Ask Kyma again</button>
    {/if}
    <span class="spacer"></span>
    <button aria-label="Cancel the reading" class="k-outline" onclick={() => dialog.close()}>Cancel</button>
    <button aria-label={unreviewed ? 'Accept reading' : 'Save reading'} class="k-primary" onclick={save} disabled={!canSave}>{unreviewed ? 'Accept reading' : 'Save reading'}</button>
  </footer>
</dialog>

<style>
  .editor {
    width: min(640px, 92vw);
    max-height: 88vh;
    border: 1px solid var(--edge);
    border-radius: var(--r-panel);
    background: var(--panel);
    color: var(--ink);
    padding: 22px 24px;
    font-family: var(--ui);
  }
  .editor::backdrop {
    background: rgb(0 0 0 / 0.35);
  }
  h2 {
    font-family: var(--prose);
    font-weight: 400;
    font-size: 26px;
    margin: 2px 0 6px;
  }
  .note {
    margin: 0 0 14px;
    color: var(--ink2);
    font-size: 14px;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-bottom: 16px;
  }
  .row {
    display: grid;
    grid-template-columns: 1fr 140px 44px 28px;
    gap: 10px;
    align-items: center;
  }
  select {
    min-width: 0;
    padding: 6px 8px;
    border: 1px solid var(--edge);
    border-radius: var(--r-box);
    background: var(--raise);
    color: var(--ink);
    font: 14px var(--ui);
  }
  input[type='range'] {
    accent-color: var(--pc);
  }
  .pct {
    font: 12.5px var(--mono);
    color: var(--ink2);
    text-align: right;
  }
  .x {
    color: var(--muted);
  }
  .desc {
    margin: -2px 0 4px;
    font-size: 12.5px;
    color: var(--muted);
  }
  .review {
    margin: 0 0 14px;
    padding: 8px 12px;
    border-left: 3px solid var(--pc);
    background: var(--raise);
    font-size: 13.5px;
    color: var(--ink2);
  }
  .method {
    display: block;
    font: 12px var(--mono);
    color: var(--muted);
    margin-top: 2px;
  }
  .kyma-note {
    margin: -2px 0 4px;
    font: italic 13px var(--prose);
    color: var(--ink2);
  }
  .kyma-note.proposed::before {
    content: 'Kyma · ';
    font: 600 11px var(--ui);
    font-style: normal;
    color: var(--pc);
  }
  .line {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 0;
    border-top: 1px solid var(--line);
  }
  .phrase {
    font: 15px var(--prose);
  }
  .written {
    font-size: 12.5px;
    color: var(--muted);
  }
  .add {
    align-self: flex-start;
    color: var(--pc);
    font-size: 14px;
  }
  .error {
    color: var(--hostile);
  }
  footer {
    display: flex;
    gap: 10px;
    align-items: center;
  }
  .spacer {
    flex: 1;
  }
  footer button {
    padding: 8px 16px;
    font-size: 14px;
  }
  footer button:disabled {
    opacity: 0.5;
  }
</style>
