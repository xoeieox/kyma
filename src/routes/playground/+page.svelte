<script lang="ts">
  import { onMount } from 'svelte';
  import { goto } from '$app/navigation';
  import { playgroundRoster, playgroundEnter, playgroundGreetings } from '$lib/tauri';
  import type { PlaygroundRosterEntry, GreetingOption } from '$lib/tauri';

  let roster = $state<PlaygroundRosterEntry[]>([]);
  let loading = $state(true);
  let busyId = $state('');
  let error = $state('');

  // r7 SS5: world filter over the roster (the roster spans every visible
  // world; the filter is a view - the CPU keeps the single hidden backing).
  let worldFilter = $state('all');
  const worldOptions = $derived.by(() => {
    const seen = new Map<string, string>();
    for (const e of roster) seen.set(e.world_id, e.world_name);
    return [{ id: 'all', name: 'All worlds' }, ...[...seen].map(([id, name]) => ({ id, name }))];
  });
  const shownRoster = $derived(worldFilter === 'all' ? roster : roster.filter(e => e.world_id === worldFilter));

  // r7 SS1: greeting picker. Options come from the SAME whitelisted ladder
  // the backend uses (0 = first_mes, N>=1 = alternate_greetings); nothing
  // is fabricated in the UI.
  let greetOpts = $state<Record<string, GreetingOption[]>>({});
  let greetSel = $state<Record<string, number>>({});
  let greetBusy = $state<string>('');

  async function loadGreetings(entry: PlaygroundRosterEntry) {
    if (greetOpts[entry.character_id]) return;
    greetBusy = entry.character_id;
    error = '';
    try {
      const opts = await playgroundGreetings(entry.world_id, entry.character_id);
      if (opts.length === 0) {
        // No greeting content on the card: the session opens with the
        // blessed opener (character voice) - CPU-side, nothing to pick.
        greetOpts[entry.character_id] = [];
      } else {
        greetOpts[entry.character_id] = opts;
        greetSel[entry.character_id] = opts[0].greeting_index;
      }
    } catch (e) {
      console.error('playground: failed to load greetings', e);
      error = 'Could not load greeting options. Please try again.';
    } finally {
      greetBusy = '';
    }
  }

  onMount(async () => {
    try {
      roster = await playgroundRoster();
    } catch (e) {
      // polish:UX-4a friendly copy; raw detail stays in the console
      console.error('playground: failed to load roster', e);
      error = 'Could not load your characters. Please try again.';
    } finally {
      loading = false;
    }
  });

  async function handleEnter(entry: PlaygroundRosterEntry) {
    busyId = entry.character_id;
    error = '';
    try {
      const result = await playgroundEnter(
        entry.world_id,
        entry.character_id,
        greetSel[entry.character_id] ?? undefined,
      );
      await goto(`/worlds/${result.world_id}/campaigns/${result.campaign_id}/sessions/${result.session_id}`);
    } catch (e) {
      // polish:UX-4b friendly copy; raw detail stays in the console
      console.error('playground: failed to enter chat', e);
      error = 'Could not open the playground chat. Please try again.';
      busyId = '';
    }
  }
</script>

<main>
  <header>
    <h1>Playground</h1>
    <p class="subtitle">Pick a character and chat immediately - no setup, no ceremony.</p>
  </header>

  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#if loading}
    <p class="empty">Loading...</p>
  {:else if roster.length === 0}
    <!-- polish:UX-2 actionable empty state with one clear CTA -->
    <div class="empty">
      <p>No imported characters yet.</p>
      <button class="import-cta" onclick={() => goto('/play')}>Import a character card</button>
      <p class="empty-hint">Pick a world, open its cards, and import a character - then come back here.</p>
    </div>
  {:else if worldFilter !== 'all' && shownRoster.length === 0}
    <p class="empty">No imported characters in this world.</p>
  {:else}
    <label class="world-filter">
      <span class="world-filter-label">World</span>
      <select bind:value={worldFilter} aria-label="Filter roster by world">
        {#each worldOptions as w (w.id)}
          <option value={w.id}>{w.name}</option>
        {/each}
      </select>
    </label>
    <ul class="roster">
      {#each shownRoster as entry (entry.character_id)}
        <li class="roster-item">
          <div class="roster-info">
            <span class="roster-name">{entry.title}</span>
            <span class="roster-world">{entry.world_name}</span>
          </div>
          <div class="row-actions">
            {#if greetOpts[entry.character_id] && greetOpts[entry.character_id].length > 0}
              <select
                class="greeting-select"
                bind:value={greetSel[entry.character_id]}
                aria-label={`Opening greeting for ${entry.title}`}
              >
                {#each greetOpts[entry.character_id] as opt (opt.greeting_index)}
                  <option value={opt.greeting_index}>
                    {opt.content.length > 48 ? opt.content.slice(0, 48) + '…' : opt.content}
                  </option>
                {/each}
              </select>
            {:else}
              <button
                class="greet-btn"
                onclick={() => loadGreetings(entry)}
                disabled={greetBusy !== ''}
                aria-label={`Load greeting options for ${entry.title}`}
              >
                {greetBusy === entry.character_id ? 'Loading…' : 'Greetings'}
              </button>
            {/if}
            <button
              class="chat-btn"
              onclick={() => handleEnter(entry)}
              disabled={busyId !== ''}
              aria-label={`Chat as ${entry.title}`}
            >
              {busyId === entry.character_id ? 'Opening...' : 'Chat'}
            </button>
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</main>

<style>
  main {
    max-width: 640px;
    margin: 0 auto;
    padding: 3rem 1.5rem;
  }

  header {
    margin-bottom: 2rem;
  }

  h1 {
    font-size: 1.6rem;
    font-weight: 300;
    letter-spacing: 0.12em;
    margin: 0;
    color: #f0ece4;
  }

  .subtitle {
    font-size: 0.85rem;
    color: #8b8680;
    margin: 0.4rem 0 0;
  }

  .error {
    color: #e85050;
    font-size: 0.85rem;
    margin-bottom: 1rem;
  }

  .empty {
    color: #6b6560;
    text-align: center;
    padding: 2rem 0;
  }

  .empty p {
    font-style: italic;
  }

  .import-cta {
    margin: 0.6rem auto;
    padding: 0.5rem 1.1rem;
    background: #2a2723;
    color: #f0ece4;
    border: 1px solid #4a4540;
    border-radius: 6px;
    cursor: pointer;
    font: inherit;
  }

  .import-cta:hover {
    border-color: #7a746c;
  }

  .empty-hint {
    font-size: 0.75rem;
    color: #55504a;
  }

  .roster {
    list-style: none;
    padding: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }

  .roster-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    background: #202020;
    border: 1px solid #333;
    border-radius: 8px;
    padding: 0.75rem 1rem;
  }

  .roster-info {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
    min-width: 0;
  }

  .roster-name {
    color: #f0ece4;
    font-size: 0.98rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .roster-world {
    color: #6b6560;
    font-size: 0.75rem;
  }

  .world-filter {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin-bottom: 0.9rem;
    color: #8b8680;
    font-size: 0.8rem;
  }

  .world-filter select,
  .greeting-select {
    background: #202020;
    color: #f0ece4;
    border: 1px solid #3a3530;
    border-radius: 6px;
    padding: 0.35rem 0.5rem;
    font: inherit;
    font-size: 0.8rem;
    max-width: 320px;
  }

  .row-actions {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .greet-btn {
    padding: 0.4rem 0.8rem;
    background: none;
    border: 1px solid #3a3530;
    border-radius: 6px;
    color: #8b8680;
    font-size: 0.78rem;
    cursor: pointer;
    white-space: nowrap;
  }

  .greet-btn:hover:not(:disabled) {
    color: #c9a55a;
    border-color: #c9a55a;
  }

  .greet-btn:disabled {
    opacity: 0.4;
    cursor: default;
  }

  .chat-btn {
    padding: 0.5rem 1.1rem;
    background: #2a2520;
    border: 1px solid #4a3f35;
    border-radius: 6px;
    color: #c9a55a;
    font-size: 0.85rem;
    cursor: pointer;
    transition: background 0.2s, border-color 0.2s;
    white-space: nowrap;
  }

  .chat-btn:hover:not(:disabled) {
    background: #352e26;
    border-color: #c9a55a;
  }

  .chat-btn:disabled {
    opacity: 0.4;
    cursor: default;
  }
</style>
