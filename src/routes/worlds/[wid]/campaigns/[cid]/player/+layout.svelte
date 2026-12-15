<script lang="ts">
  import { page } from '$app/stores';
  import { setContext } from 'svelte';
  import { writable } from 'svelte/store';
  import { openCampaign, listCharacters } from '$lib/tauri';
  import type { Campaign, PlayerCharacter } from '$lib/tauri';

  let campaign = $state<Campaign | null>(null);
  let characters = $state<PlayerCharacter[]>([]);
  let selectedCharacterId = $state<string | null>(null);
  let error = $state('');

  // Expose selected character to child pages via context
  const characterStore = writable<string | null>(null);
  setContext('selectedCharacterId', characterStore);
  $effect(() => { characterStore.set(selectedCharacterId); });

  let { children } = $props();

  $effect(() => {
    const id = $page.params.cid ?? '';
    campaign = null;
    error = '';
    if (!id) {
      error = 'No campaign ID provided';
      return;
    }
    openCampaign(id)
      .then(c => { campaign = c; return listCharacters(); })
      .then(chars => {
        characters = chars.filter(c => c.status === 'approved');
        if (characters.length > 0 && !selectedCharacterId) {
          selectedCharacterId = characters[0].id;
        }
      })
      .catch(e => { error = String(e); });
  });
</script>

{#if error}
  <main class="error-page">
    <p class="error">{error}</p>
  </main>
{:else if !campaign}
  <main class="loading-page">
    <p>Opening campaign...</p>
  </main>
{:else}
  <div class="player-shell">
    <nav>
      <span class="campaign-title">{campaign.name}</span>
      <span class="player-badge">Player View</span>
      {#if characters.length > 0}
        <select class="char-select" bind:value={selectedCharacterId}>
          {#each characters as char}
            <option value={char.id}>{char.concept ?? char.player_name}</option>
          {/each}
        </select>
      {/if}
      <div class="nav-links">
        <a href="/worlds/{$page.params.wid}/campaigns/{campaign.id}/player" class="nav-link" data-sveltekit-reload>World</a>
        <a href="/worlds/{$page.params.wid}/campaigns/{campaign.id}/player/create" class="nav-link" data-sveltekit-reload>Create Character</a>
      </div>
    </nav>
    <div class="player-content">
      {@render children()}
    </div>
  </div>
{/if}

<style>
  .player-shell {
    min-height: 100vh;
    display: flex;
    flex-direction: column;
  }

  nav {
    display: flex;
    align-items: center;
    gap: 1rem;
    padding: 0.75rem 1.5rem;
    background: #1e1e1e;
    border-bottom: 1px solid #2a2a2a;
    position: sticky;
    top: 0;
    z-index: 50;
  }

  .campaign-title {
    font-size: 0.95rem;
    font-weight: 500;
    color: #f0ece4;
    letter-spacing: 0.03em;
  }

  .player-badge {
    font-size: 0.6rem;
    text-transform: uppercase;
    letter-spacing: 0.1em;
    color: #8ba55a;
    background: #252e18;
    padding: 0.15rem 0.5rem;
    border-radius: 3px;
  }

  .char-select {
    background: #2a2520;
    border: 1px solid #4a3f35;
    border-radius: 4px;
    color: #f0ece4;
    font-size: 0.8rem;
    padding: 0.25rem 0.5rem;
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

  .player-content {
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

  .error { color: #e85050; }
</style>
