<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/stores';
  import {
    listWorldCards, listCampaignPlotSeedCards, setCampaignPlotSeed,
  } from '$lib/tauri';
  import type { WorldCard } from '$lib/tauri';

  let cards = $state<WorldCard[]>([]);
  let flagged = $state<Set<string>>(new Set());
  let filter = $state<string | null>(null);
  let error = $state('');
  let loading = $state(true);

  const wid = $derived($page.params.wid ?? '');
  const cid = $derived($page.params.cid ?? '');

  onMount(async () => {
    try {
      const [all, seeds] = await Promise.all([
        listWorldCards(),
        listCampaignPlotSeedCards(cid),
      ]);
      cards = all.filter(c => c.status === 'accepted' && c.card_type !== 'seed' && c.card_type !== 'character');
      flagged = new Set(seeds.map(s => s.id));
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  });

  const types = $derived.by(() => {
    const s = new Set<string>();
    for (const c of cards) s.add(c.card_type);
    return Array.from(s).sort();
  });

  const visible = $derived.by(() =>
    filter ? cards.filter(c => c.card_type === filter) : cards
  );

  async function toggle(card: WorldCard) {
    const isFlagged = flagged.has(card.id);
    const newVal = !isFlagged;
    error = '';
    try {
      await setCampaignPlotSeed(cid, card.id, newVal);
      const next = new Set(flagged);
      if (newVal) next.add(card.id); else next.delete(card.id);
      flagged = next;
    } catch (e) {
      error = String(e);
    }
  }
</script>

<div class="page">
  <header>
    <h1>Plot Seeds</h1>
    <p class="hint">
      Flag world cards that should seed player character creation scenarios for this campaign.
      The same card can be a plot seed in one campaign and not another — this is campaign-scoped.
    </p>
  </header>

  {#if error}<p class="error">{error}</p>{/if}

  <div class="filter-row">
    <button class:active={filter === null} onclick={() => filter = null}>All</button>
    {#each types as t}
      <button class:active={filter === t} onclick={() => filter = t}>{t}</button>
    {/each}
    <span class="count">{flagged.size} flagged</span>
  </div>

  {#if loading}
    <p class="loading">Loading...</p>
  {:else if visible.length === 0}
    <p class="empty">No world cards to flag yet. Create world cards from the <a href="/worlds/{wid}/seed" data-sveltekit-reload>seed dialogue</a> or <a href="/worlds/{wid}/cards" data-sveltekit-reload>card browser</a> first.</p>
  {:else}
    <ul class="card-list">
      {#each visible as card (card.id)}
        {@const isFlagged = flagged.has(card.id)}
        <li class:flagged={isFlagged}>
          <button class="toggle" onclick={() => toggle(card)} aria-label={isFlagged ? 'Unflag' : 'Flag'}>
            {isFlagged ? '◆' : '◇'}
          </button>
          <a href="/worlds/{wid}/cards/{card.id}" class="card-link" data-sveltekit-reload>
            <span class="ctype">{card.card_type}</span>
            <span class="ctitle">{card.title}</span>
            {#if card.content}
              <span class="cpreview">{card.content.slice(0, 140)}{card.content.length > 140 ? '...' : ''}</span>
            {/if}
          </a>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .page { max-width: 720px; margin: 0 auto; }
  header { margin-bottom: 1.5rem; }
  h1 { font-size: 1.3rem; font-weight: 300; letter-spacing: 0.1em; color: #f0ece4; margin: 0 0 0.5rem; }
  .hint { color: #8b8680; font-size: 0.85rem; line-height: 1.5; margin: 0; }
  .error { color: #e85050; font-size: 0.85rem; }
  .loading, .empty { color: #6b6560; font-style: italic; text-align: center; padding: 2rem 0; }
  .empty a { color: #c9a55a; }

  .filter-row {
    display: flex; flex-wrap: wrap; gap: 0.4rem; align-items: center;
    margin-bottom: 1rem; padding-bottom: 1rem; border-bottom: 1px solid #2a2a2a;
  }
  .filter-row button {
    padding: 0.3rem 0.7rem; background: transparent; border: 1px solid #3a3a3a;
    border-radius: 4px; color: #8b8680; font-size: 0.75rem; cursor: pointer;
    text-transform: uppercase; letter-spacing: 0.05em;
  }
  .filter-row button.active { background: #2a2520; border-color: #4a3f35; color: #c9a55a; }
  .filter-row button:hover { color: #c9a55a; }
  .count { margin-left: auto; color: #6b6560; font-size: 0.75rem; font-style: italic; }

  .card-list { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 0.4rem; }
  .card-list li {
    display: flex; gap: 0.6rem; align-items: flex-start;
    padding: 0.7rem 0.9rem; background: #1e1e1e; border: 1px solid #2a2a2a;
    border-radius: 5px; transition: border-color 0.15s;
  }
  .card-list li.flagged { border-color: #4a3f35; background: #22201c; }

  .toggle {
    font-size: 1.1rem; color: #6b6560; background: transparent; border: none;
    cursor: pointer; padding: 0.1rem 0.35rem; line-height: 1;
  }
  .flagged .toggle { color: #c9a55a; }
  .toggle:hover { color: #c9a55a; }

  .card-link {
    flex: 1; display: flex; flex-direction: column; gap: 0.2rem;
    text-decoration: none; color: inherit; min-width: 0;
  }
  .ctype {
    font-size: 0.65rem; color: #8b8680; text-transform: uppercase;
    letter-spacing: 0.08em;
  }
  .ctitle { color: #f0ece4; font-size: 0.95rem; font-weight: 500; }
  .cpreview {
    color: #8b8680; font-size: 0.78rem; line-height: 1.4;
    overflow: hidden; text-overflow: ellipsis;
    display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical;
  }
</style>
