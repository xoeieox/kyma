<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/stores';
  import { openCampaign, renameCampaign, updateCampaignSeed, listCampaignPlotSeedCards, listSessions, listCharacters } from '$lib/tauri';
  import type { Campaign, WorldCard, Session, PlayerCharacter } from '$lib/tauri';

  let campaign = $state<Campaign | null>(null);
  let plotSeeds = $state<WorldCard[]>([]);
  let sessions = $state<Session[]>([]);
  let characters = $state<PlayerCharacter[]>([]);
  let editingSeed = $state(false);
  let seedDraft = $state('');
  let editingName = $state(false);
  let nameDraft = $state('');
  let savingName = $state(false);
  let cancellingName = $state(false);
  let saving = $state(false);
  let error = $state('');

  const wid = $derived($page.params.wid ?? '');
  const cid = $derived($page.params.cid ?? '');

  async function reload() {
    try {
      campaign = await openCampaign(cid);
      [plotSeeds, sessions, characters] = await Promise.all([
        listCampaignPlotSeedCards(cid),
        listSessions(),
        listCharacters(),
      ]);
    } catch (e) {
      error = String(e);
    }
  }

  onMount(reload);

  function startEdit() {
    if (!campaign) return;
    seedDraft = campaign.campaign_seed ?? '';
    editingSeed = true;
  }

  async function saveSeed() {
    if (!campaign) return;
    saving = true;
    error = '';
    try {
      campaign = await updateCampaignSeed(campaign.id, seedDraft);
      editingSeed = false;
    } catch (e) {
      error = String(e);
    } finally {
      saving = false;
    }
  }

  function startRename() {
    if (!campaign) return;
    nameDraft = campaign.name;
    editingName = true;
  }

  async function saveName() {
    if (cancellingName) { cancellingName = false; return; }
    if (!campaign) return;
    const trimmed = nameDraft.trim();
    if (!trimmed || trimmed === campaign.name) {
      editingName = false;
      return;
    }
    savingName = true;
    error = '';
    try {
      campaign = await renameCampaign(campaign.id, trimmed);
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
  {#if error}<p class="error">{error}</p>{/if}
  {#if !campaign}
    <p class="loading">Loading...</p>
  {:else}
    <!-- Campaign name (inline editable) -->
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
          {campaign.name}
          <span class="rename-hint">✎</span>
        </button>
      {/if}
    </section>

    <!-- Campaign seed -->
    <section class="seed-section">
      <div class="section-head">
        <h2>Campaign Seed</h2>
        {#if !editingSeed}
          <button class="edit-btn" onclick={startEdit}>Edit</button>
        {/if}
      </div>
      {#if editingSeed}
        <textarea
          bind:value={seedDraft}
          rows="4"
          placeholder="What are these characters doing HERE, and why?"
        ></textarea>
        <div class="edit-actions">
          <button class="cancel" onclick={() => { editingSeed = false; }}>Cancel</button>
          <button class="save" disabled={saving} onclick={saveSeed}>{saving ? 'Saving...' : 'Save'}</button>
        </div>
      {:else if campaign.campaign_seed}
        <blockquote>{campaign.campaign_seed}</blockquote>
      {:else}
        <p class="empty-seed">
          No campaign seed yet. The campaign seed is the focal pitch — one or two sentences about what these characters are doing HERE, and why. Distinct from the world's cosmogonic seed.
        </p>
        <button class="plant-btn" onclick={startEdit}>Plant the campaign seed</button>
      {/if}
    </section>

    <!-- Stats -->
    <section class="stats-row">
      <div class="stat">
        <span class="stat-value">{plotSeeds.length}</span>
        <span class="stat-label">plot seeds</span>
      </div>
      <div class="stat">
        <span class="stat-value">{sessions.length}</span>
        <span class="stat-label">sessions</span>
      </div>
      <div class="stat">
        <span class="stat-value">{characters.length}</span>
        <span class="stat-label">characters</span>
      </div>
    </section>

    <!-- Plot seeds shortcut -->
    <section class="plot-seeds-section">
      <div class="section-head">
        <h3>Plot Seeds</h3>
        <a class="link-btn" href="/worlds/{wid}/campaigns/{cid}/plot-seeds" data-sveltekit-reload>Flag cards</a>
      </div>
      {#if plotSeeds.length === 0}
        <p class="hint">No plot seeds yet. Flag world cards that should seed player character creation scenarios for this campaign.</p>
      {:else}
        <ul class="seed-list">
          {#each plotSeeds as card (card.id)}
            <li>
              <a href="/worlds/{wid}/cards/{card.id}" data-sveltekit-reload>
                <span class="seed-title">{card.title}</span>
                <span class="seed-type">{card.card_type}</span>
              </a>
            </li>
          {/each}
        </ul>
      {/if}
    </section>

    <!-- Quick nav -->
    <nav class="quick-nav">
      <a href="/worlds/{wid}/campaigns/{cid}/sessions" data-sveltekit-reload>Sessions →</a>
      <a href="/worlds/{wid}/campaigns/{cid}/characters" data-sveltekit-reload>Characters →</a>
      <a href="/worlds/{wid}/campaigns/{cid}/threads" data-sveltekit-reload>Threads →</a>
      <a href="/worlds/{wid}/campaigns/{cid}/player" data-sveltekit-reload>Player View →</a>
    </nav>
  {/if}
</div>

<style>
  .overview { max-width: 640px; margin: 0 auto; }
  .loading { text-align: center; color: #6b6560; }
  .error { color: #e85050; font-size: 0.85rem; margin-bottom: 0.5rem; }

  .section-head { display: flex; align-items: baseline; justify-content: space-between; margin-bottom: 0.5rem; }
  h2 { font-size: 1.1rem; font-weight: 300; letter-spacing: 0.1em; color: #f0ece4; margin: 0; }
  h3 { font-size: 0.9rem; font-weight: 500; color: #b8b4ae; text-transform: uppercase; letter-spacing: 0.08em; margin: 0; }

  .seed-section { margin-bottom: 2rem; }
  blockquote {
    border-left: 3px solid #c9a55a; padding: 0.75rem 1rem; margin: 0;
    background: #1e1e1e; color: #e0dcd4; font-size: 0.95rem; line-height: 1.5;
  }
  textarea {
    width: 100%; padding: 0.7rem 1rem; background: #252525; border: 1px solid #3a3a3a;
    border-radius: 6px; color: #e8e6e3; font-size: 0.95rem; font-family: inherit;
    line-height: 1.5; resize: vertical; outline: none;
  }
  textarea:focus { border-color: #c9a55a; }
  .empty-seed { color: #6b6560; font-style: italic; font-size: 0.88rem; line-height: 1.5; margin: 0 0 0.75rem; }

  button, .plant-btn, .edit-btn, .save, .cancel {
    padding: 0.5rem 0.9rem; background: #2a2520; border: 1px solid #4a3f35;
    border-radius: 5px; color: #c9a55a; font-size: 0.8rem; cursor: pointer;
    transition: background 0.15s, border-color 0.15s;
  }
  .plant-btn { padding: 0.6rem 1rem; font-size: 0.85rem; }
  .edit-btn { padding: 0.3rem 0.7rem; font-size: 0.75rem; }
  button:hover:not(:disabled) { background: #352e26; border-color: #c9a55a; }
  button:disabled { opacity: 0.4; cursor: default; }
  .cancel { background: transparent; border-color: #3a3a3a; color: #8b8680; }

  .edit-actions { display: flex; gap: 0.5rem; justify-content: flex-end; margin-top: 0.5rem; }

  .stats-row {
    display: flex; gap: 2rem; padding: 1rem 0; margin-bottom: 2rem;
    border-top: 1px solid #2a2a2a; border-bottom: 1px solid #2a2a2a;
  }
  .stat { display: flex; flex-direction: column; gap: 0.1rem; }
  .stat-value { font-size: 1.4rem; font-weight: 300; color: #f0ece4; }
  .stat-label { font-size: 0.72rem; color: #6b6560; text-transform: uppercase; letter-spacing: 0.08em; }

  .plot-seeds-section { margin-bottom: 2rem; }
  .link-btn {
    padding: 0.3rem 0.7rem; background: transparent; border: 1px solid #4a3f35;
    border-radius: 4px; color: #c9a55a; font-size: 0.75rem; text-decoration: none;
    transition: background 0.15s;
  }
  .link-btn:hover { background: #2a2520; }
  .hint { color: #6b6560; font-style: italic; font-size: 0.85rem; line-height: 1.5; }
  .seed-list { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 0.35rem; }
  .seed-list a {
    display: flex; align-items: center; gap: 0.6rem; padding: 0.5rem 0.75rem;
    background: #1e1e1e; border: 1px solid #2a2a2a; border-radius: 4px;
    text-decoration: none; color: inherit; transition: border-color 0.15s;
  }
  .seed-list a:hover { border-color: #4a3f35; }
  .seed-title { color: #e0dcd4; font-size: 0.9rem; flex: 1; }
  .seed-type { color: #8b8680; font-size: 0.72rem; text-transform: uppercase; letter-spacing: 0.05em; }

  .quick-nav {
    display: flex; flex-wrap: wrap; gap: 0.75rem; margin-top: 1rem;
    padding-top: 1rem; border-top: 1px solid #2a2a2a;
  }
  .quick-nav a {
    color: #8b8680; text-decoration: none; font-size: 0.85rem;
    padding: 0.4rem 0.8rem; border-radius: 4px; transition: color 0.15s, background 0.15s;
  }
  .quick-nav a:hover { color: #c9a55a; background: #2a2520; }

  .name-section { margin-bottom: 1.25rem; }
  .name-btn {
    background: transparent; border: none; padding: 0.35rem 0;
    font-size: 1.5rem; font-weight: 300; letter-spacing: 0.08em; color: #f0ece4;
    cursor: text; display: inline-flex; align-items: baseline; gap: 0.6rem;
    text-align: left; font-family: inherit;
  }
  .rename-hint { color: #5a5550; font-size: 0.75rem; opacity: 0; transition: opacity 0.15s; }
  .name-btn:hover .rename-hint { opacity: 1; }
  .name-input {
    width: 100%; max-width: 480px;
    padding: 0.35rem 0.6rem; background: #252525; border: 1px solid #4a3f35;
    border-radius: 5px; color: #f0ece4; font-size: 1.4rem; font-weight: 300;
    letter-spacing: 0.08em; outline: none; font-family: inherit;
  }
  .name-input:focus { border-color: #c9a55a; }
</style>
