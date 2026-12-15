<script lang="ts">
  import { page } from '$app/stores';
  import { openWorld } from '$lib/tauri';
  import type { World } from '$lib/tauri';

  let world = $state<World | null>(null);
  let error = $state('');

  let { children } = $props();

  // Only open the world when not inside a campaign (the nested campaign
  // layout handles open_campaign, which auto-opens the parent world).
  const inCampaign = $derived($page.url.pathname.includes('/campaigns/'));

  $effect(() => {
    if (inCampaign) return;
    const wid = $page.params.wid ?? '';
    world = null;
    error = '';
    if (!wid) {
      error = 'No world ID provided';
      return;
    }
    openWorld(wid)
      .then(w => { world = w; })
      .catch(e => { error = String(e); });
  });

  const backTarget = $derived.by(() => {
    const wid = $page.params.wid ?? '';
    const path = $page.url.pathname;
    const worldRoot = `/worlds/${wid}`;
    if (path === worldRoot || path === `${worldRoot}/`) return '/';
    if (/^\/worlds\/[^/]+\/cards\/[^/]+/.test(path)) return `${worldRoot}/cards`;
    if (path.startsWith(`${worldRoot}/campaigns/`)) return worldRoot;
    if (path.startsWith(`${worldRoot}/`)) return worldRoot;
    return '/';
  });
</script>

{#if inCampaign}
  {@render children()}
{:else if error}
  <main class="error-page">
    <p class="error">{error}</p>
    <a href="/worlds">&larr; Back to worlds</a>
  </main>
{:else if !world}
  <main class="loading-page">
    <p>Opening world...</p>
  </main>
{:else}
  <div class="world-shell">
    <nav>
      <a href={backTarget} class="back" data-sveltekit-reload>&larr;</a>
      <span class="world-label">World</span>
      <span class="world-title">{world.name}</span>
      <div class="nav-links">
        <a href="/worlds/{world.id}" class="nav-link" data-sveltekit-reload>Overview</a>
        <a href="/worlds/{world.id}/seed" class="nav-link" data-sveltekit-reload>Seed</a>
        <a href="/worlds/{world.id}/cards" class="nav-link" data-sveltekit-reload>Cards</a>
        <a href="/worlds/{world.id}/primitives" class="nav-link" data-sveltekit-reload>Primitives</a>
      </div>
    </nav>
    <div class="world-content">
      {@render children()}
    </div>
  </div>
{/if}

<style>
  .world-shell {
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

  .world-label {
    font-size: 0.65rem;
    padding: 0.15rem 0.45rem;
    background: #2a2520;
    border: 1px solid #4a3f35;
    border-radius: 3px;
    color: #c9a55a;
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  .world-title {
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

  .world-content {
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
