<script lang="ts">
  import { onMount } from 'svelte';
  import { goto } from '$app/navigation';
  import {
    listWorlds, createWorld, deleteWorld,
    listTrashedWorlds, restoreWorld, purgeWorld,
    listCampaigns, listTrashedCampaigns,
    deleteCampaign, restoreCampaign, purgeCampaign,
  } from '$lib/tauri';
  import type { World, Campaign } from '$lib/tauri';

  let worlds = $state<World[]>([]);
  let campaignsByWorld = $state<Record<string, Campaign[]>>({});
  let trashedWorlds = $state<World[]>([]);
  let trashedCampaigns = $state<Campaign[]>([]);
  let newWorldName = $state('');
  let loading = $state(true);
  let showTrash = $state(false);
  let error = $state('');

  async function reload() {
    try {
      const [ws, cs, tws, tcs] = await Promise.all([
        listWorlds(), listCampaigns(),
        listTrashedWorlds(), listTrashedCampaigns(),
      ]);
      worlds = ws;
      const grouped: Record<string, Campaign[]> = {};
      for (const w of ws) grouped[w.id] = [];
      for (const c of cs) {
        if (!grouped[c.world_id]) grouped[c.world_id] = [];
        grouped[c.world_id].push(c);
      }
      campaignsByWorld = grouped;
      trashedWorlds = tws;
      trashedCampaigns = tcs;
    } catch (e) {
      error = String(e);
    }
  }

  onMount(async () => {
    await reload();
    loading = false;
  });

  async function handleCreateWorld(event: Event) {
    event.preventDefault();
    const name = newWorldName.trim() || 'Untitled World';
    error = '';
    try {
      const world = await createWorld(name);
      newWorldName = '';
      goto(`/worlds/${world.id}/seed`);
    } catch (e) {
      error = String(e);
    }
  }

  async function handleDeleteWorld(id: string) {
    if (!confirm('Move this world (and all its campaigns) to trash?')) return;
    try {
      await deleteWorld(id);
      await reload();
    } catch (e) {
      error = String(e);
    }
  }

  async function handleRestoreWorld(id: string) {
    try {
      await restoreWorld(id);
      await reload();
    } catch (e) {
      error = String(e);
    }
  }

  async function handlePurgeWorld(id: string) {
    if (!confirm('Permanently delete this world and all its campaigns? This cannot be undone.')) return;
    try {
      await purgeWorld(id);
      await reload();
    } catch (e) {
      error = String(e);
    }
  }

  async function handleDeleteCampaign(id: string) {
    try {
      await deleteCampaign(id);
      await reload();
    } catch (e) {
      error = String(e);
    }
  }

  async function handleRestoreCampaign(id: string) {
    try {
      await restoreCampaign(id);
      await reload();
    } catch (e) {
      error = String(e);
    }
  }

  async function handlePurgeCampaign(id: string) {
    if (!confirm('Permanently delete this campaign? This cannot be undone.')) return;
    try {
      await purgeCampaign(id);
      await reload();
    } catch (e) {
      error = String(e);
    }
  }

  function daysUntilPurge(deletedAt: string): number {
    const deleted = new Date(deletedAt);
    const purgeDate = new Date(deleted.getTime() + 14 * 24 * 60 * 60 * 1000);
    const now = new Date();
    return Math.max(0, Math.ceil((purgeDate.getTime() - now.getTime()) / (24 * 60 * 60 * 1000)));
  }
</script>

<main>
  <header>
    <h1>Kyma</h1>
    <p class="subtitle">GM Companion</p>
  </header>

  <section class="playground-entry">
    <a class="playground-link" href="/playground">Playground - pick an imported character, chat immediately</a>
  </section>

  <section class="worlds">
    <form class="new-world" onsubmit={handleCreateWorld}>
      <input
        type="text"
        placeholder="Name a new world (or leave blank — you can rename later)..."
        bind:value={newWorldName}
      />
      <button type="submit">New World</button>
    </form>

    {#if error}
      <p class="error">{error}</p>
    {/if}

    {#if loading}
      <p class="empty">Loading...</p>
    {:else if worlds.length === 0}
      <p class="empty">No worlds yet. Name your first one above — then plant its cosmogonic seed and spin up a campaign in it.</p>
    {:else}
      <ul class="world-list">
        {#each worlds as world (world.id)}
          {@const campaigns = campaignsByWorld[world.id] ?? []}
          <li class="world-item">
            <div class="world-row">
              <a href="/worlds/{world.id}" class="world-link">
                <span class="world-name">{world.name}</span>
                {#if world.seed_preview}
                  <span class="world-seed-preview">{world.seed_preview}</span>
                {:else}
                  <span class="world-seed-preview empty-seed">No seed planted yet</span>
                {/if}
              </a>
              <span class="campaign-count">{campaigns.length} {campaigns.length === 1 ? 'campaign' : 'campaigns'}</span>
              <button class="delete-btn" onclick={() => handleDeleteWorld(world.id)} title="Move to trash">&times;</button>
            </div>
            <ul class="campaign-list">
              {#each campaigns as campaign (campaign.id)}
                <li class="campaign-item">
                  <a href="/worlds/{world.id}/campaigns/{campaign.id}" class="campaign-link">
                    <span class="campaign-name">{campaign.name}</span>
                    {#if campaign.game_system}
                      <span class="system-badge">{campaign.game_system}</span>
                    {/if}
                    {#if campaign.campaign_seed_preview}
                      <span class="seed-preview">{campaign.campaign_seed_preview}</span>
                    {/if}
                  </a>
                  <button class="delete-btn small" onclick={() => handleDeleteCampaign(campaign.id)} title="Move to trash">&times;</button>
                </li>
              {/each}
              <li class="new-campaign-row">
                <a href="/worlds/{world.id}/campaigns/new" class="new-campaign-link">+ New campaign in this world</a>
              </li>
            </ul>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  {#if trashedWorlds.length > 0 || trashedCampaigns.length > 0}
    <section class="trash">
      <button class="trash-toggle" onclick={() => showTrash = !showTrash}>
        {showTrash ? '▾' : '▸'} Trash ({trashedWorlds.length + trashedCampaigns.length})
      </button>
      {#if showTrash}
        {#if trashedWorlds.length > 0}
          <h3 class="trash-heading">Worlds</h3>
          <ul class="trashed-list">
            {#each trashedWorlds as world (world.id)}
              <li>
                <span class="trashed-name">{world.name}</span>
                <span class="trash-info">
                  {#if world.deleted_at}{daysUntilPurge(world.deleted_at)}d until purge{/if}
                </span>
                <div class="trash-actions">
                  <button class="restore-btn" onclick={() => handleRestoreWorld(world.id)}>Restore</button>
                  <button class="purge-btn" onclick={() => handlePurgeWorld(world.id)}>Delete</button>
                </div>
              </li>
            {/each}
          </ul>
        {/if}
        {#if trashedCampaigns.length > 0}
          <h3 class="trash-heading">Campaigns</h3>
          <ul class="trashed-list">
            {#each trashedCampaigns as campaign (campaign.id)}
              <li>
                <span class="trashed-name">{campaign.name}</span>
                <span class="trash-info">
                  {#if campaign.deleted_at}{daysUntilPurge(campaign.deleted_at)}d until purge{/if}
                </span>
                <div class="trash-actions">
                  <button class="restore-btn" onclick={() => handleRestoreCampaign(campaign.id)}>Restore</button>
                  <button class="purge-btn" onclick={() => handlePurgeCampaign(campaign.id)}>Delete</button>
                </div>
              </li>
            {/each}
          </ul>
        {/if}
      {/if}
    </section>
  {/if}
</main>

<style>
  main {
    max-width: 720px;
    margin: 0 auto;
    padding: 3rem 1.5rem;
  }

  header {
    margin-bottom: 3rem;
  }

  h1 {
    font-size: 2rem;
    font-weight: 300;
    letter-spacing: 0.15em;
    margin: 0;
    color: #f0ece4;
  }

  .subtitle {
    font-size: 0.85rem;
    color: #8b8680;
    margin: 0.25rem 0 0;
    letter-spacing: 0.05em;
  }

  .new-world {
    display: flex;
    gap: 0.5rem;
    margin-bottom: 2rem;
  }

  input {
    flex: 1;
    padding: 0.7rem 1rem;
    background: #252525;
    border: 1px solid #3a3a3a;
    border-radius: 6px;
    color: #e8e6e3;
    font-size: 0.95rem;
    outline: none;
    transition: border-color 0.2s;
  }

  input:focus { border-color: #c9a55a; }
  input::placeholder { color: #6b6560; }

  button {
    padding: 0.7rem 1.2rem;
    background: #2a2520;
    border: 1px solid #4a3f35;
    border-radius: 6px;
    color: #c9a55a;
    font-size: 0.9rem;
    cursor: pointer;
    transition: background 0.2s, border-color 0.2s;
  }

  button:hover:not(:disabled) {
    background: #352e26;
    border-color: #c9a55a;
  }

  button:disabled { opacity: 0.4; cursor: default; }

  .world-list {
    list-style: none;
    padding: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
  }

  .world-item {
    background: #202020;
    border: 1px solid #333;
    border-radius: 8px;
    padding: 0.5rem 0;
  }

  .world-row {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    padding: 0.5rem 1rem;
  }

  .world-link {
    flex: 1;
    text-decoration: none;
    color: inherit;
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }

  .world-name {
    font-size: 1.05rem;
    font-weight: 500;
    color: #f0ece4;
  }

  .world-seed-preview {
    font-size: 0.78rem;
    color: #8b8680;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .empty-seed {
    font-style: italic;
    color: #5a5550;
  }

  .campaign-count {
    font-size: 0.75rem;
    color: #6b6560;
    white-space: nowrap;
  }

  .delete-btn {
    background: none;
    border: none;
    color: #5a5550;
    font-size: 1.3rem;
    padding: 0.3rem 0.6rem;
    line-height: 1;
  }

  .delete-btn.small {
    font-size: 1rem;
    padding: 0.2rem 0.5rem;
  }

  .delete-btn:hover {
    color: #e85050;
    background: none;
    border: none;
  }

  .campaign-list {
    list-style: none;
    padding: 0 0.75rem 0.25rem 1.75rem;
    margin: 0.25rem 0 0;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    border-left: 1px dashed #2e2a24;
    margin-left: 1.25rem;
  }

  .campaign-item {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .campaign-link {
    flex: 1;
    text-decoration: none;
    color: inherit;
    padding: 0.4rem 0.6rem;
    border-radius: 4px;
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
    transition: background 0.15s;
  }

  .campaign-link:hover { background: #252525; }

  .campaign-name {
    color: #e0dcd4;
    font-size: 0.92rem;
  }

  .system-badge {
    font-size: 0.62rem;
    padding: 0.1rem 0.4rem;
    background: #2a2520;
    border: 1px solid #4a3f35;
    border-radius: 3px;
    color: #c9a55a;
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  .seed-preview {
    color: #8b8680;
    font-size: 0.75rem;
    font-style: italic;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex-basis: 100%;
  }

  .new-campaign-row {
    padding-top: 0.25rem;
  }

  .new-campaign-link {
    display: inline-block;
    padding: 0.35rem 0.6rem;
    font-size: 0.8rem;
    color: #8b8680;
    text-decoration: none;
    border-radius: 4px;
    transition: color 0.15s, background 0.15s;
  }

  .new-campaign-link:hover {
    color: #c9a55a;
    background: #2a2520;
  }

  .empty {
    color: #6b6560;
    text-align: center;
    padding: 2rem 0;
    font-style: italic;
  }

  .error {
    color: #e85050;
    font-size: 0.85rem;
    margin-bottom: 1rem;
  }

  .trash {
    margin-top: 2rem;
    border-top: 1px solid #2a2a2a;
    padding-top: 1rem;
  }

  .trash-toggle {
    background: none;
    border: none;
    color: #6b6560;
    font-size: 0.85rem;
    padding: 0.3rem 0;
  }

  .trash-toggle:hover {
    color: #8b8680;
    background: none;
    border: none;
  }

  .trash-heading {
    font-size: 0.75rem;
    color: #6b6560;
    text-transform: uppercase;
    letter-spacing: 0.1em;
    margin: 1rem 0 0.5rem;
  }

  .trashed-list {
    list-style: none;
    padding: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .trashed-list li {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    padding: 0.5rem 1rem;
    background: #1e1e1e;
    border: 1px solid #2a2a2a;
    border-radius: 4px;
    opacity: 0.7;
  }

  .trashed-name {
    flex: 1;
    color: #8b8680;
    text-decoration: line-through;
    font-size: 0.9rem;
  }

  .trash-info {
    font-size: 0.72rem;
    color: #5a5550;
    font-style: italic;
  }

  .trash-actions {
    display: flex;
    gap: 0.3rem;
  }

  .restore-btn {
    background: none;
    border: 1px solid #3a5a3a;
    color: #6a9a6a;
    font-size: 0.72rem;
    padding: 0.25rem 0.55rem;
    border-radius: 4px;
  }

  .restore-btn:hover {
    background: #2a3a2a;
    border-color: #6a9a6a;
  }

  .purge-btn {
    background: none;
    border: 1px solid #5a3a3a;
    color: #9a6a6a;
    font-size: 0.72rem;
    padding: 0.25rem 0.55rem;
    border-radius: 4px;
  }

  .purge-btn:hover {
    background: #3a2a2a;
    border-color: #e85050;
    color: #e85050;
  }

  .playground-entry {
    margin-bottom: 1.5rem;
  }

  .playground-link {
    display: block;
    padding: 0.9rem 1rem;
    background: #202020;
    border: 1px solid #4a3f35;
    border-radius: 8px;
    color: #c9a55a;
    text-decoration: none;
    font-size: 0.95rem;
    transition: background 0.2s, border-color 0.2s;
  }

  .playground-link:hover {
    background: #2a2520;
    border-color: #c9a55a;
  }
</style>
