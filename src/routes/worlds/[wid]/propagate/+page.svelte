<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/stores';
  import { goto } from '$app/navigation';
  import { propagationPlan, propagationDraft, propagationApply, propagationUndo } from '$lib/tauri';
  import type { PropagationPlan, PropagationDraft, PropagationUpdate, AffectedCard } from '$lib/tauri';

  // --- State ---

  let plan = $state<PropagationPlan | null>(null);
  let draft = $state<PropagationDraft | null>(null);
  let decisions = $state<Record<string, 'accept' | 'reject'>>({});
  let loading = $state(false);
  let drafting = $state(false);
  let applying = $state(false);
  let applied = $state(false);
  let appliedPropagationId = $state<string | null>(null);
  let undone = $state(false);
  let error = $state('');

  let acceptedCount = $derived(
    Object.values(decisions).filter(d => d === 'accept').length
  );

  // --- Load plan on mount ---

  onMount(async () => {
    const params = new URLSearchParams(window.location.search);
    const cardId = params.get('cardId');
    const field = params.get('field');
    const oldValue = params.get('oldValue');
    const newValue = params.get('newValue');

    if (!cardId || !field) {
      error = 'Missing cardId or field in query parameters.';
      return;
    }

    loading = true;
    try {
      plan = await propagationPlan(cardId, field, oldValue, newValue);
      // Initialize all decisions to 'accept'
      for (const affected of plan.affected_cards) {
        decisions[affected.card.id] = 'accept';
      }
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  });

  // --- Actions ---

  async function generateDraft() {
    if (!plan) return;
    drafting = true;
    error = '';
    try {
      draft = await propagationDraft(plan);
      // Re-initialize decisions for cards that have updates
      decisions = {};
      for (const update of draft.proposed_updates) {
        decisions[update.card_id] = 'accept';
      }
    } catch (e) {
      error = String(e);
    } finally {
      drafting = false;
    }
  }

  async function applyAccepted() {
    if (!draft || !plan) return;
    applying = true;
    error = '';
    try {
      const accepted = draft.proposed_updates.filter(u => decisions[u.card_id] === 'accept');
      await propagationApply(plan.propagation_id, accepted);
      applied = true;
      appliedPropagationId = plan.propagation_id;
    } catch (e) {
      error = String(e);
    } finally {
      applying = false;
    }
  }

  async function handleUndo() {
    if (!appliedPropagationId) return;
    error = '';
    try {
      await propagationUndo(appliedPropagationId);
      undone = true;
    } catch (e) {
      error = String(e);
    }
  }

  function toggleDecision(cardId: string) {
    decisions[cardId] = decisions[cardId] === 'accept' ? 'reject' : 'accept';
  }

  function acceptAll() {
    if (!draft) return;
    for (const u of draft.proposed_updates) { decisions[u.card_id] = 'accept'; }
  }

  function rejectAll() {
    if (!draft) return;
    for (const u of draft.proposed_updates) { decisions[u.card_id] = 'reject'; }
  }

  function mutabilityLabel(m: string): string {
    switch (m) {
      case 'Untouched': return 'All layers editable';
      case 'SurfaceFrozen': return 'Surface frozen';
      case 'LearnedFrozen': return 'Secret only';
      default: return m;
    }
  }

  function fieldLabel(f: string): string {
    switch (f) {
      case 'content': return 'Surface';
      case 'content_learned': return 'Learned';
      case 'content_secret': return 'Secret';
      default: return f;
    }
  }

  function pathDescription(affected: AffectedCard): string {
    return affected.edge_path
      .map(h => `${h.from_title} \u2014[${h.edge_type}]\u2192 ${h.to_title}`)
      .join(' \u2192 ');
  }
</script>

<div class="propagation-page">
  <a href="/worlds/{$page.params.wid}/cards" class="back-link">&larr; Back to cards</a>
  <h1>Coherence Propagation</h1>

  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#if loading}
    <p class="status">Analyzing downstream effects...</p>

  {:else if undone}
    <div class="success-banner undo">
      <p>Propagation reverted. All cards restored to their previous state.</p>
      <button onclick={() => goto(`/worlds/${$page.params.wid}/cards`)}>Back to cards</button>
    </div>

  {:else if applied}
    <div class="success-banner">
      <p>Propagation applied successfully.</p>
      <div class="success-actions">
        <button onclick={() => goto(`/worlds/${$page.params.wid}/cards`)}>Back to cards</button>
        <button class="undo-btn" onclick={handleUndo}>Undo all changes</button>
      </div>
    </div>

  {:else if plan}
    <!-- Trigger change summary -->
    <div class="trigger-summary">
      <h2>The Change</h2>
      <p class="trigger-card">{plan.trigger_card_title} &mdash; <span class="field-name">{fieldLabel(plan.trigger_field)}</span></p>
      <div class="diff-box">
        <div class="diff-old">
          <span class="diff-label">Before</span>
          <p>{plan.old_value ?? '(empty)'}</p>
        </div>
        <div class="diff-new">
          <span class="diff-label">After</span>
          <p>{plan.new_value ?? '(empty)'}</p>
        </div>
      </div>
    </div>

    {#if plan.affected_cards.length === 0}
      <div class="empty-state">
        <p>No downstream cards need updating. All reachable cards are either fully constrained by session history or unreachable via propagation edges.</p>
        <button onclick={() => goto(`/worlds/${$page.params.wid}/cards/${plan!.trigger_card_id}`)}>Back to card</button>
      </div>

    {:else if !draft}
      <!-- Pre-draft: show plan overview -->
      <div class="plan-overview">
        <h2>Affected Cards ({plan.affected_cards.length})</h2>
        {#each plan.affected_cards as affected}
          <div class="affected-card-preview">
            <div class="card-header-row">
              <span class="card-title">{affected.card.title}</span>
              <span class="card-type-badge">{affected.card.card_type}</span>
              <span class="mutability-badge" class:untouched={affected.mutability === 'Untouched'} class:surface-frozen={affected.mutability === 'SurfaceFrozen'} class:learned-frozen={affected.mutability === 'LearnedFrozen'}>
                {mutabilityLabel(affected.mutability)}
              </span>
              <span class="distance-badge">{affected.graph_distance} hop{affected.graph_distance !== 1 ? 's' : ''}</span>
            </div>
            <p class="edge-path">{pathDescription(affected)}</p>
          </div>
        {/each}
        <button class="draft-btn" onclick={generateDraft} disabled={drafting}>
          {drafting ? 'Generating draft updates...' : `Generate draft updates for ${plan.affected_cards.length} card${plan.affected_cards.length !== 1 ? 's' : ''}`}
        </button>
      </div>

    {:else}
      <!-- Post-draft: show proposed updates for review -->
      <div class="draft-review">
        {#if draft.llm_text}
          <div class="llm-reasoning">
            <p>{draft.llm_text}</p>
          </div>
        {/if}

        {#if draft.proposed_updates.length === 0}
          <div class="empty-state">
            <p>The model found no inconsistencies to fix. All downstream cards are already coherent with the change.</p>
            <button onclick={() => goto(`/worlds/${$page.params.wid}/cards/${plan!.trigger_card_id}`)}>Back to card</button>
          </div>
        {:else}
          <div class="batch-actions">
            <h2>Proposed Updates ({draft.proposed_updates.length})</h2>
            <div class="batch-btns">
              <button onclick={acceptAll}>Accept all</button>
              <button onclick={rejectAll}>Reject all</button>
            </div>
          </div>

          {#each draft.proposed_updates as update}
            {@const affected = plan!.affected_cards.find(a => a.card.id === update.card_id)}
            {@const decision = decisions[update.card_id] ?? 'accept'}
            <div class="update-card" class:accepted={decision === 'accept'} class:rejected={decision === 'reject'}>
              <div class="update-header">
                <div class="update-title-row">
                  <span class="card-title">{update.card_title}</span>
                  {#if affected}
                    <span class="card-type-badge">{affected.card.card_type}</span>
                    <span class="mutability-badge" class:untouched={affected.mutability === 'Untouched'} class:surface-frozen={affected.mutability === 'SurfaceFrozen'} class:learned-frozen={affected.mutability === 'LearnedFrozen'}>
                      {mutabilityLabel(affected.mutability)}
                    </span>
                  {/if}
                </div>
                <button class="toggle-btn" class:is-accepted={decision === 'accept'} class:is-rejected={decision === 'reject'} onclick={() => toggleDecision(update.card_id)}>
                  {decision === 'accept' ? 'Accepted' : 'Rejected'}
                </button>
              </div>

              {#if affected}
                <p class="edge-path">{pathDescription(affected)}</p>
              {/if}

              <p class="reasoning">{update.reasoning}</p>

              <!-- Show diffs per field -->
              {#each Object.entries(update.updates) as [field, newVal]}
                {@const currentVal = affected ? (field === 'content' ? affected.card.content : field === 'content_learned' ? affected.card.content_learned : affected.card.content_secret) : null}
                <div class="field-diff">
                  <span class="field-label">{fieldLabel(field)}</span>
                  <div class="diff-columns">
                    <div class="diff-current">
                      <span class="diff-label">Current</span>
                      <p>{currentVal ?? '(empty)'}</p>
                    </div>
                    <div class="diff-proposed">
                      <span class="diff-label">Proposed</span>
                      <p>{newVal}</p>
                    </div>
                  </div>
                </div>
              {/each}
            </div>
          {/each}

          <div class="apply-bar">
            <button class="apply-btn" onclick={applyAccepted} disabled={applying || acceptedCount === 0}>
              {applying ? 'Applying...' : `Apply ${acceptedCount} accepted update${acceptedCount !== 1 ? 's' : ''}`}
            </button>
            <button class="cancel-btn" onclick={() => goto(`/worlds/${$page.params.wid}/cards/${plan!.trigger_card_id}`)}>Cancel</button>
          </div>
        {/if}
      </div>
    {/if}
  {/if}
</div>

<style>
  .propagation-page { max-width: 640px; }
  h1 { font-size: 1.1rem; font-weight: 500; color: #f0ece4; margin: 0 0 1rem; }
  h2 { font-size: 0.9rem; font-weight: 500; color: #d0ccc5; margin: 0 0 0.75rem; }
  .back-link {
    display: inline-block; color: #8b8680; text-decoration: none; font-size: 0.8rem;
    margin-bottom: 0.75rem;
  }
  .back-link:hover { color: #c9a55a; }
  .error { color: #e85050; font-size: 0.85rem; margin-bottom: 0.5rem; }
  .status { color: #8b8680; font-style: italic; }

  /* Trigger summary */
  .trigger-summary { margin-bottom: 1.5rem; }
  .trigger-card {
    font-size: 0.95rem; color: #d0ccc5; margin: 0 0 0.75rem;
  }
  .field-name { color: #8b8680; font-style: italic; }

  .diff-box {
    display: grid; grid-template-columns: 1fr 1fr; gap: 0.5rem;
  }
  .diff-old, .diff-new {
    padding: 0.6rem; border-radius: 6px; font-size: 0.85rem;
  }
  .diff-old { background: #2a1e1e; border: 1px solid #3a2a2a; }
  .diff-new { background: #1e2a1e; border: 1px solid #2a3a2a; }
  .diff-label {
    font-size: 0.65rem; text-transform: uppercase; letter-spacing: 0.08em;
    color: #6b6560; display: block; margin-bottom: 0.3rem;
  }
  .diff-box p, .diff-columns p { margin: 0; color: #c0bab0; line-height: 1.6; }

  /* Plan overview */
  .plan-overview { margin-bottom: 1rem; }
  .affected-card-preview {
    padding: 0.6rem 0; border-bottom: 1px solid #222;
  }
  .card-header-row {
    display: flex; align-items: center; gap: 0.5rem; flex-wrap: wrap;
  }
  .card-title { color: #d0ccc5; font-size: 0.9rem; font-weight: 500; }
  .card-type-badge {
    font-size: 0.6rem; text-transform: uppercase; padding: 0.1rem 0.3rem;
    background: #1e1e1e; border-radius: 3px; color: #8b8680; letter-spacing: 0.06em;
  }
  .mutability-badge {
    font-size: 0.6rem; padding: 0.1rem 0.35rem; border-radius: 3px;
    letter-spacing: 0.05em;
  }
  .mutability-badge.untouched { color: #8ba55a; background: #1e2518; }
  .mutability-badge.surface-frozen { color: #c9a55a; background: #2a2518; }
  .mutability-badge.learned-frozen { color: #c97070; background: #2a1e1e; }
  .distance-badge {
    font-size: 0.6rem; color: #5a5550; margin-left: auto;
  }
  .edge-path {
    font-size: 0.75rem; color: #6b6560; margin: 0.25rem 0 0; font-style: italic;
  }

  .draft-btn {
    margin-top: 1rem; padding: 0.5rem 1rem; background: #2a3520;
    border: 1px solid #4a5a3a; border-radius: 6px; color: #c9d88a;
    font-size: 0.85rem; cursor: pointer; width: 100%;
  }
  .draft-btn:hover { background: #354528; }
  .draft-btn:disabled { opacity: 0.5; cursor: default; }

  /* Draft review */
  .llm-reasoning {
    padding: 0.75rem; background: #1e1e22; border: 1px solid #2a2a30;
    border-radius: 6px; margin-bottom: 1rem;
  }
  .llm-reasoning p { margin: 0; font-size: 0.85rem; color: #a0a0b0; line-height: 1.6; }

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
    border: 1px solid #333; background: #1a1a1a; transition: border-color 0.2s, opacity 0.2s;
  }
  .update-card.accepted { border-color: #3a4a2a; }
  .update-card.rejected { border-color: #3a2a2a; opacity: 0.5; }

  .update-header {
    display: flex; align-items: center; justify-content: space-between; margin-bottom: 0.5rem;
  }
  .update-title-row { display: flex; align-items: center; gap: 0.5rem; flex-wrap: wrap; }
  .toggle-btn {
    padding: 0.25rem 0.6rem; font-size: 0.7rem; border-radius: 4px;
    border: 1px solid #333; cursor: pointer; background: #252525; color: #8b8680;
  }
  .toggle-btn.is-accepted { color: #8ba55a; border-color: #3a4a2a; }
  .toggle-btn.is-rejected { color: #c97070; border-color: #3a2a2a; }
  .toggle-btn:hover { opacity: 0.8; }

  .reasoning {
    font-size: 0.8rem; color: #8b8680; margin: 0.25rem 0 0.5rem;
    font-style: italic; line-height: 1.5;
  }

  .field-diff { margin-top: 0.5rem; }
  .field-label {
    font-size: 0.65rem; text-transform: uppercase; letter-spacing: 0.08em;
    color: #8b8680; margin-bottom: 0.3rem; display: block;
  }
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

  .apply-bar {
    display: flex; gap: 0.5rem; margin-top: 1rem; padding-top: 1rem;
    border-top: 1px solid #2a2a2a;
  }
  .apply-btn {
    flex: 1; padding: 0.5rem; background: #2a3520; border: 1px solid #4a5a3a;
    border-radius: 6px; color: #c9d88a; font-size: 0.85rem; cursor: pointer;
  }
  .apply-btn:hover { background: #354528; }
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
  .undo-btn:hover { border-color: #5a3a3a !important; }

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
