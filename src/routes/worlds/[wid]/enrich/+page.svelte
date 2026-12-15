<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/stores';
  import { goto } from '$app/navigation';
  import { enrichmentPlan, enrichmentDraftChunk, enrichmentApply, enrichmentUndo } from '$lib/tauri';
  import { renderMarkdown } from '$lib/markdown';
  import type {
    EnrichmentPlan, EnrichmentUpdate, EnrichmentCandidate, EnrichmentChunkResult,
    PrimitiveDecompositionEntry,
  } from '$lib/tauri';

  // --- State ---

  let plan = $state<EnrichmentPlan | null>(null);
  let selectedIds = $state<Set<string>>(new Set());
  let allUpdates = $state<EnrichmentUpdate[]>([]);
  let llmTexts = $state<string[]>([]);
  // Compost invariant: accumulate primitives the LLM cited as grounding across chunks.
  // Max-merge by primitive_id so the strongest weight wins.
  let primitiveDecomposition = $state<Record<string, number>>({});
  // Per-field decisions: card_id -> { field_name -> 'accept' | 'reject' }
  let decisions = $state<Record<string, Record<string, 'accept' | 'reject'>>>({});
  // Per-field edited values: card_id -> { field_name -> edited string }.
  // Seeded from the LLM proposal; users can tweak before applying.
  let editedValues = $state<Record<string, Record<string, string>>>({});

  let loading = $state(false);
  let drafting = $state(false);
  let draftProgress = $state('');
  let applying = $state(false);
  let applied = $state(false);
  let appliedEnrichmentId = $state<string | null>(null);
  let undone = $state(false);
  let error = $state('');
  let stage = $state<'plan' | 'draft' | 'done'>('plan');

  const CHUNK_SIZE = 6;

  let acceptedFieldCount = $derived(
    Object.values(decisions).reduce((sum, fields) =>
      sum + Object.values(fields).filter(d => d === 'accept').length, 0)
  );

  let acceptedCardCount = $derived(
    Object.values(decisions).filter(fields =>
      Object.values(fields).some(d => d === 'accept')).length
  );

  // --- Load plan on mount ---

  onMount(async () => {
    loading = true;
    try {
      plan = await enrichmentPlan();
      // Auto-select cards with priority > 0.3
      selectedIds = new Set(
        plan.candidates.filter(c => c.enrichment_priority > 0.3).map(c => c.card.id)
      );
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  });

  // --- Actions ---

  function toggleSelect(id: string) {
    const next = new Set(selectedIds);
    if (next.has(id)) next.delete(id); else next.add(id);
    selectedIds = next;
  }

  function selectAll() {
    if (!plan) return;
    selectedIds = new Set(plan.candidates.map(c => c.card.id));
  }

  function selectNone() {
    selectedIds = new Set();
  }

  async function generateDraft() {
    if (!plan) return;
    drafting = true;
    error = '';
    allUpdates = [];
    llmTexts = [];
    decisions = {};
    editedValues = {};
    primitiveDecomposition = {};
    stage = 'draft';

    const selected = plan.candidates.filter(c => selectedIds.has(c.card.id));
    const chunks: string[][] = [];
    for (let i = 0; i < selected.length; i += CHUNK_SIZE) {
      chunks.push(selected.slice(i, i + CHUNK_SIZE).map(c => c.card.id));
    }

    try {
      for (let i = 0; i < chunks.length; i++) {
        draftProgress = `Enriching chunk ${i + 1} of ${chunks.length}...`;
        const result: EnrichmentChunkResult = await enrichmentDraftChunk(
          plan.enrichment_id, chunks[i]
        );
        allUpdates = [...allUpdates, ...result.updates];
        if (result.llm_text) llmTexts = [...llmTexts, result.llm_text];

        // Accumulate primitive decomposition (max-merge by id)
        for (const entry of result.primitive_decomposition ?? []) {
          const cur = primitiveDecomposition[entry.primitive_id] ?? 0;
          if (entry.weight > cur) primitiveDecomposition[entry.primitive_id] = entry.weight;
        }

        // Initialize per-field decisions + editable copies for new updates
        for (const update of result.updates) {
          decisions[update.card_id] = {};
          editedValues[update.card_id] = {};
          for (const [field, val] of Object.entries(update.updates)) {
            decisions[update.card_id][field] = 'accept';
            editedValues[update.card_id][field] = val;
          }
        }
      }
    } catch (e) {
      error = String(e);
    } finally {
      drafting = false;
      draftProgress = '';
    }
  }

  async function applyAccepted() {
    if (!plan) return;
    applying = true;
    error = '';
    try {
      // Build filtered updates: only include accepted fields per card
      const filtered: EnrichmentUpdate[] = allUpdates
        .map(update => {
          const fieldDecisions = decisions[update.card_id] ?? {};
          const edited = editedValues[update.card_id] ?? {};
          const acceptedFields: Record<string, string> = {};
          for (const [field, val] of Object.entries(update.updates)) {
            if (fieldDecisions[field] === 'accept') {
              acceptedFields[field] = edited[field] ?? val;
            }
          }
          if (Object.keys(acceptedFields).length === 0) return null;
          return { ...update, updates: acceptedFields };
        })
        .filter((u): u is EnrichmentUpdate => u !== null);

      const decomposition: PrimitiveDecompositionEntry[] = Object.entries(primitiveDecomposition)
        .map(([primitive_id, weight]) => ({ primitive_id, weight }));
      await enrichmentApply(plan.enrichment_id, filtered, decomposition);
      applied = true;
      appliedEnrichmentId = plan.enrichment_id;
      stage = 'done';
    } catch (e) {
      error = String(e);
    } finally {
      applying = false;
    }
  }

  async function handleUndo() {
    if (!appliedEnrichmentId) return;
    error = '';
    try {
      await enrichmentUndo(appliedEnrichmentId);
      undone = true;
    } catch (e) {
      error = String(e);
    }
  }

  function toggleFieldDecision(cardId: string, field: string) {
    if (!decisions[cardId]) decisions[cardId] = {};
    decisions[cardId][field] = decisions[cardId][field] === 'accept' ? 'reject' : 'accept';
  }

  function acceptAll() {
    for (const update of allUpdates) {
      if (!decisions[update.card_id]) decisions[update.card_id] = {};
      for (const field of Object.keys(update.updates)) {
        decisions[update.card_id][field] = 'accept';
      }
    }
  }

  function rejectAll() {
    for (const update of allUpdates) {
      if (!decisions[update.card_id]) decisions[update.card_id] = {};
      for (const field of Object.keys(update.updates)) {
        decisions[update.card_id][field] = 'reject';
      }
    }
  }

  function fieldLabel(f: string): string {
    switch (f) {
      case 'content': return 'Surface';
      case 'content_known': return 'Known';
      case 'content_learned': return 'Learned';
      case 'content_secret': return 'Secret';
      default: return f;
    }
  }

  function changeTypeBadge(ct: string): { label: string; cls: string } {
    switch (ct) {
      case 'triage': return { label: 'Triage', cls: 'ct-triage' };
      case 'deepen': return { label: 'Deepen', cls: 'ct-deepen' };
      case 'both': return { label: 'Triage + Deepen', cls: 'ct-both' };
      default: return { label: ct, cls: '' };
    }
  }

  function priorityColor(p: number): string {
    if (p > 0.7) return '#c9a55a';
    if (p > 0.4) return '#8ba55a';
    if (p > 0.2) return '#5a8bc9';
    return '#4a4540';
  }

  function getCurrentValue(candidate: EnrichmentCandidate | undefined, field: string): string | null {
    if (!candidate) return null;
    switch (field) {
      case 'content': return candidate.card.content;
      case 'content_known': return candidate.card.content_known;
      case 'content_learned': return candidate.card.content_learned;
      case 'content_secret': return candidate.card.content_secret;
      default: return null;
    }
  }
</script>

<div class="enrich-page">
  <a href="/worlds/{$page.params.wid}/cards" class="back-link" data-sveltekit-reload>&larr; Back to cards</a>
  <h1>Enrich Cards</h1>

  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#if loading}
    <p class="status">Analyzing card tiers...</p>

  {:else if undone}
    <div class="success-banner undo">
      <p>Enrichment reverted. All cards restored to their previous state.</p>
      <button onclick={() => goto(`/worlds/${$page.params.wid}/cards`)}>Back to cards</button>
    </div>

  {:else if stage === 'done' && applied}
    <div class="success-banner">
      <p>Enrichment applied to {acceptedCardCount} card{acceptedCardCount !== 1 ? 's' : ''}.</p>
      <div class="success-actions">
        <button onclick={() => goto(`/worlds/${$page.params.wid}/cards`)}>Back to cards</button>
        <button class="undo-btn" onclick={handleUndo}>Undo all changes</button>
      </div>
    </div>

  {:else if plan && stage === 'plan'}
    <!-- Plan stage: card selection -->
    <div class="plan-summary">
      <p class="summary-stats">
        {plan.total_cards} cards total &mdash;
        <strong>{plan.cards_needing_triage}</strong> need triage,
        <strong>{plan.cards_needing_deepening}</strong> need deepening
      </p>
    </div>

    <div class="select-actions">
      <span class="select-count">{selectedIds.size} selected</span>
      <button onclick={selectAll}>Select all</button>
      <button onclick={selectNone}>Select none</button>
    </div>

    {#each plan.candidates as candidate}
      {@const selected = selectedIds.has(candidate.card.id)}
      <div class="candidate-card" class:selected onclick={() => toggleSelect(candidate.card.id)}>
        <div class="candidate-header">
          <input type="checkbox" checked={selected} onclick={(e: MouseEvent) => { e.stopPropagation(); toggleSelect(candidate.card.id); }} />
          <span class="card-title">{candidate.card.title}</span>
          <span class="card-type-badge">{candidate.card.card_type}</span>
          <div class="priority-bar" style="width: {candidate.enrichment_priority * 60}px; background: {priorityColor(candidate.enrichment_priority)};"></div>
          <span class="priority-score">{(candidate.enrichment_priority * 100).toFixed(0)}%</span>
        </div>
        {#if candidate.priority_reasons.length > 0}
          <p class="priority-reasons">{candidate.priority_reasons.join(' · ')}</p>
        {/if}
      </div>
    {/each}

    <button class="draft-btn" onclick={generateDraft} disabled={drafting || selectedIds.size === 0}>
      {drafting ? draftProgress : `Enrich ${selectedIds.size} card${selectedIds.size !== 1 ? 's' : ''}`}
    </button>

  {:else if plan && stage === 'draft'}
    <!-- Draft stage: review proposed updates -->

    {#if drafting}
      <div class="progress-bar">
        <p class="status">{draftProgress}</p>
      </div>
    {/if}

    {#if allUpdates.length > 0}
      {#if llmTexts.length > 0}
        <div class="llm-reasoning">
          {#each llmTexts as text}
            <div class="reasoning-md">{@html renderMarkdown(text)}</div>
          {/each}
        </div>
      {/if}

      <div class="batch-actions">
        <h2>Proposed Updates ({allUpdates.length})</h2>
        <div class="batch-btns">
          <button onclick={acceptAll}>Accept all</button>
          <button onclick={rejectAll}>Reject all</button>
        </div>
      </div>

      {#each allUpdates as update}
        {@const candidate = plan!.candidates.find(c => c.card.id === update.card_id)}
        {@const ct = changeTypeBadge(update.change_type)}
        <div class="update-card">
          <div class="update-header">
            <div class="update-title-row">
              <span class="card-title">{update.card_title}</span>
              {#if candidate}
                <span class="card-type-badge">{candidate.card.card_type}</span>
              {/if}
              <span class="change-type-badge {ct.cls}">{ct.label}</span>
            </div>
          </div>

          <p class="reasoning">{update.reasoning}</p>

          <!-- Per-field diffs with individual accept/reject -->
          {#each Object.entries(update.updates) as [field, newVal]}
            {@const currentVal = getCurrentValue(candidate, field)}
            {@const fieldDecision = decisions[update.card_id]?.[field] ?? 'accept'}
            <div class="field-diff" class:field-accepted={fieldDecision === 'accept'} class:field-rejected={fieldDecision === 'reject'}>
              <div class="field-header">
                <span class="field-label">{fieldLabel(field)}</span>
                <button class="field-toggle" class:is-accepted={fieldDecision === 'accept'} class:is-rejected={fieldDecision === 'reject'} onclick={() => toggleFieldDecision(update.card_id, field)}>
                  {fieldDecision === 'accept' ? 'Accept' : 'Reject'}
                </button>
              </div>
              <div class="diff-columns">
                <div class="diff-current">
                  <span class="diff-label">Current</span>
                  <p>{currentVal ?? '(empty)'}</p>
                </div>
                <div class="diff-proposed">
                  <span class="diff-label">Proposed {editedValues[update.card_id]?.[field] !== undefined && editedValues[update.card_id][field] !== newVal ? '(edited)' : ''}</span>
                  <textarea
                    class="proposed-edit"
                    disabled={fieldDecision === 'reject'}
                    value={editedValues[update.card_id]?.[field] ?? newVal}
                    oninput={(e) => {
                      if (!editedValues[update.card_id]) editedValues[update.card_id] = {};
                      editedValues[update.card_id][field] = (e.currentTarget as HTMLTextAreaElement).value;
                    }}
                  ></textarea>
                </div>
              </div>
            </div>
          {/each}
        </div>
      {/each}

      {#if !drafting}
        <div class="apply-bar">
          <button class="apply-btn" onclick={applyAccepted} disabled={applying || acceptedFieldCount === 0}>
            {applying ? 'Applying...' : `Apply ${acceptedFieldCount} accepted field${acceptedFieldCount !== 1 ? 's' : ''} across ${acceptedCardCount} card${acceptedCardCount !== 1 ? 's' : ''}`}
          </button>
          <button class="cancel-btn" onclick={() => goto(`/worlds/${$page.params.wid}/cards`)}>Cancel</button>
        </div>
      {/if}
    {:else if !drafting}
      <div class="empty-state">
        <p>No enrichment updates proposed. The selected cards may already have sufficient tier coverage.</p>
        <button onclick={() => { stage = 'plan'; }}>Back to selection</button>
      </div>
    {/if}
  {/if}
</div>

<style>
  .enrich-page { max-width: 720px; }
  h1 { font-size: 1.1rem; font-weight: 500; color: #f0ece4; margin: 0 0 1rem; }
  h2 { font-size: 0.9rem; font-weight: 500; color: #d0ccc5; margin: 0 0 0.75rem; }
  .back-link {
    display: inline-block; color: #8b8680; text-decoration: none; font-size: 0.8rem;
    margin-bottom: 0.75rem;
  }
  .back-link:hover { color: #c9a55a; }
  .error { color: #e85050; font-size: 0.85rem; margin-bottom: 0.5rem; }
  .status { color: #8b8680; font-style: italic; }

  /* Plan stage */
  .plan-summary { margin-bottom: 1rem; }
  .summary-stats { font-size: 0.85rem; color: #8b8680; margin: 0; }
  .summary-stats strong { color: #c9a55a; }

  .select-actions {
    display: flex; align-items: center; gap: 0.5rem; margin-bottom: 0.75rem;
  }
  .select-count { font-size: 0.8rem; color: #8b8680; margin-right: auto; }
  .select-actions button {
    padding: 0.25rem 0.5rem; font-size: 0.7rem; background: #252525;
    border: 1px solid #333; border-radius: 4px; color: #8b8680; cursor: pointer;
  }
  .select-actions button:hover { color: #c9a55a; }

  .candidate-card {
    padding: 0.5rem 0.6rem; margin-bottom: 0.35rem; border-radius: 6px;
    border: 1px solid #2a2a2a; background: #1a1a1a; cursor: pointer;
    transition: border-color 0.2s;
  }
  .candidate-card.selected { border-color: #3a4a2a; background: #1c1e1a; }
  .candidate-card:hover { border-color: #4a3f35; }

  .candidate-header {
    display: flex; align-items: center; gap: 0.5rem;
  }
  .candidate-header input[type="checkbox"] { accent-color: #c9a55a; }
  .card-title { color: #d0ccc5; font-size: 0.9rem; font-weight: 500; }
  .card-type-badge {
    font-size: 0.6rem; text-transform: uppercase; padding: 0.1rem 0.3rem;
    background: #1e1e1e; border-radius: 3px; color: #8b8680; letter-spacing: 0.06em;
  }
  .priority-bar {
    height: 4px; border-radius: 2px; min-width: 4px; margin-left: auto;
  }
  .priority-score { font-size: 0.65rem; color: #6b6560; min-width: 2rem; text-align: right; }

  .priority-reasons {
    font-size: 0.75rem; color: #6b6560; margin: 0.2rem 0 0 1.6rem;
    font-style: italic;
  }

  .draft-btn {
    margin-top: 1rem; padding: 0.5rem 1rem; background: #1e2530;
    border: 1px solid #3a4f6a; border-radius: 6px; color: #7ab0e0;
    font-size: 0.85rem; cursor: pointer; width: 100%;
  }
  .draft-btn:hover { background: #253040; }
  .draft-btn:disabled { opacity: 0.5; cursor: default; }

  /* Draft stage */
  .progress-bar { margin-bottom: 1rem; }

  .llm-reasoning {
    padding: 0.75rem; background: #1e1e22; border: 1px solid #2a2a30;
    border-radius: 6px; margin-bottom: 1rem;
  }
  .reasoning-md { font-size: 0.85rem; color: #a0a0b0; line-height: 1.6; }
  .reasoning-md :global(h1),
  .reasoning-md :global(h2),
  .reasoning-md :global(h3) {
    font-size: 0.9rem; font-weight: 500; color: #c9a55a;
    margin: 0.75rem 0 0.4rem; letter-spacing: 0.02em;
  }
  .reasoning-md :global(h1):first-child,
  .reasoning-md :global(h2):first-child,
  .reasoning-md :global(h3):first-child { margin-top: 0; }
  .reasoning-md :global(p) { margin: 0 0 0.5rem; }
  .reasoning-md :global(p):last-child { margin-bottom: 0; }
  .reasoning-md :global(strong) { color: #d0ccc5; }
  .reasoning-md :global(em) { color: #b8b0a0; }
  .reasoning-md :global(hr) {
    border: 0; border-top: 1px solid #2a2a30; margin: 0.75rem 0;
  }
  .reasoning-md :global(ul),
  .reasoning-md :global(ol) { margin: 0 0 0.5rem; padding-left: 1.2rem; }
  .reasoning-md :global(code) {
    background: #15151a; padding: 0.05rem 0.25rem; border-radius: 3px;
    font-size: 0.78rem; color: #b8b0a0;
  }

  .batch-actions {
    display: flex; align-items: center; justify-content: space-between; margin-bottom: 0.75rem;
  }
  .batch-actions h2 { margin: 0; }
  .batch-btns { display: flex; gap: 0.3rem; }
  .batch-btns button {
    padding: 0.3rem 0.6rem; font-size: 0.7rem; background: #252525;
    border: 1px solid #333; border-radius: 4px; color: #8b8680; cursor: pointer;
  }
  .batch-btns button:hover { color: #c9a55a; border-color: #4a3f35; }

  .update-card {
    padding: 0.75rem; margin-bottom: 0.75rem; border-radius: 6px;
    border: 1px solid #333; background: #1a1a1a;
  }

  .update-header {
    display: flex; align-items: center; justify-content: space-between; margin-bottom: 0.4rem;
  }
  .update-title-row { display: flex; align-items: center; gap: 0.5rem; flex-wrap: wrap; }

  .change-type-badge {
    font-size: 0.6rem; padding: 0.1rem 0.4rem; border-radius: 3px;
    letter-spacing: 0.05em; text-transform: uppercase;
  }
  .ct-triage { color: #c9a55a; background: #2a2518; }
  .ct-deepen { color: #5a8bc9; background: #1e2530; }
  .ct-both { color: #a070c9; background: #251e2a; }

  .reasoning {
    font-size: 0.8rem; color: #8b8680; margin: 0 0 0.5rem;
    font-style: italic; line-height: 1.5;
  }

  .field-diff {
    margin-top: 0.5rem; padding: 0.4rem; border-radius: 4px;
    border: 1px solid transparent; transition: border-color 0.2s, opacity 0.2s;
  }
  .field-diff.field-accepted { border-color: #2a3a2a; }
  .field-diff.field-rejected { border-color: #3a2a2a; opacity: 0.5; }

  .field-header {
    display: flex; align-items: center; justify-content: space-between;
    margin-bottom: 0.3rem;
  }
  .field-label {
    font-size: 0.65rem; text-transform: uppercase; letter-spacing: 0.08em;
    color: #8b8680;
  }
  .field-toggle {
    padding: 0.15rem 0.4rem; font-size: 0.6rem; border-radius: 3px;
    border: 1px solid #333; cursor: pointer; background: #252525; color: #8b8680;
  }
  .field-toggle.is-accepted { color: #8ba55a; border-color: #3a4a2a; }
  .field-toggle.is-rejected { color: #c97070; border-color: #3a2a2a; }

  .diff-columns {
    display: grid; grid-template-columns: 1fr 1fr; gap: 0.5rem;
  }
  .diff-current {
    padding: 0.5rem; background: #1e1e1e; border: 1px solid #2a2a2a;
    border-radius: 4px; font-size: 0.8rem;
  }
  .diff-proposed {
    padding: 0.5rem; background: #1e2a1e; border: 1px solid #2a3a2a;
    border-radius: 4px; font-size: 0.8rem;
  }
  .diff-label {
    font-size: 0.6rem; text-transform: uppercase; letter-spacing: 0.08em;
    color: #6b6560; display: block; margin-bottom: 0.25rem;
  }
  .diff-columns p { margin: 0; color: #c0bab0; line-height: 1.6; }
  /* Fill the diff-proposed box edge-to-edge; auto-size to content where supported. */
  .diff-proposed { padding: 0; }
  .proposed-edit {
    display: block; width: 100%; min-height: 6rem; resize: vertical;
    field-sizing: content;
    background: transparent; border: 0; outline: none;
    color: #c0bab0; font: inherit; font-size: 0.8rem; line-height: 1.6;
    padding: 0.5rem; margin: 0; box-sizing: border-box;
    border-radius: 4px;
  }
  .proposed-edit:focus { background: #1a2418; box-shadow: inset 0 0 0 1px #4a6a4a; }
  .proposed-edit:disabled { color: #6b6560; cursor: not-allowed; }
  .diff-proposed .diff-label {
    display: block; padding: 0.4rem 0.5rem 0; margin-bottom: 0;
  }

  .apply-bar {
    display: flex; gap: 0.5rem; margin-top: 1rem; padding-top: 1rem;
    border-top: 1px solid #2a2a2a;
  }
  .apply-btn {
    flex: 1; padding: 0.5rem; background: #1e2530; border: 1px solid #3a4f6a;
    border-radius: 6px; color: #7ab0e0; font-size: 0.85rem; cursor: pointer;
  }
  .apply-btn:hover { background: #253040; }
  .apply-btn:disabled { opacity: 0.4; cursor: default; }
  .cancel-btn {
    padding: 0.5rem 1rem; background: #252525; border: 1px solid #333;
    border-radius: 6px; color: #8b8680; font-size: 0.85rem; cursor: pointer;
  }
  .cancel-btn:hover { color: #c9a55a; border-color: #4a3f35; }

  /* Success states */
  .success-banner {
    padding: 0.75rem 1rem; background: #1e2a1e; border: 1px solid #3a4a3a;
    border-radius: 6px; margin-bottom: 1rem;
  }
  .success-banner.undo { background: #1e1e2a; border-color: #3a3a4a; }
  .success-banner p { margin: 0 0 0.5rem; color: #a0c8a0; font-size: 0.9rem; }
  .success-actions { display: flex; gap: 0.4rem; }
  .success-banner button {
    padding: 0.35rem 0.7rem; background: #252525; border: 1px solid #333;
    border-radius: 4px; color: #8b8680; font-size: 0.8rem; cursor: pointer;
  }
  .success-banner button:hover { color: #c9a55a; border-color: #4a3f35; }
  .undo-btn { color: #c97070 !important; border-color: #3a2a2a !important; }

  .empty-state {
    padding: 1.5rem; text-align: center; color: #6b6560;
  }
  .empty-state p { margin: 0 0 0.75rem; font-size: 0.9rem; }
  .empty-state button {
    padding: 0.4rem 0.8rem; background: #252525; border: 1px solid #333;
    border-radius: 6px; color: #8b8680; font-size: 0.8rem; cursor: pointer;
  }
  .empty-state button:hover { color: #c9a55a; }
</style>
