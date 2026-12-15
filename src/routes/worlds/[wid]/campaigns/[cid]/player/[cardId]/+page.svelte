<script lang="ts">
  import { onMount } from 'svelte';
  import { getContext } from 'svelte';
  import type { Writable } from 'svelte/store';
  import { page } from '$app/stores';
  import { getPlayerWorldCard, getCharacterWorldCard, listEdgesForCard, getPlayerWorldCards, getCharacterWorldCards, getCardBreadcrumb } from '$lib/tauri';
  import type { WorldCard, WorldEdge, BreadcrumbItem } from '$lib/tauri';
  import LinkedContent from '$lib/components/LinkedContent.svelte';

  const selectedCharacterId = getContext<Writable<string | null>>('selectedCharacterId');

  let card = $state<WorldCard | null>(null);
  let cardEdges = $state<WorldEdge[]>([]);
  let allCards = $state<WorldCard[]>([]);
  let breadcrumb = $state<BreadcrumbItem[]>([]);
  let error = $state('');
  let loading = $state(true);

  async function loadCard(charId: string | null) {
    error = '';
    loading = true;
    try {
      const cardId = $page.params.cardId ?? '';
      const [c, edges, cards, crumbs] = await Promise.all([
        charId ? getCharacterWorldCard(charId, cardId) : getPlayerWorldCard(cardId),
        listEdgesForCard(cardId),
        charId ? getCharacterWorldCards(charId) : getPlayerWorldCards(),
        getCardBreadcrumb(cardId),
      ]);
      card = c;
      cardEdges = edges;
      allCards = cards;
      breadcrumb = crumbs;
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    const unsub = selectedCharacterId.subscribe(id => { loadCard(id); });
    return unsub;
  });

  function cardTitle(id: string): string {
    return allCards.find(c => c.id === id)?.title ?? id.slice(0, 8);
  }

  // Only show edges to cards the player can see
  let visibleEdges = $derived(
    cardEdges.filter(e => {
      const otherId = e.source_id === card?.id ? e.target_id : e.source_id;
      return allCards.some(c => c.id === otherId);
    })
  );
</script>

<div class="card-detail">
  {#if error}
    <p class="error">{error}</p>
  {/if}
  {#if loading}
    <p class="loading">Loading...</p>
  {:else if !card}
    <p class="loading">Card not found.</p>
  {:else}
    <!-- Breadcrumb -->
    {#if breadcrumb.length > 1}
      <nav class="breadcrumb">
        {#each breadcrumb as crumb, i}
          {#if i > 0}<span class="crumb-sep">&rsaquo;</span>{/if}
          {#if i < breadcrumb.length - 1}
            <a href="/worlds/{$page.params.wid}/campaigns/{$page.params.cid}/player/{crumb.id}" class="crumb-link">{crumb.title}</a>
          {:else}
            <span class="crumb-current">{crumb.title}</span>
          {/if}
        {/each}
      </nav>
    {/if}

    <div class="card-header">
      <span class="card-type">{card.card_type}</span>
      {#if card.axis_layer}
        <span class="card-layer">{card.axis_layer}</span>
      {/if}
    </div>

    <h2>{card.title}</h2>

    <!-- Surface content (always shown, with inline entity links) -->
    <p class="content"><LinkedContent text={card.content} playerMode={true} /></p>

    <!-- Known content (shown when character has visibility) -->
    {#if card.content_known}
      <div class="content-layer known">
        <span class="layer-badge known-badge">Your Character Knows</span>
        <p class="content"><LinkedContent text={card.content_known} playerMode={true} /></p>
      </div>
    {/if}

    <!-- Learned content (shown only when GM has made it visible) -->
    {#if card.content_learned}
      <div class="content-layer learned">
        <span class="layer-badge">Deeper Lore</span>
        <p class="content"><LinkedContent text={card.content_learned} playerMode={true} /></p>
      </div>
    {/if}

    <!-- Connections (filtered to visible cards only) -->
    {#if visibleEdges.length > 0}
      <div class="connections">
        <h3>Connections</h3>
        {#each visibleEdges as edge}
          {@const otherId = edge.source_id === card.id ? edge.target_id : edge.source_id}
          <div class="edge-row">
            <span class="edge-type">{edge.edge_type}</span>
            <a href="/worlds/{$page.params.wid}/campaigns/{$page.params.cid}/player/{otherId}" class="edge-target">
              {cardTitle(otherId)}
            </a>
            {#if edge.label}
              <span class="edge-label">{edge.label}</span>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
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

  h2 { font-size: 1.2rem; font-weight: 500; color: #f0ece4; margin: 0 0 0.75rem; }
  .content { color: #d0ccc5; line-height: 1.7; font-size: 0.95rem; margin: 0; }

  .content-layer.known {
    padding: 0.75rem; background: #1e2230; border: 1px solid #2a3550;
    border-radius: 6px; margin-top: 0.75rem;
  }
  .content-layer.learned {
    padding: 0.75rem; background: #1e2318; border: 1px solid #2e3520;
    border-radius: 6px; margin-top: 0.75rem;
  }
  .layer-badge {
    font-size: 0.6rem; text-transform: uppercase; letter-spacing: 0.08em;
    color: #8ba55a; background: #252e18; padding: 0.1rem 0.35rem;
    border-radius: 3px; display: inline-block; margin-bottom: 0.4rem;
  }
  .known-badge { color: #5a8bc9; background: #1e2530; }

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
</style>
