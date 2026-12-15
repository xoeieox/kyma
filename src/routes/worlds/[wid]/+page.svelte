<script lang="ts">
  import { onMount } from 'svelte';
  import { getWorldSummary, getWorldGraph, listCampaignsInWorld, openWorld, renameWorld } from '$lib/tauri';
  import type { World, WorldSummary, WorldGraph, Campaign } from '$lib/tauri';
  import { page } from '$app/stores';
  import GraphView from '$lib/components/GraphView.svelte';
  import { renderMarkdown, stripCardsBlock } from '$lib/markdown';

  let world = $state<World | null>(null);
  let summary = $state<WorldSummary | null>(null);
  let graph = $state<WorldGraph | null>(null);
  let campaigns = $state<Campaign[]>([]);
  let editingName = $state(false);
  let nameDraft = $state('');
  let savingName = $state(false);
  let cancellingName = $state(false);
  let error = $state('');

  const wid = $derived($page.params.wid ?? '');

  onMount(async () => {
    try {
      [world, summary, graph, campaigns] = await Promise.all([
        openWorld(wid),
        getWorldSummary(),
        getWorldGraph(),
        listCampaignsInWorld(wid),
      ]);
    } catch (e) {
      error = String(e);
    }
  });

  function startRename() {
    if (!world) return;
    nameDraft = world.name;
    editingName = true;
  }

  async function saveName() {
    if (cancellingName) { cancellingName = false; return; }
    if (!world) return;
    const trimmed = nameDraft.trim();
    if (!trimmed || trimmed === world.name) {
      editingName = false;
      return;
    }
    savingName = true;
    error = '';
    try {
      world = await renameWorld(world.id, trimmed);
      editingName = false;
    } catch (e) {
      error = String(e);
    } finally {
      savingName = false;
    }
  }

  function handleNameKey(ev: KeyboardEvent) {
    if (ev.key === 'Enter') { ev.preventDefault(); saveName(); }
    else if (ev.key === 'Escape') { cancellingName = true; editingName = false; }
  }
</script>

<div class="overview">
  {#if error}
    <p class="error">{error}</p>
  {/if}
  {#if !summary || !world}
    <p class="loading">Loading...</p>
  {:else}
    <!-- World name (inline editable) -->
    <section class="name-section">
      {#if editingName}
        <input
          class="name-input"
          bind:value={nameDraft}
          onkeydown={handleNameKey}
          onblur={saveName}
          disabled={savingName}
          autofocus
        />
      {:else}
        <button class="name-btn" onclick={startRename} title="Click to rename">
          {world.name}
          <span class="rename-hint">✎</span>
        </button>
      {/if}
    </section>

    <!-- Seed -->
    {#if summary.seed_center}
      <section class="seed-section">
        <h2>The Center</h2>
        <blockquote>{@html renderMarkdown(summary.seed_center ?? '')}</blockquote>
        <div class="axis-row">
          {#if summary.axis_above}
            <div class="axis-chip"><span class="axis-tag">Above</span> <span class="axis-text">{@html renderMarkdown(stripCardsBlock(summary.axis_above ?? ''))}</span></div>
          {/if}
          {#if summary.axis_here}
            <div class="axis-chip"><span class="axis-tag">Here</span> <span class="axis-text">{@html renderMarkdown(stripCardsBlock(summary.axis_here ?? ''))}</span></div>
          {/if}
          {#if summary.axis_below}
            <div class="axis-chip"><span class="axis-tag">Below</span> <span class="axis-text">{@html renderMarkdown(stripCardsBlock(summary.axis_below ?? ''))}</span></div>
          {/if}
        </div>
      </section>
    {:else}
      <section class="empty-seed">
        <p>No seed planted yet.</p>
        <a href="/worlds/{$page.params.wid}/seed" data-sveltekit-reload>Plant the seed</a>
      </section>
    {/if}

    <!-- Stats -->
    <section class="stats-row">
      <div class="stat">
        <span class="stat-value">{summary.card_count}</span>
        <span class="stat-label">cards</span>
      </div>
      <div class="stat">
        <span class="stat-value">{summary.edge_count}</span>
        <span class="stat-label">connections</span>
      </div>
      <div class="stat">
        <span class="stat-value">{summary.exchange_count}</span>
        <span class="stat-label">exchanges</span>
      </div>
      <div class="stat">
        <span class="stat-value">{summary.graph_components}</span>
        <span class="stat-label">{summary.graph_components === 1 ? 'cluster' : 'clusters'}</span>
      </div>
    </section>

    <!-- Type breakdown -->
    {#if Object.keys(summary.cards_by_type).length > 0}
      <section class="breakdown">
        <h3>By Type</h3>
        <div class="badge-row">
          {#each Object.entries(summary.cards_by_type) as [type, count]}
            <span class="badge">{type} <strong>{count}</strong></span>
          {/each}
        </div>
      </section>
    {/if}

    <!-- Graph -->
    {#if graph && graph.nodes.length > 0}
      <section class="graph-section">
        <h3>World Graph</h3>
        <GraphView nodes={graph.nodes} edges={graph.edges} />
      </section>
    {/if}

    <!-- Campaigns in this world -->
    <section class="campaigns-section">
      <div class="section-head">
        <h3>Campaigns</h3>
        <a href="/worlds/{wid}/campaigns/new" class="new-campaign-btn" data-sveltekit-reload>+ New Campaign</a>
      </div>
      {#if campaigns.length === 0}
        <p class="empty-campaigns">No campaigns in this world yet. A campaign is a lens: a game system + focal pitch + sessions + characters, over this world's substrate.</p>
      {:else}
        <ul class="campaign-list">
          {#each campaigns as campaign (campaign.id)}
            <li>
              <a href="/worlds/{wid}/campaigns/{campaign.id}" data-sveltekit-reload>
                <span class="cname">{campaign.name}</span>
                {#if campaign.game_system}<span class="cbadge">{campaign.game_system}</span>{/if}
                {#if campaign.campaign_seed_preview}
                  <span class="cseed">{campaign.campaign_seed_preview}</span>
                {/if}
              </a>
            </li>
          {/each}
        </ul>
      {/if}
    </section>

    <!-- Nav -->
    <nav class="overview-nav">
      <a href="/worlds/{wid}/seed" data-sveltekit-reload>Seed &amp; Explore</a>
      <a href="/worlds/{wid}/cards" data-sveltekit-reload>Browse Cards</a>
    </nav>
  {/if}
</div>

<style>
  .overview { max-width: 640px; margin: 0 auto; }
  .loading { text-align: center; color: #6b6560; }
  .error { color: #e85050; font-size: 0.85rem; margin-bottom: 0.5rem; }

  h2 {
    font-size: 1.1rem; font-weight: 300; letter-spacing: 0.1em;
    color: #f0ece4; margin: 0 0 0.75rem;
  }
  h3 {
    font-size: 0.8rem; font-weight: 500; text-transform: uppercase;
    letter-spacing: 0.08em; color: #8b8680; margin: 1.5rem 0 0.5rem;
  }

  .seed-section { margin-bottom: 2rem; }
  blockquote {
    margin: 0; padding: 0.8rem 1rem; background: #1e1e1e;
    border-left: 3px solid #c9a55a; border-radius: 0 6px 6px 0;
    color: #e8e6e3; line-height: 1.6; font-size: 0.95rem;
  }
  .axis-row { display: flex; flex-direction: column; gap: 0.5rem; margin-top: 1rem; }
  .axis-chip {
    padding: 0.5rem 0.7rem; background: #1a1a1a; border: 1px solid #2a2a2a;
    border-radius: 6px; font-size: 0.85rem; color: #d0ccc5; line-height: 1.4;
  }
  .axis-tag {
    font-size: 0.65rem; text-transform: uppercase; letter-spacing: 0.08em;
    color: #8b8680; margin-right: 0.4rem;
  }

  .empty-seed { text-align: center; padding: 2rem 0; color: #6b6560; }
  .empty-seed a { color: #c9a55a; text-decoration: none; }

  .stats-row {
    display: flex; gap: 1rem; margin-bottom: 1rem; flex-wrap: wrap;
  }
  .stat {
    flex: 1; min-width: 80px; padding: 0.8rem; background: #1e1e1e;
    border: 1px solid #2a2a2a; border-radius: 8px; text-align: center;
  }
  .stat-value { display: block; font-size: 1.5rem; font-weight: 300; color: #f0ece4; }
  .stat-label { font-size: 0.7rem; color: #6b6560; text-transform: uppercase; letter-spacing: 0.05em; }

  .badge-row { display: flex; flex-wrap: wrap; gap: 0.4rem; }
  .badge {
    font-size: 0.75rem; padding: 0.25rem 0.5rem; background: #252525;
    border-radius: 4px; color: #8b8680;
  }
  .badge strong { color: #c9a55a; margin-left: 0.2rem; }

  .graph-section { margin-top: 1.5rem; }

  .overview-nav {
    display: flex; gap: 0.75rem; margin-top: 2rem; padding-top: 1.5rem;
    border-top: 1px solid #2a2a2a;
  }
  .overview-nav a {
    flex: 1; padding: 0.7rem; text-align: center; background: #222;
    border: 1px solid #333; border-radius: 6px; color: #c9a55a;
    text-decoration: none; font-size: 0.85rem;
    transition: background 0.2s, border-color 0.2s;
  }
  .overview-nav a:hover { background: #2a2520; border-color: #4a3f35; }

  .axis-text :global(p) { margin: 0; display: inline; }
  .axis-text :global(strong) { color: #f0ece4; font-weight: 600; }
  .axis-text :global(em) { color: #c9a55a; }
  blockquote :global(p) { margin: 0; }
  blockquote :global(strong) { color: #f0ece4; font-weight: 600; }
  blockquote :global(em) { color: #c9a55a; }

  .campaigns-section { margin-top: 2rem; }
  .section-head { display: flex; align-items: baseline; justify-content: space-between; margin-bottom: 0.75rem; }
  .new-campaign-btn {
    font-size: 0.8rem; color: #c9a55a; text-decoration: none;
    padding: 0.35rem 0.7rem; border: 1px solid #4a3f35; border-radius: 4px;
    transition: background 0.15s, border-color 0.15s;
  }
  .new-campaign-btn:hover { background: #2a2520; border-color: #c9a55a; }
  .empty-campaigns { color: #6b6560; font-style: italic; font-size: 0.85rem; }
  .campaign-list { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 0.35rem; }
  .campaign-list a {
    display: flex; flex-wrap: wrap; align-items: center; gap: 0.5rem;
    padding: 0.6rem 0.9rem; background: #202020; border: 1px solid #2a2a2a;
    border-radius: 5px; text-decoration: none; color: inherit; transition: border-color 0.15s;
  }
  .campaign-list a:hover { border-color: #4a3f35; }
  .cname { color: #f0ece4; font-weight: 500; }
  .cbadge {
    font-size: 0.62rem; padding: 0.1rem 0.4rem; background: #2a2520;
    border: 1px solid #4a3f35; border-radius: 3px; color: #c9a55a;
    text-transform: uppercase; letter-spacing: 0.05em;
  }
  .cseed { color: #8b8680; font-size: 0.78rem; font-style: italic; flex-basis: 100%; }

  .name-section { margin-bottom: 1.5rem; }
  .name-btn {
    background: transparent; border: none; padding: 0.35rem 0;
    font-size: 1.6rem; font-weight: 300; letter-spacing: 0.08em; color: #f0ece4;
    cursor: text; display: inline-flex; align-items: baseline; gap: 0.6rem;
    text-align: left; font-family: inherit;
  }
  .rename-hint { color: #5a5550; font-size: 0.75rem; opacity: 0; transition: opacity 0.15s; }
  .name-btn:hover .rename-hint { opacity: 1; }
  .name-input {
    width: 100%; max-width: 480px;
    padding: 0.35rem 0.6rem; background: #252525; border: 1px solid #4a3f35;
    border-radius: 5px; color: #f0ece4; font-size: 1.5rem; font-weight: 300;
    letter-spacing: 0.08em; outline: none; font-family: inherit;
  }
  .name-input:focus { border-color: #c9a55a; }
</style>
