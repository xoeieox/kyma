<script lang="ts">
  import { onMount } from 'svelte';
  import { getContext } from 'svelte';
  import type { Writable } from 'svelte/store';
  import { getPlayerWorldCards, getCharacterWorldCards } from '$lib/tauri';
  import type { WorldCard } from '$lib/tauri';
  import { page } from '$app/stores';

  const selectedCharacterId = getContext<Writable<string | null>>('selectedCharacterId');

  let cards = $state<WorldCard[]>([]);
  let filter = $state('all');
  let loading = $state(true);
  let error = $state('');

  async function loadCards(characterId: string | null) {
    loading = true;
    error = '';
    try {
      cards = characterId
        ? await getCharacterWorldCards(characterId)
        : await getPlayerWorldCards();
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    // Load initially, then reload when character selection changes
    const unsub = selectedCharacterId.subscribe(id => { loadCards(id); });
    return unsub;
  });

  let filtered = $derived(
    filter === 'all'
      ? cards
      : cards.filter(c => c.card_type === filter)
  );

  let types = $derived(
    [...new Set(cards.map(c => c.card_type))]
  );
</script>

<div class="cards-page">
  <h2>World</h2>

  <!-- Filters -->
  <div class="filters">
    <button class="filter-btn" class:active={filter === 'all'} onclick={() => { filter = 'all'; }}>
      All ({cards.length})
    </button>
    {#each types as type}
      <button class="filter-btn" class:active={filter === type} onclick={() => { filter = type; }}>
        {type} ({cards.filter(c => c.card_type === type).length})
      </button>
    {/each}
  </div>

  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#if loading}
    <p class="empty">Loading...</p>
  {:else if filtered.length === 0}
    <p class="empty">No world lore has been shared yet.</p>
  {:else}
    <div class="card-grid">
      {#each filtered as card (card.id)}
        <a href="/worlds/{$page.params.wid}/campaigns/{$page.params.cid}/player/{card.id}" class="card">
          <div class="card-top">
            <span class="card-type">{card.card_type}</span>
            {#if card.axis_layer}
              <span class="card-layer">{card.axis_layer}</span>
            {/if}
            {#if card.content_known}
              <span class="has-known" title="You know something about this"></span>
            {/if}
            {#if card.content_learned}
              <span class="has-learned" title="Deeper lore available"></span>
            {/if}
          </div>
          <h4>{card.title}</h4>
          <p>{card.content}</p>
        </a>
      {/each}
    </div>
  {/if}
</div>

<style>
  .cards-page { max-width: 700px; }
  h2 { font-size: 1.1rem; font-weight: 300; letter-spacing: 0.1em; color: #f0ece4; margin: 0 0 1rem; }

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
    display: block; padding: 0.75rem 1rem; background: #222; border: 1px solid #333;
    border-radius: 8px; text-decoration: none; color: inherit;
    transition: border-color 0.2s;
  }
  .card:hover { border-color: #4a3f35; }
  .card-top { display: flex; gap: 0.4rem; align-items: center; margin-bottom: 0.3rem; }
  .card-type {
    font-size: 0.6rem; text-transform: uppercase; letter-spacing: 0.06em;
    color: #8b8680; padding: 0.1rem 0.3rem; background: #1e1e1e; border-radius: 3px;
  }
  .card-layer { font-size: 0.6rem; color: #6b6560; }
  .has-known {
    width: 6px; height: 6px; border-radius: 50%; background: #5a8bc9;
    display: inline-block; margin-left: auto;
  }
  .has-learned {
    width: 6px; height: 6px; border-radius: 50%; background: #8ba55a;
    display: inline-block;
  }
  h4 { margin: 0; font-size: 0.9rem; font-weight: 500; color: #f0ece4; }
  .card p { margin: 0.2rem 0 0; font-size: 0.8rem; color: #a8a4a0; line-height: 1.4; }
</style>
