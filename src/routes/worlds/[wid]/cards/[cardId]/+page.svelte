<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/stores';
  import { goto } from '$app/navigation';
  import { getWorldCard, updateWorldCard, deleteWorldCard, listEdgesForCard, listWorldCards, toggleLearnedVisible, getCardBreadcrumb, listCharacters, getKnownVisibility, setKnownVisibility, setCardAnchor } from '$lib/tauri';
  import type { WorldCard, WorldEdge, BreadcrumbItem, PlayerCharacter } from '$lib/tauri';
  import LinkedContent from '$lib/components/LinkedContent.svelte';

  let card = $state<WorldCard | null>(null);
  let cardEdges = $state<WorldEdge[]>([]);
  let allCards = $state<WorldCard[]>([]);
  let breadcrumb = $state<BreadcrumbItem[]>([]);
  let editing = $state(false);
  let editTitle = $state('');
  let editContent = $state('');
  let editKnown = $state('');
  let editLearned = $state('');
  let editSecret = $state('');
  let editLearnedVisible = $state(false);
  let editType = $state('');
  let editLayer = $state('');
  let error = $state('');
  let propagationPrompt = $state<{ count: number; field: string; oldValue: string | null; newValue: string | null } | null>(null);
  let approvedCharacters = $state<PlayerCharacter[]>([]);
  let knownVisibleIds = $state<Set<string>>(new Set());

  onMount(async () => {
    try {
      const cardId = $page.params.cardId ?? '';
      const [c, edges, cards, crumbs, chars, visIds] = await Promise.all([
        getWorldCard(cardId),
        listEdgesForCard(cardId),
        listWorldCards(),
        getCardBreadcrumb(cardId),
        listCharacters(),
        getKnownVisibility(cardId),
      ]);
      card = c;
      cardEdges = edges;
      allCards = cards;
      breadcrumb = crumbs;
      approvedCharacters = chars.filter(ch => ch.status === 'approved');
      knownVisibleIds = new Set(visIds);
      if (c) {
        syncEditFields(c);
      }
    } catch (e) {
      error = String(e);
    }
  });

  function syncEditFields(c: WorldCard) {
    editTitle = c.title;
    editContent = c.content;
    editKnown = c.content_known ?? '';
    editLearned = c.content_learned ?? '';
    editSecret = c.content_secret ?? '';
    editLearnedVisible = c.learned_visible;
    editType = c.card_type;
    editLayer = c.axis_layer ?? '';
  }

  function startEdit() {
    if (card) syncEditFields(card);
    editing = true;
  }

  async function saveEdit() {
    if (!card || !editTitle.trim()) return;
    error = '';
    propagationPrompt = null;
    try {
      // Snapshot pre-edit content for change detection
      const preContent = card.content;
      const preLearned = card.content_learned;
      const preSecret = card.content_secret;

      card = await updateWorldCard(
        card.id, editTitle.trim(), editContent.trim(),
        editKnown.trim() || null, editLearned.trim() || null, editSecret.trim() || null,
        editLearnedVisible, editType, editLayer || null,
      );
      editing = false;

      // Detect which content field changed (pick the most significant one)
      let changedField: string | null = null;
      let oldValue: string | null = null;
      let newValue: string | null = null;
      if (editSecret.trim() !== (preSecret ?? '')) {
        changedField = 'content_secret'; oldValue = preSecret; newValue = editSecret.trim() || null;
      } else if (editLearned.trim() !== (preLearned ?? '')) {
        changedField = 'content_learned'; oldValue = preLearned; newValue = editLearned.trim() || null;
      } else if (editContent.trim() !== preContent) {
        changedField = 'content'; oldValue = preContent; newValue = editContent.trim();
      }

      // Check for propagation-eligible edges
      if (changedField) {
        const propagatingEdges = cardEdges.filter(e => e.propagates);
        if (propagatingEdges.length > 0) {
          // Count unique connected cards
          const connectedIds = new Set(propagatingEdges.map(e =>
            e.source_id === card!.id ? e.target_id : e.source_id
          ));
          propagationPrompt = { count: connectedIds.size, field: changedField, oldValue, newValue };
        }
      }
    } catch (e) {
      error = String(e);
    }
  }

  async function handleToggleKnownVisibility(characterId: string) {
    if (!card) return;
    const previous = knownVisibleIds;
    const updated = new Set(previous);
    if (updated.has(characterId)) {
      updated.delete(characterId);
    } else {
      updated.add(characterId);
    }
    // Optimistic update — next rapid click reads the already-toggled set
    knownVisibleIds = updated;
    try {
      await setKnownVisibility(card.id, [...updated]);
    } catch (e) {
      knownVisibleIds = previous;
      error = String(e);
    }
  }

  async function handleToggleLearned() {
    if (!card) return;
    try {
      const newVal = !card.learned_visible;
      await toggleLearnedVisible(card.id, newVal);
      card = { ...card, learned_visible: newVal };
    } catch (e) {
      error = String(e);
    }
  }

  async function handleToggleAnchor() {
    if (!card) return;
    const newVal = !card.is_anchor;
    try {
      await setCardAnchor(card.id, newVal);
      card = { ...card, is_anchor: newVal };
    } catch (e) {
      error = String(e);
    }
  }

  async function handleDelete() {
    if (!card) return;
    if (!confirm('Delete this card? This will also remove all its connections.')) return;
    try {
      const campaignId = $page.params.wid;
      await deleteWorldCard(card.id);
      goto(`/worlds/${campaignId}/cards`);
    } catch (e) {
      error = String(e);
    }
  }

  function cardTitle(id: string): string {
    return allCards.find(c => c.id === id)?.title ?? id.slice(0, 8);
  }
</script>

<div class="card-detail">
  {#if error}
    <p class="error">{error}</p>
  {/if}
  {#if propagationPrompt && card}
    <div class="propagation-banner">
      <p>This card has <strong>{propagationPrompt.count}</strong> connected card{propagationPrompt.count !== 1 ? 's' : ''} that may need updating.</p>
      <div class="banner-actions">
        <button class="propagate-btn" onclick={() => {
          const p = propagationPrompt!;
          const params = new URLSearchParams({
            cardId: card!.id,
            field: p.field,
            ...(p.oldValue != null ? { oldValue: p.oldValue } : {}),
            ...(p.newValue != null ? { newValue: p.newValue } : {}),
          });
          goto(`/worlds/${$page.params.wid}/propagate?${params.toString()}`);
        }}>Check downstream effects</button>
        <button class="dismiss-btn" onclick={() => { propagationPrompt = null; }}>Dismiss</button>
      </div>
    </div>
  {/if}

  {#if !card}
    <p class="loading">Loading...</p>
  {:else if editing}
    <!-- Edit mode -->
    <div class="edit-form">
      <div class="form-row">
        <select bind:value={editType}>
          <option value="faction">Faction</option>
          <option value="npc">NPC</option>
          <option value="location">Location</option>
          <option value="item">Item / Object</option>
          <option value="tension">Tension</option>
          <option value="history">History</option>
          <option value="theme">Theme</option>
        </select>
        <select bind:value={editLayer}>
          <option value="">No layer</option>
          <option value="above">Above</option>
          <option value="here">Here</option>
          <option value="below">Below</option>
        </select>
      </div>
      <input type="text" bind:value={editTitle} placeholder="Title" />

      <span class="layer-label">Surface <span class="layer-hint">visible to everyone</span></span>
      <textarea bind:value={editContent} rows={4} placeholder="What's publicly known..."></textarea>

      <span class="layer-label">Known <span class="layer-hint">per-character — GM assigns who sees this</span></span>
      <textarea bind:value={editKnown} rows={3} placeholder="What specific characters have discovered..."></textarea>

      <span class="layer-label">Learned <span class="layer-hint">GM-controlled party context</span></span>
      <textarea bind:value={editLearned} rows={3} placeholder="Deeper context earned through play..."></textarea>

      <span class="layer-label">Secret <span class="layer-hint">GM only — never shown to players</span></span>
      <textarea bind:value={editSecret} rows={3} placeholder="Hidden truths, plot hooks..."></textarea>

      <label class="checkbox-row">
        <input type="checkbox" bind:checked={editLearnedVisible} />
        <span>Learned content visible to party</span>
      </label>

      <div class="form-actions">
        <button onclick={() => { editing = false; }}>Cancel</button>
        <button class="save-btn" onclick={saveEdit} disabled={!editTitle.trim()}>Save</button>
      </div>
    </div>
  {:else}
    <!-- Breadcrumb -->
    {#if breadcrumb.length > 1}
      <nav class="breadcrumb">
        {#each breadcrumb as crumb, i}
          {#if i > 0}<span class="crumb-sep">&rsaquo;</span>{/if}
          {#if i < breadcrumb.length - 1}
            <a href="/worlds/{$page.params.wid}/cards/{crumb.id}" class="crumb-link">{crumb.title}</a>
          {:else}
            <span class="crumb-current">{crumb.title}</span>
          {/if}
        {/each}
      </nav>
    {/if}

    <!-- View mode -->
    <div class="card-header">
      <span class="card-type">{card.card_type}</span>
      {#if card.axis_layer}
        <span class="card-layer">{card.axis_layer}</span>
      {/if}
      <div class="header-actions">
        {#if card.status === 'accepted'}
          <button
            class="anchor-btn"
            class:active={card.is_anchor}
            onclick={handleToggleAnchor}
            title={card.is_anchor
              ? 'Anchor — informs primitive derivation and grounds every enrichment batch. Click to unflag.'
              : 'Mark as anchor — flag this card as load-bearing for the world\'s spirit.'}
          >
            {card.is_anchor ? '★ Anchor' : '☆ Mark as anchor'}
          </button>
        {/if}
        <button onclick={startEdit}>Edit</button>
        <button class="del-btn" onclick={handleDelete}>Delete</button>
      </div>
    </div>

    <h2>{card.title}</h2>

    <!-- Surface content (always shown, with inline entity links) -->
    <div class="content-layer">
      <p class="content"><LinkedContent text={card.content} /></p>
    </div>

    <!-- Known content (per-character) -->
    {#if card.content_known}
      <div class="content-layer known">
        <div class="layer-header">
          <span class="layer-badge known-badge">Known</span>
        </div>
        <p class="content"><LinkedContent text={card.content_known} /></p>
        {#if approvedCharacters.length > 0}
          <div class="known-visibility">
            <span class="vis-label">Visible to:</span>
            {#each approvedCharacters as char}
              <label class="vis-checkbox">
                <input type="checkbox" checked={knownVisibleIds.has(char.id)} onchange={() => handleToggleKnownVisibility(char.id)} />
                <span>{char.concept ?? char.player_name}</span>
              </label>
            {/each}
          </div>
        {/if}
      </div>
    {/if}

    <!-- Learned content -->
    {#if card.content_learned}
      <div class="content-layer learned">
        <div class="layer-header">
          <span class="layer-badge learned-badge">Learned</span>
          <button class="vis-toggle" onclick={handleToggleLearned} title={card.learned_visible ? 'Visible to party — click to hide' : 'Hidden from party — click to reveal'}>
            {card.learned_visible ? '👁' : '👁‍🗨'}
          </button>
        </div>
        <p class="content"><LinkedContent text={card.content_learned} /></p>
      </div>
    {/if}

    <!-- Secret content -->
    {#if card.content_secret}
      <div class="content-layer secret">
        <div class="layer-header">
          <span class="layer-badge secret-badge">Secret</span>
        </div>
        <p class="content"><LinkedContent text={card.content_secret} /></p>
      </div>
    {/if}

    {#if card.seed_resonance != null}
      <div class="resonance">
        <span class="res-label">Seed Resonance</span>
        <span class="res-score" class:pos={card.seed_resonance > 0.2} class:neg={card.seed_resonance < -0.2}>
          {card.seed_resonance > 0 ? '+' : ''}{card.seed_resonance.toFixed(2)}
        </span>
        {#if card.seed_resonance_note}
          <p class="res-note">{card.seed_resonance_note}</p>
        {/if}
      </div>
    {/if}

    <!-- Connections -->
    {#if cardEdges.length > 0}
      <div class="connections">
        <h3>Connections</h3>
        {#each cardEdges as edge}
          {@const otherId = edge.source_id === card.id ? edge.target_id : edge.source_id}
          <div class="edge-row">
            <span class="edge-type">{edge.edge_type}</span>
            <a href="/worlds/{$page.params.wid}/cards/{otherId}" class="edge-target">
              {cardTitle(otherId)}
            </a>
            {#if edge.label}
              <span class="edge-label">{edge.label}</span>
            {/if}
          </div>
        {/each}
      </div>
    {:else}
      <p class="no-connections">No connections to other cards.</p>
    {/if}

    <div class="meta">
      <span>Source: {card.source}</span>
      <span>Created: {new Date(card.created_at).toLocaleDateString()}</span>
    </div>
  {/if}
</div>

<style>
  .card-detail { max-width: 560px; }
  .loading { text-align: center; color: #6b6560; }
  .error { color: #e85050; font-size: 0.85rem; margin-bottom: 0.5rem; }

  .breadcrumb {
    display: flex; align-items: center; gap: 0.3rem; margin-bottom: 0.75rem;
    font-size: 0.75rem; flex-wrap: wrap;
  }
  .crumb-link { color: #8b8680; text-decoration: none; }
  .crumb-link:hover { color: #c9a55a; }
  .crumb-sep { color: #5a5550; }
  .crumb-current { color: #d0ccc5; }

  .card-header {
    display: flex; align-items: center; gap: 0.5rem; margin-bottom: 0.5rem;
  }
  .card-type {
    font-size: 0.7rem; text-transform: uppercase; letter-spacing: 0.08em;
    color: #8b8680; padding: 0.15rem 0.4rem; background: #1e1e1e; border-radius: 3px;
  }
  .card-layer { font-size: 0.7rem; color: #6b6560; }
  .header-actions { margin-left: auto; display: flex; gap: 0.3rem; }
  .header-actions button {
    padding: 0.3rem 0.6rem; font-size: 0.75rem; background: #252525;
    border: 1px solid #333; border-radius: 4px; color: #8b8680; cursor: pointer;
  }
  .header-actions button:hover { color: #c9a55a; border-color: #4a3f35; }
  .anchor-btn.active {
    color: #c9a55a !important; border-color: #6a5a2a !important; background: #1c1a16 !important;
  }
  .del-btn { color: #6b6560 !important; }
  .del-btn:hover { color: #e85050 !important; }

  h2 { font-size: 1.2rem; font-weight: 500; color: #f0ece4; margin: 0 0 0.75rem; }
  .content { color: #d0ccc5; line-height: 1.7; font-size: 0.95rem; margin: 0; }

  /* Content layers */
  .content-layer { margin-bottom: 0.75rem; }
  .content-layer.learned {
    padding: 0.75rem; background: #1e2318; border: 1px solid #2e3520;
    border-radius: 6px; margin-top: 0.75rem;
  }
  .content-layer.secret {
    padding: 0.75rem; background: #231e1e; border: 1px solid #352a2a;
    border-radius: 6px; margin-top: 0.75rem;
  }
  .layer-header {
    display: flex; align-items: center; gap: 0.5rem; margin-bottom: 0.4rem;
  }
  .layer-badge {
    font-size: 0.6rem; text-transform: uppercase; letter-spacing: 0.08em;
    padding: 0.1rem 0.35rem; border-radius: 3px;
  }
  .known-badge { color: #5a8bc9; background: #1e2530; }
  .learned-badge { color: #8ba55a; background: #252e18; }
  .secret-badge { color: #c97070; background: #2e1e1e; }
  .vis-toggle {
    background: none; border: none; font-size: 0.85rem; cursor: pointer;
    padding: 0.1rem 0.3rem; border-radius: 3px; opacity: 0.7;
  }
  .vis-toggle:hover { opacity: 1; background: #2a2a2a; }

  .known-visibility {
    margin-top: 0.6rem; padding-top: 0.5rem; border-top: 1px solid #2a3550;
  }
  .vis-label {
    font-size: 0.65rem; text-transform: uppercase; letter-spacing: 0.06em;
    color: #5a7aaa; display: block; margin-bottom: 0.3rem;
  }
  .vis-checkbox {
    display: flex; align-items: center; gap: 0.4rem;
    font-size: 0.8rem; color: #a8a4a0; cursor: pointer;
    padding: 0.15rem 0;
  }
  .vis-checkbox input[type="checkbox"] {
    accent-color: #5a8bc9;
  }

  .resonance {
    margin-top: 1.5rem; padding: 0.8rem; background: #1e1e1e;
    border: 1px solid #2a2a2a; border-radius: 6px;
  }
  .res-label { font-size: 0.7rem; text-transform: uppercase; letter-spacing: 0.08em; color: #6b6560; }
  .res-score {
    font-size: 1rem; font-weight: 500; color: #8b8680; margin-left: 0.5rem;
  }
  .res-score.pos { color: #c9a55a; }
  .res-score.neg { color: #e85050; }
  .res-note { margin: 0.3rem 0 0; font-size: 0.8rem; color: #6b6560; font-style: italic; }

  .connections { margin-top: 1.5rem; }
  h3 {
    font-size: 0.75rem; font-weight: 500; text-transform: uppercase;
    letter-spacing: 0.08em; color: #8b8680; margin: 0 0 0.5rem;
  }
  .edge-row {
    display: flex; align-items: center; gap: 0.5rem; padding: 0.4rem 0;
    border-bottom: 1px solid #222;
  }
  .edge-type {
    font-size: 0.65rem; text-transform: uppercase; padding: 0.1rem 0.3rem;
    background: #252525; border-radius: 3px; color: #8b8680;
  }
  .edge-target { color: #c9a55a; text-decoration: none; font-size: 0.9rem; }
  .edge-target:hover { text-decoration: underline; }
  .edge-label { font-size: 0.75rem; color: #6b6560; font-style: italic; margin-left: auto; }
  .no-connections { color: #5a5550; font-style: italic; font-size: 0.85rem; margin-top: 1rem; }

  .meta {
    margin-top: 2rem; padding-top: 1rem; border-top: 1px solid #2a2a2a;
    display: flex; gap: 1rem; font-size: 0.7rem; color: #5a5550;
  }

  /* Edit form */
  .edit-form { display: flex; flex-direction: column; gap: 0.5rem; }
  .form-row { display: flex; gap: 0.5rem; }
  .layer-label {
    font-size: 0.75rem; color: #8b8680; margin-top: 0.5rem;
    display: flex; align-items: baseline; gap: 0.4rem; user-select: none;
  }
  .layer-hint { font-size: 0.65rem; color: #5a5550; }
  .edit-form select, .edit-form input, .edit-form textarea {
    padding: 0.6rem; background: #252525; border: 1px solid #3a3a3a;
    border-radius: 6px; color: #e8e6e3; font-size: 0.9rem; font-family: inherit;
    outline: none; width: 100%; box-sizing: border-box;
  }
  .edit-form select { flex: 1; width: auto; }
  .edit-form textarea { resize: vertical; }
  .checkbox-row {
    display: flex; align-items: center; gap: 0.5rem;
    font-size: 0.8rem; color: #8b8680; margin-top: 0.3rem; cursor: pointer;
  }
  .checkbox-row input[type="checkbox"] {
    width: auto; accent-color: #8ba55a;
  }
  .form-actions { display: flex; justify-content: flex-end; gap: 0.4rem; margin-top: 0.5rem; }
  .form-actions button {
    padding: 0.4rem 0.8rem; background: #252525; border: 1px solid #333;
    border-radius: 6px; color: #8b8680; font-size: 0.8rem; cursor: pointer;
  }
  .save-btn { color: #c9a55a !important; border-color: #4a3f35 !important; }
  .save-btn:hover { background: #2a2520; }
  .form-actions button:disabled { opacity: 0.4; }

  /* Propagation prompt banner */
  .propagation-banner {
    padding: 0.75rem 1rem; background: #1e2318; border: 1px solid #3a4a2a;
    border-radius: 6px; margin-bottom: 1rem;
  }
  .propagation-banner p {
    margin: 0 0 0.5rem; font-size: 0.85rem; color: #c0c8a0;
  }
  .banner-actions { display: flex; gap: 0.4rem; }
  .propagate-btn {
    padding: 0.35rem 0.7rem; background: #2a3520; border: 1px solid #4a5a3a;
    border-radius: 4px; color: #c9d88a; font-size: 0.8rem; cursor: pointer;
  }
  .propagate-btn:hover { background: #354528; border-color: #5a6a4a; }
  .dismiss-btn {
    padding: 0.35rem 0.7rem; background: transparent; border: 1px solid #333;
    border-radius: 4px; color: #6b6560; font-size: 0.8rem; cursor: pointer;
  }
  .dismiss-btn:hover { color: #8b8680; border-color: #444; }
</style>
