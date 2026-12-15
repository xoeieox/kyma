<script lang="ts">
  import { onMount } from 'svelte';
  import { listWorldCards, createWorldCard, deleteWorldCard, setCardAnchor } from '$lib/tauri';
  import type { WorldCard } from '$lib/tauri';
  import { page } from '$app/stores';

  let cards = $state<WorldCard[]>([]);
  let filter = $state('all');
  let showCreate = $state(false);
  let newType = $state('faction');
  let newTitle = $state('');
  let newContent = $state('');
  let newLayer = $state('');
  let loading = $state(true);
  let error = $state('');

  onMount(async () => {
    try {
      cards = await listWorldCards();
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  });

  let filtered = $derived(
    filter === 'all'
      ? cards.filter(c => c.status === 'accepted')
      : cards.filter(c => c.status === 'accepted' && c.card_type === filter)
  );

  let types = $derived(
    [...new Set(cards.filter(c => c.status === 'accepted').map(c => c.card_type))]
  );

  async function handleCreate(event: Event) {
    event.preventDefault();
    if (!newTitle.trim()) return;
    error = '';
    try {
      const card = await createWorldCard(newType, newTitle.trim(), newContent.trim(), null, null, null, newLayer || null);
      cards = [...cards, card];
      newTitle = '';
      newContent = '';
      showCreate = false;
    } catch (e) {
      error = String(e);
    }
  }

  async function handleDelete(id: string) {
    if (!confirm('Delete this card? This will also remove all its connections.')) return;
    try {
      await deleteWorldCard(id);
      cards = cards.filter(c => c.id !== id);
    } catch (e) {
      error = String(e);
    }
  }

  async function handleToggleAnchor(card: WorldCard) {
    error = '';
    const next = !card.is_anchor;
    try {
      await setCardAnchor(card.id, next);
      cards = cards.map(c => c.id === card.id ? { ...c, is_anchor: next } : c);
    } catch (e) {
      error = String(e);
    }
  }

  let anchorCount = $derived(cards.filter(c => c.status === 'accepted' && c.is_anchor).length);
</script>

<div class="cards-page">
  <div class="header">
    <h2>World Cards</h2>
    <div class="header-actions">
      <a href="/worlds/{$page.params.wid}/enrich" class="enrich-btn" data-sveltekit-reload>Enrich Cards</a>
      <button class="create-btn" onclick={() => { showCreate = !showCreate; }}>
        {showCreate ? 'Cancel' : '+ New Card'}
      </button>
    </div>
  </div>

  <!-- Create form -->
  {#if showCreate}
    <form class="create-form" onsubmit={handleCreate}>
      <div class="form-row">
        <select bind:value={newType}>
          <option value="faction">Faction</option>
          <option value="npc">NPC</option>
          <option value="location">Location</option>
          <option value="item">Item / Object</option>
          <option value="tension">Tension</option>
          <option value="history">History</option>
          <option value="theme">Theme</option>
        </select>
        <select bind:value={newLayer}>
          <option value="">No layer</option>
          <option value="above">Above</option>
          <option value="here">Here</option>
          <option value="below">Below</option>
        </select>
      </div>
      <input type="text" placeholder="Card title..." bind:value={newTitle} />
      <textarea placeholder="Description..." bind:value={newContent} rows={3}></textarea>
      <button type="submit" disabled={!newTitle.trim()}>Create</button>
    </form>
  {/if}

  {#if anchorCount > 0}
    <p class="anchor-hint">
      <span class="anchor-glyph">★</span>
      {anchorCount} anchor{anchorCount === 1 ? '' : 's'} — these cards inform primitive derivation and ground every enrichment batch.
    </p>
  {/if}

  <!-- Filters -->
  <div class="filters">
    <button class="filter-btn" class:active={filter === 'all'} onclick={() => { filter = 'all'; }}>
      All ({cards.filter(c => c.status === 'accepted').length})
    </button>
    {#each types as type}
      <button class="filter-btn" class:active={filter === type} onclick={() => { filter = type; }}>
        {type} ({cards.filter(c => c.status === 'accepted' && c.card_type === type).length})
      </button>
    {/each}
  </div>

  {#if error}
    <p class="error">{error}</p>
  {/if}

  <!-- Card list -->
  {#if loading}
    <p class="empty">Loading...</p>
  {:else if filtered.length === 0}
    <p class="empty">No cards yet.</p>
  {:else}
    <div class="card-grid">
      {#each filtered as card (card.id)}
        <div class="card" class:is-anchor={card.is_anchor}>
          <a href="/worlds/{$page.params.wid}/cards/{card.id}" class="card-link">
            <div class="card-top">
              <span class="card-type">{card.card_type}</span>
              {#if card.axis_layer}
                <span class="card-layer">{card.axis_layer}</span>
              {/if}
              {#if card.content_known || card.content_learned || card.content_secret}
                <span class="card-layers">
                  {#if card.content_known}<span class="layer-dot known" title="Has per-character content"></span>{/if}
                  {#if card.content_learned}<span class="layer-dot learned" title="Has learned content"></span>{/if}
                  {#if card.content_secret}<span class="layer-dot secret" title="Has secret content"></span>{/if}
                </span>
              {/if}
              {#if card.seed_resonance != null}
                <span class="card-res" class:pos={card.seed_resonance > 0.2} class:neg={card.seed_resonance < -0.2}>
                  {card.seed_resonance > 0 ? '+' : ''}{card.seed_resonance.toFixed(2)}
                </span>
              {/if}
            </div>
            <h4>{card.title}</h4>
            <p>{card.content}</p>
          </a>
          <div class="card-actions">
            <button
              class="anchor-btn"
              class:active={card.is_anchor}
              onclick={() => handleToggleAnchor(card)}
              title={card.is_anchor
                ? 'Anchor — informs primitive derivation and grounds every enrichment batch. Click to unflag.'
                : 'Mark as anchor — flag this card as load-bearing for the world\'s spirit.'}
            >
              {card.is_anchor ? '★' : '☆'}
            </button>
            <button class="del-btn" onclick={() => handleDelete(card.id)}>&times;</button>
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .cards-page { max-width: 700px; }
  .header { display: flex; justify-content: space-between; align-items: center; margin-bottom: 1rem; }
  .header-actions { display: flex; gap: 0.5rem; align-items: center; }
  h2 { font-size: 1.1rem; font-weight: 300; letter-spacing: 0.1em; color: #f0ece4; margin: 0; }

  .enrich-btn {
    padding: 0.4rem 0.8rem; background: #1e2530; border: 1px solid #3a4f6a;
    border-radius: 6px; color: #5a8bc9; font-size: 0.8rem; cursor: pointer;
    text-decoration: none; transition: background 0.2s, border-color 0.2s;
  }
  .enrich-btn:hover { background: #253040; border-color: #5a8bc9; }

  .create-btn {
    padding: 0.4rem 0.8rem; background: #2a2520; border: 1px solid #4a3f35;
    border-radius: 6px; color: #c9a55a; font-size: 0.8rem; cursor: pointer;
  }
  .create-btn:hover { background: #352e26; border-color: #c9a55a; }

  .create-form {
    padding: 1rem; background: #1e1e1e; border: 1px solid #2a2a2a;
    border-radius: 8px; margin-bottom: 1rem; display: flex; flex-direction: column; gap: 0.5rem;
  }
  .form-row { display: flex; gap: 0.5rem; }
  .create-form select, .create-form input, .create-form textarea {
    padding: 0.5rem; background: #252525; border: 1px solid #3a3a3a;
    border-radius: 6px; color: #e8e6e3; font-size: 0.85rem; font-family: inherit; outline: none;
  }
  .create-form select { flex: 1; }
  .create-form input { width: 100%; box-sizing: border-box; }
  .create-form textarea { width: 100%; resize: vertical; box-sizing: border-box; }
  .create-form button {
    align-self: flex-end; padding: 0.4rem 1rem; background: #2a2520;
    border: 1px solid #4a3f35; border-radius: 6px; color: #c9a55a;
    font-size: 0.8rem; cursor: pointer;
  }
  .create-form button:disabled { opacity: 0.4; }

  .filters { display: flex; gap: 0.3rem; margin-bottom: 1rem; flex-wrap: wrap; }
  .filter-btn {
    padding: 0.3rem 0.6rem; font-size: 0.7rem; background: #1e1e1e;
    border: 1px solid #333; border-radius: 20px; color: #6b6560; cursor: pointer;
  }
  .filter-btn.active { border-color: #c9a55a; color: #c9a55a; }

  .empty { text-align: center; color: #6b6560; padding: 2rem 0; font-style: italic; }
  .error { color: #e85050; font-size: 0.85rem; margin-bottom: 0.5rem; }

  .card-grid { display: flex; flex-direction: column; gap: 0.5rem; }
  .card {
    display: flex; align-items: flex-start; background: #222; border: 1px solid #333;
    border-radius: 8px; transition: border-color 0.2s;
  }
  .card:hover { border-color: #4a3f35; }
  .card.is-anchor { border-color: #6a5a2a; background: #221f1a; }
  .card.is-anchor:hover { border-color: #c9a55a; }
  .anchor-hint {
    margin: 0 0 0.6rem; font-size: 0.75rem; color: #8b8680; font-style: italic;
    padding: 0.4rem 0.6rem; background: #1c1a16; border-left: 2px solid #6a5a2a;
    border-radius: 0 4px 4px 0;
  }
  .anchor-glyph { color: #c9a55a; margin-right: 0.3rem; }
  .card-actions { display: flex; align-items: center; padding-right: 0.3rem; }
  .anchor-btn {
    background: none; border: none; font-size: 1.1rem; line-height: 1;
    padding: 0.5rem 0.4rem; cursor: pointer; color: #4a4540;
    transition: color 0.15s;
  }
  .anchor-btn:hover { color: #8b8680; }
  .anchor-btn.active { color: #c9a55a; }
  .anchor-btn.active:hover { color: #e0bf6e; }
  .card-link {
    flex: 1; padding: 0.75rem 1rem; text-decoration: none; color: inherit;
  }
  .card-top { display: flex; gap: 0.4rem; align-items: center; margin-bottom: 0.3rem; }
  .card-type {
    font-size: 0.6rem; text-transform: uppercase; letter-spacing: 0.06em;
    color: #8b8680; padding: 0.1rem 0.3rem; background: #1e1e1e; border-radius: 3px;
  }
  .card-layer { font-size: 0.6rem; color: #6b6560; }
  .card-res {
    font-size: 0.6rem; margin-left: auto; padding: 0.1rem 0.3rem;
    background: #1e1e1e; border-radius: 3px; color: #8b8680;
  }
  .card-res.pos { color: #c9a55a; }
  .card-res.neg { color: #e85050; }
  .card-layers { display: flex; gap: 0.2rem; align-items: center; }
  .layer-dot {
    width: 6px; height: 6px; border-radius: 50%; display: inline-block;
  }
  .layer-dot.known { background: #5a8bc9; }
  .layer-dot.learned { background: #8ba55a; }
  .layer-dot.secret { background: #c97070; }
  h4 { margin: 0; font-size: 0.9rem; font-weight: 500; color: #f0ece4; }
  .card p { margin: 0.2rem 0 0; font-size: 0.8rem; color: #a8a4a0; line-height: 1.4; }
  .del-btn {
    background: none; border: none; color: #5a5550; font-size: 1.2rem;
    padding: 0.5rem 0.7rem; cursor: pointer; line-height: 1;
  }
  .del-btn:hover { color: #e85050; }
</style>
