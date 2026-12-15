<script lang="ts">
  import { page } from '$app/stores';
  import { goto } from '$app/navigation';
  import { openWorld, createCampaign } from '$lib/tauri';
  import type { World } from '$lib/tauri';
  import { onMount } from 'svelte';

  let world = $state<World | null>(null);
  let name = $state('');
  let gameSystem = $state<string | null>(null);
  let campaignSeed = $state('');
  let submitting = $state(false);
  let error = $state('');

  const wid = $derived($page.params.wid ?? '');

  onMount(async () => {
    try {
      world = await openWorld(wid);
    } catch (e) {
      error = String(e);
    }
  });

  async function handleSubmit(event: Event) {
    event.preventDefault();
    const trimmed = name.trim() || 'Untitled Campaign';
    submitting = true;
    error = '';
    try {
      const campaign = await createCampaign(
        wid,
        trimmed,
        gameSystem,
        campaignSeed.trim() || null,
      );
      goto(`/worlds/${wid}/campaigns/${campaign.id}`);
    } catch (e) {
      error = String(e);
      submitting = false;
    }
  }
</script>

<main>
  <header>
    <a href="/worlds/{wid}" class="back" data-sveltekit-reload>&larr; {world?.name ?? 'world'}</a>
    <h1>New Campaign</h1>
    <p class="subtitle">A campaign is a lens over {world?.name ?? 'this world'} — its own game system, focal pitch, sessions, and characters.</p>
  </header>

  {#if error}
    <p class="error">{error}</p>
  {/if}

  <form onsubmit={handleSubmit}>
    <label>
      <span>Campaign name <em>(renameable later)</em></span>
      <input type="text" bind:value={name} placeholder="e.g. Walkers of the Ninth Mile — or leave blank" autofocus />
    </label>

    <label>
      <span>Game system</span>
      <select bind:value={gameSystem}>
        <option value={null}>System-agnostic</option>
        <option value="ironsworn">Ironsworn</option>
        <option value="wwn">Worlds Without Number</option>
      </select>
    </label>

    <label>
      <span>Campaign seed <em>(optional — focal pitch)</em></span>
      <textarea
        bind:value={campaignSeed}
        rows="4"
        placeholder="What are these characters doing HERE, and why? 1–2 sentences. Distinct from the world's cosmogonic seed — this is the dramatic hook for this specific arc."
      ></textarea>
      <small>You can refine this later from the campaign overview.</small>
    </label>

    <div class="actions">
      <a href="/worlds/{wid}" class="cancel" data-sveltekit-reload>Cancel</a>
      <button type="submit" disabled={submitting}>
        {submitting ? 'Creating...' : 'Create Campaign'}
      </button>
    </div>
  </form>
</main>

<style>
  main { max-width: 560px; margin: 0 auto; padding: 3rem 1.5rem; }
  header { margin-bottom: 2rem; }
  .back {
    display: inline-block; margin-bottom: 1rem;
    color: #8b8680; text-decoration: none; font-size: 0.85rem;
  }
  .back:hover { color: #c9a55a; }
  h1 { font-size: 1.5rem; font-weight: 300; letter-spacing: 0.1em; margin: 0 0 0.5rem; color: #f0ece4; }
  .subtitle { color: #8b8680; font-size: 0.85rem; margin: 0; line-height: 1.5; }

  form { display: flex; flex-direction: column; gap: 1.25rem; }

  label { display: flex; flex-direction: column; gap: 0.4rem; font-size: 0.85rem; color: #b8b4ae; }
  label span em { color: #6b6560; font-style: italic; font-weight: normal; }

  input, textarea, select {
    padding: 0.7rem 1rem; background: #252525; border: 1px solid #3a3a3a;
    border-radius: 6px; color: #e8e6e3; font-size: 0.95rem; outline: none;
    font-family: inherit; transition: border-color 0.2s;
  }
  textarea { resize: vertical; line-height: 1.5; }
  input:focus, textarea:focus, select:focus { border-color: #c9a55a; }
  input::placeholder, textarea::placeholder { color: #6b6560; }

  small { color: #6b6560; font-size: 0.75rem; font-style: italic; }

  .actions { display: flex; justify-content: flex-end; gap: 0.75rem; align-items: center; }
  .cancel { color: #8b8680; text-decoration: none; font-size: 0.9rem; padding: 0.5rem 0.8rem; }
  .cancel:hover { color: #c9a55a; }

  button {
    padding: 0.7rem 1.2rem; background: #2a2520; border: 1px solid #4a3f35;
    border-radius: 6px; color: #c9a55a; font-size: 0.9rem; cursor: pointer;
    transition: background 0.2s, border-color 0.2s;
  }
  button:hover:not(:disabled) { background: #352e26; border-color: #c9a55a; }
  button:disabled { opacity: 0.4; cursor: default; }

  .error { color: #e85050; font-size: 0.85rem; margin-bottom: 1rem; }
</style>
