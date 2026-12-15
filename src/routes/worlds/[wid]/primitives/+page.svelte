<script lang="ts">
  import { onMount } from 'svelte';
  import {
    deriveWorldPrimitives,
    listWorldPrimitives,
    acceptWorldPrimitive,
    rejectWorldPrimitive,
    editAcceptedWorldPrimitive,
    deleteWorldPrimitive,
    createManualPrimitive,
    primitiveSummary,
  } from '$lib/tauri';
  import type { WorldPrimitive, PrimitiveLayer, PrimitiveSummary } from '$lib/tauri';

  const LAYERS: PrimitiveLayer[] = ['tonal', 'axis', 'wheel'];
  const LAYER_DESCRIPTIONS: Record<PrimitiveLayer, string> = {
    tonal: 'Cosmogonic core — what the world IS at its center.',
    axis: 'Vertical depth — what above / here / below mean here.',
    wheel: 'Horizontal pillars — recurring forces and tensions.',
  };

  let proposed = $state<WorldPrimitive[]>([]);
  let accepted = $state<WorldPrimitive[]>([]);
  let summary = $state<PrimitiveSummary | null>(null);
  let loading = $state(true);
  let deriving = $state(false);
  let error = $state('');

  // Per-card edit drafts. Keyed by primitive id.
  let bodyDrafts = $state<Record<string, string>>({});
  let editing = $state<Record<string, boolean>>({});
  let nameDrafts = $state<Record<string, string>>({});
  let layerDrafts = $state<Record<string, PrimitiveLayer>>({});

  // Manual-create form
  let showManual = $state(false);
  let manualLayer = $state<PrimitiveLayer>('tonal');
  let manualName = $state('');
  let manualBody = $state('');
  let manualSaving = $state(false);

  async function refresh() {
    loading = true;
    try {
      const [p, a, s] = await Promise.all([
        listWorldPrimitives('proposed'),
        listWorldPrimitives('accepted'),
        primitiveSummary(),
      ]);
      proposed = p;
      accepted = a;
      summary = s;
      // Clear stale drafts.
      const allIds = new Set([...p, ...a].map(x => x.id));
      for (const id of Object.keys(bodyDrafts)) if (!allIds.has(id)) delete bodyDrafts[id];
      for (const id of Object.keys(editing)) if (!allIds.has(id)) delete editing[id];
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  onMount(refresh);

  async function onDerive() {
    if (deriving) return;
    error = '';
    if (accepted.length > 0) {
      const ok = confirm(
        `You already have ${accepted.length} accepted primitive(s). Deriving will propose more — accepted ones are not touched. Continue?`,
      );
      if (!ok) return;
    }
    deriving = true;
    try {
      await deriveWorldPrimitives();
      await refresh();
    } catch (e) {
      error = String(e);
    } finally {
      deriving = false;
    }
  }

  async function onAccept(p: WorldPrimitive) {
    error = '';
    const draft = bodyDrafts[p.id];
    const editedBody = draft != null && draft.trim() !== p.body ? draft.trim() : undefined;
    try {
      await acceptWorldPrimitive(p.id, editedBody);
      delete bodyDrafts[p.id];
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  async function onReject(p: WorldPrimitive) {
    error = '';
    try {
      await rejectWorldPrimitive(p.id);
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  function startEdit(p: WorldPrimitive) {
    editing[p.id] = true;
    nameDrafts[p.id] = p.name;
    bodyDrafts[p.id] = p.body;
    layerDrafts[p.id] = p.layer;
  }

  function cancelEdit(id: string) {
    delete editing[id];
    delete nameDrafts[id];
    delete bodyDrafts[id];
    delete layerDrafts[id];
  }

  async function saveEdit(p: WorldPrimitive) {
    error = '';
    const name = (nameDrafts[p.id] ?? '').trim();
    const body = (bodyDrafts[p.id] ?? '').trim();
    const layer = layerDrafts[p.id] ?? p.layer;
    if (!name || !body) {
      error = 'Name and body are required.';
      return;
    }
    try {
      await editAcceptedWorldPrimitive(p.id, name, body, layer);
      cancelEdit(p.id);
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  async function onDelete(p: WorldPrimitive) {
    if (!confirm(`Delete primitive "${p.name}"? Cards that cite it will lose that grounding link.`)) return;
    error = '';
    try {
      await deleteWorldPrimitive(p.id);
      await refresh();
    } catch (e) {
      error = String(e);
    }
  }

  async function saveManual() {
    error = '';
    if (!manualName.trim() || !manualBody.trim()) {
      error = 'Name and body are required.';
      return;
    }
    manualSaving = true;
    try {
      await createManualPrimitive(manualLayer, manualName.trim(), manualBody.trim());
      manualName = '';
      manualBody = '';
      showManual = false;
      await refresh();
    } catch (e) {
      error = String(e);
    } finally {
      manualSaving = false;
    }
  }

  function groupByLayer(list: WorldPrimitive[]): Record<PrimitiveLayer, WorldPrimitive[]> {
    const out: Record<PrimitiveLayer, WorldPrimitive[]> = { tonal: [], axis: [], wheel: [] };
    for (const p of list) {
      if (p.layer === 'tonal' || p.layer === 'axis' || p.layer === 'wheel') out[p.layer].push(p);
    }
    return out;
  }

  const proposedByLayer = $derived(groupByLayer(proposed));
  const acceptedByLayer = $derived(groupByLayer(accepted));
</script>

<main>
  <header>
    <div class="title-row">
      <h1>World Primitives</h1>
      <p class="subtitle">
        Distributed Grounding — the load-bearing concepts decomposed from this world's seed.
        These ground card enrichment so generated content stays true to the world's spirit.
      </p>
    </div>
    <div class="actions">
      <button class="primary" onclick={onDerive} disabled={deriving}>
        {deriving ? 'Deriving…' : 'Derive Primitives'}
      </button>
      <button onclick={() => (showManual = !showManual)}>
        {showManual ? 'Cancel' : 'Add manually'}
      </button>
    </div>
  </header>

  {#if summary}
    <div class="summary">
      <span>Total: <strong>{summary.total}</strong></span>
      {#each Object.entries(summary.by_status) as [status, n]}
        <span>{status}: <strong>{n}</strong></span>
      {/each}
    </div>
  {/if}

  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#if showManual}
    <section class="manual">
      <h3>Add primitive manually</h3>
      <div class="manual-row">
        <label>
          Layer
          <select bind:value={manualLayer}>
            {#each LAYERS as l}
              <option value={l}>{l}</option>
            {/each}
          </select>
        </label>
        <label class="grow">
          Name
          <input type="text" bind:value={manualName} placeholder="Short evocative label" />
        </label>
      </div>
      <label>
        Body
        <textarea bind:value={manualBody} rows="3" placeholder="1-3 sentences abstracting a load-bearing concept."></textarea>
      </label>
      <button class="primary" onclick={saveManual} disabled={manualSaving}>
        {manualSaving ? 'Saving…' : 'Save primitive'}
      </button>
    </section>
  {/if}

  {#if loading}
    <p class="loading">Loading…</p>
  {:else}
    {#if proposed.length > 0}
      <h2>Proposed</h2>
      <p class="hint">Review each one. Edit the body if you want to refine the wording before it grounds enrichment. Reject anything that misses the spirit.</p>
      <div class="layer-grid">
        {#each LAYERS as layer}
          <section class="layer-col">
            <h3>{layer}</h3>
            <p class="layer-desc">{LAYER_DESCRIPTIONS[layer]}</p>
            {#each proposedByLayer[layer] as p (p.id)}
              <article class="primitive proposed">
                <div class="prim-name">{p.name}</div>
                <textarea
                  class="body"
                  rows="3"
                  value={bodyDrafts[p.id] ?? p.body}
                  oninput={(e) => (bodyDrafts[p.id] = (e.target as HTMLTextAreaElement).value)}
                ></textarea>
                <div class="row">
                  <button class="primary small" onclick={() => onAccept(p)}>Accept</button>
                  <button class="small" onclick={() => onReject(p)}>Reject</button>
                </div>
              </article>
            {/each}
          </section>
        {/each}
      </div>
    {/if}

    {#if accepted.length > 0}
      <h2>Accepted</h2>
      <p class="hint">These primitives are live — they're injected into card enrichment to keep generated content world-coherent.</p>
      <div class="layer-grid">
        {#each LAYERS as layer}
          <section class="layer-col">
            <h3>{layer}</h3>
            {#each acceptedByLayer[layer] as p (p.id)}
              <article class="primitive accepted">
                {#if editing[p.id]}
                  <input
                    class="name-input"
                    type="text"
                    value={nameDrafts[p.id] ?? p.name}
                    oninput={(e) => (nameDrafts[p.id] = (e.target as HTMLInputElement).value)}
                  />
                  <select
                    value={layerDrafts[p.id] ?? p.layer}
                    onchange={(e) => (layerDrafts[p.id] = (e.target as HTMLSelectElement).value as PrimitiveLayer)}
                  >
                    {#each LAYERS as l}<option value={l}>{l}</option>{/each}
                  </select>
                  <textarea
                    rows="3"
                    value={bodyDrafts[p.id] ?? p.body}
                    oninput={(e) => (bodyDrafts[p.id] = (e.target as HTMLTextAreaElement).value)}
                  ></textarea>
                  <div class="row">
                    <button class="primary small" onclick={() => saveEdit(p)}>Save</button>
                    <button class="small" onclick={() => cancelEdit(p.id)}>Cancel</button>
                  </div>
                {:else}
                  <div class="prim-name">{p.name}</div>
                  <p class="body-display">{p.body}</p>
                  <div class="row">
                    <button class="small" onclick={() => startEdit(p)}>Edit</button>
                    <button class="small danger" onclick={() => onDelete(p)}>Delete</button>
                  </div>
                {/if}
              </article>
            {/each}
          </section>
        {/each}
      </div>
    {/if}

    {#if proposed.length === 0 && accepted.length === 0}
      <div class="empty">
        <p>No primitives yet. Derive them from the world seed to begin.</p>
        <p class="hint">Derivation reads the seed (center + axes) and proposes 6-14 primitives across three layers. You review and accept the ones that fit before they ground enrichment.</p>
        <p class="hint">If you've flagged any cards as <strong>anchors</strong> (★ on the cards page), they're folded into derivation as additional world-spirit context — not decomposed, just used as reference points.</p>
      </div>
    {/if}
  {/if}
</main>

<style>
  main {
    max-width: 1200px;
    margin: 0 auto;
    padding: 2rem 1.5rem 4rem;
    color: #f0ece4;
    font-family: 'Inter', system-ui, sans-serif;
  }

  header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 1.5rem;
    margin-bottom: 1.5rem;
  }

  .title-row { flex: 1; }

  h1 { margin: 0 0 0.4rem; font-size: 1.6rem; font-weight: 500; letter-spacing: 0.02em; }
  h2 { margin: 2rem 0 0.5rem; font-size: 1.1rem; font-weight: 500; color: #c9a55a; letter-spacing: 0.04em; text-transform: uppercase; }
  h3 { margin: 0 0 0.3rem; font-size: 0.85rem; font-weight: 500; color: #c9a55a; text-transform: uppercase; letter-spacing: 0.06em; }

  .subtitle { margin: 0; color: #a89f93; font-size: 0.9rem; line-height: 1.5; }
  .hint { margin: 0 0 0.8rem; color: #8b8680; font-size: 0.82rem; }
  .loading { color: #8b8680; }

  .actions { display: flex; gap: 0.6rem; flex-shrink: 0; }

  button {
    background: #2a2520;
    color: #f0ece4;
    border: 1px solid #4a3f35;
    border-radius: 4px;
    padding: 0.5rem 0.9rem;
    font-size: 0.85rem;
    cursor: pointer;
    font-family: inherit;
  }
  button:hover:not(:disabled) { background: #3a322b; border-color: #c9a55a; }
  button:disabled { opacity: 0.5; cursor: not-allowed; }
  button.primary { background: #6b4f1f; border-color: #c9a55a; color: #f5e8c8; }
  button.primary:hover:not(:disabled) { background: #7d5d28; }
  button.small { padding: 0.3rem 0.7rem; font-size: 0.78rem; }
  button.danger { color: #c47a7a; border-color: #5a3a3a; }
  button.danger:hover:not(:disabled) { background: #3a2828; border-color: #c47a7a; }

  .summary {
    display: flex;
    gap: 1.2rem;
    font-size: 0.82rem;
    color: #8b8680;
    margin-bottom: 1rem;
  }
  .summary strong { color: #f0ece4; }

  .error {
    background: #3a1a1a;
    border: 1px solid #6a3030;
    color: #e8b8b8;
    padding: 0.6rem 0.9rem;
    border-radius: 4px;
    font-size: 0.85rem;
  }

  .manual {
    background: #1c1814;
    border: 1px solid #2e2925;
    border-radius: 6px;
    padding: 1rem 1.2rem;
    margin: 1rem 0 1.5rem;
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }
  .manual h3 { margin: 0; }
  .manual label { display: flex; flex-direction: column; gap: 0.25rem; font-size: 0.78rem; color: #a89f93; }
  .manual .grow { flex: 1; }
  .manual-row { display: flex; gap: 0.8rem; align-items: stretch; }
  .manual select, .manual input[type="text"], .manual textarea {
    background: #0e0c0a;
    color: #f0ece4;
    border: 1px solid #2e2925;
    border-radius: 4px;
    padding: 0.4rem 0.55rem;
    font-family: inherit;
    font-size: 0.88rem;
  }
  .manual button { align-self: flex-start; }

  .layer-grid {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 1rem;
    margin-top: 0.5rem;
  }
  @media (max-width: 900px) {
    .layer-grid { grid-template-columns: 1fr; }
  }

  .layer-col {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }
  .layer-desc {
    margin: 0 0 0.4rem;
    font-size: 0.76rem;
    color: #8b8680;
    line-height: 1.45;
  }

  .primitive {
    background: #1c1814;
    border: 1px solid #2e2925;
    border-radius: 6px;
    padding: 0.85rem 0.95rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .primitive.proposed { border-left: 3px solid #c9a55a; }
  .primitive.accepted { border-left: 3px solid #4f7a4f; }

  .prim-name { font-size: 0.95rem; font-weight: 500; color: #f0ece4; letter-spacing: 0.01em; }
  .name-input {
    background: #0e0c0a;
    color: #f0ece4;
    border: 1px solid #2e2925;
    border-radius: 4px;
    padding: 0.35rem 0.55rem;
    font-family: inherit;
    font-size: 0.95rem;
    font-weight: 500;
  }
  .body, .primitive textarea, .primitive select {
    background: #0e0c0a;
    color: #d8d2c5;
    border: 1px solid #2e2925;
    border-radius: 4px;
    padding: 0.4rem 0.55rem;
    font-family: inherit;
    font-size: 0.85rem;
    line-height: 1.5;
    resize: vertical;
  }
  .body-display { margin: 0; font-size: 0.85rem; color: #d8d2c5; line-height: 1.5; }
  .row { display: flex; gap: 0.4rem; }

  .empty {
    text-align: center;
    padding: 3rem 1rem;
    color: #8b8680;
  }
  .empty p { margin: 0.4rem 0; }
</style>
