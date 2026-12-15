<script lang="ts">
  import { page } from '$app/stores';
  import { openCampaign } from '$lib/tauri';
  import type { Campaign } from '$lib/tauri';

  let campaign = $state<Campaign | null>(null);
  let error = $state('');

  let { children } = $props();

  $effect(() => {
    const cid = $page.params.cid ?? '';
    campaign = null;
    error = '';
    if (!cid) {
      error = 'No campaign ID provided';
      return;
    }
    openCampaign(cid)
      .then(c => { campaign = c; })
      .catch(e => { error = String(e); });
  });

  // Layered back: peel one layer per click.
  // card/session/character detail → list → campaign overview → world overview → home
  const backTarget = $derived.by(() => {
    const wid = $page.params.wid ?? '';
    const cid = $page.params.cid ?? '';
    const path = $page.url.pathname;
    const campaignRoot = `/worlds/${wid}/campaigns/${cid}`;
    if (path === campaignRoot || path === `${campaignRoot}/`) return `/worlds/${wid}`;
    if (/\/sessions\/[^/]+/.test(path)) return `${campaignRoot}/sessions`;
    if (path.startsWith(`${campaignRoot}/player/create`)) return `${campaignRoot}/player`;
    if (path.startsWith(`${campaignRoot}/`)) return campaignRoot;
    return `/worlds/${wid}`;
  });
</script>

{#if error}
  <main class="error-page">
    <p class="error">{error}</p>
    <a href="/worlds/{$page.params.wid}">&larr; Back to world</a>
  </main>
{:else if !campaign}
  <main class="loading-page">
    <p>Opening campaign...</p>
  </main>
{:else}
  <div class="campaign-shell">
    <nav>
      <a href={backTarget} class="back" data-sveltekit-reload>&larr;</a>
      <span class="scope-label">Campaign</span>
      <span class="campaign-title">{campaign.name}</span>
      {#if campaign.game_system}
        <span class="system-badge">{campaign.game_system}</span>
      {/if}
      <div class="nav-links">
        <a href="/worlds/{campaign.world_id}/campaigns/{campaign.id}" class="nav-link" data-sveltekit-reload>Overview</a>
        <a href="/worlds/{campaign.world_id}/campaigns/{campaign.id}/plot-seeds" class="nav-link" data-sveltekit-reload>Plot Seeds</a>
        <a href="/worlds/{campaign.world_id}/campaigns/{campaign.id}/sessions" class="nav-link" data-sveltekit-reload>Sessions</a>
        <a href="/worlds/{campaign.world_id}/campaigns/{campaign.id}/threads" class="nav-link" data-sveltekit-reload>Threads</a>
        <a href="/worlds/{campaign.world_id}/campaigns/{campaign.id}/characters" class="nav-link" data-sveltekit-reload>Characters</a>
        <a href="/worlds/{campaign.world_id}/campaigns/{campaign.id}/player" class="nav-link player-link" data-sveltekit-reload>Player View</a>
      </div>
    </nav>
    <div class="campaign-content">
      {@render children()}
    </div>
  </div>
{/if}

<style>
  .campaign-shell {
    min-height: 100vh;
    display: flex;
    flex-direction: column;
  }

  nav {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    padding: 0.75rem 1.5rem;
    background: #1e1e1e;
    border-bottom: 1px solid #2a2a2a;
    position: sticky;
    top: 0;
    z-index: 50;
  }

  .back {
    color: #8b8680;
    text-decoration: none;
    font-size: 1.2rem;
    padding: 0.2rem 0.4rem;
  }

  .back:hover {
    color: #c9a55a;
  }

  .scope-label {
    font-size: 0.65rem;
    padding: 0.15rem 0.45rem;
    background: #2a2a3f;
    border: 1px solid #3f3f5a;
    border-radius: 3px;
    color: #9090c9;
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  .system-badge {
    font-size: 0.65rem;
    padding: 0.15rem 0.45rem;
    background: #2a2520;
    border: 1px solid #4a3f35;
    border-radius: 3px;
    color: #c9a55a;
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  .campaign-title {
    font-size: 0.95rem;
    font-weight: 500;
    color: #f0ece4;
    letter-spacing: 0.03em;
  }

  .nav-links {
    margin-left: auto;
    display: flex;
    gap: 0.75rem;
  }

  .nav-link {
    color: #8b8680;
    text-decoration: none;
    font-size: 0.85rem;
    padding: 0.3rem 0.6rem;
    border-radius: 4px;
    transition: color 0.2s, background 0.2s;
  }

  .nav-link:hover {
    color: #c9a55a;
    background: #2a2520;
  }

  .player-link {
    border-left: 1px solid #333;
    margin-left: 0.25rem;
    padding-left: 1rem;
  }

  .campaign-content {
    flex: 1;
    padding: 2rem 1.5rem;
    max-width: 960px;
    margin: 0 auto;
    width: 100%;
  }

  .error-page, .loading-page {
    padding: 3rem 1.5rem;
    text-align: center;
    color: #8b8680;
  }

  .error {
    color: #e85050;
  }

  .error-page a {
    color: #c9a55a;
    text-decoration: none;
  }
</style>
