<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/stores';
  import { goto } from '$app/navigation';
  import { listSessions, createSession } from '$lib/tauri';
  import type { Session } from '$lib/tauri';

  let sessions = $state<Session[]>([]);
  let loading = $state(true);
  let error = $state('');
  let newTitle = $state('');
  let creating = $state(false);

  const worldId = $derived($page.params.wid);
  const campaignId = $derived($page.params.cid);

  onMount(async () => {
    try {
      sessions = await listSessions();
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  });

  async function handleCreate(event: Event) {
    event.preventDefault();
    const title = newTitle.trim() || `Session ${sessions.length + 1}`;
    creating = true;
    error = '';
    try {
      const session = await createSession(title);
      goto(`/worlds/${worldId}/campaigns/${campaignId}/sessions/${session.id}`, { replaceState: false });
    } catch (e) {
      error = String(e);
      creating = false;
    }
  }

  function statusBadge(status: string): string {
    switch (status) {
      case 'active': return 'active';
      case 'reviewing': return 'reviewing';
      case 'closed': return 'closed';
      default: return '';
    }
  }

  function sessionUrl(session: Session): string {
    if (session.status === 'active') {
      return `/worlds/${worldId}/campaigns/${campaignId}/sessions/${session.id}`;
    }
    return `/worlds/${worldId}/campaigns/${campaignId}/sessions/${session.id}/review`;
  }

  function formatDate(iso: string): string {
    try {
      return new Date(iso).toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' });
    } catch { return iso; }
  }
</script>

<div class="sessions-page">
  <div class="header">
    <h2>Sessions</h2>
  </div>

  <!-- New session form -->
  <form class="create-form" onsubmit={handleCreate}>
    <input
      type="text"
      placeholder="Session title (optional)..."
      bind:value={newTitle}
    />
    <button type="submit" disabled={creating}>
      {creating ? 'Starting...' : 'Start New Session'}
    </button>
  </form>

  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#if loading}
    <p class="empty">Loading...</p>
  {:else if sessions.length === 0}
    <p class="empty">No sessions yet. Start your first session above.</p>
  {:else}
    <div class="session-list">
      {#each sessions as session (session.id)}
        <a href={sessionUrl(session)} class="session-card" data-sveltekit-reload>
          <div class="session-top">
            <span class="session-number">#{session.session_number}</span>
            <span class="session-status {statusBadge(session.status)}">{session.status}</span>
            <span class="session-date">{formatDate(session.started_at)}</span>
          </div>
          <h4>{session.title}</h4>
          {#if session.summary}
            <p class="session-summary">{session.summary.slice(0, 120)}{session.summary.length > 120 ? '...' : ''}</p>
          {/if}
        </a>
      {/each}
    </div>
  {/if}
</div>

<style>
  .sessions-page { max-width: 700px; }
  .header { margin-bottom: 1rem; }
  h2 { font-size: 1.1rem; font-weight: 300; letter-spacing: 0.1em; color: #f0ece4; margin: 0; }

  .create-form {
    display: flex; gap: 0.5rem; margin-bottom: 1.5rem;
  }
  .create-form input {
    flex: 1; padding: 0.6rem 0.8rem; background: #252525; border: 1px solid #3a3a3a;
    border-radius: 6px; color: #e8e6e3; font-size: 0.85rem; font-family: inherit; outline: none;
  }
  .create-form input:focus { border-color: #c9a55a; }
  .create-form button {
    padding: 0.6rem 1.2rem; background: #2a2520; border: 1px solid #4a3f35;
    border-radius: 6px; color: #c9a55a; font-size: 0.85rem; cursor: pointer;
    white-space: nowrap;
  }
  .create-form button:hover { background: #352e26; border-color: #c9a55a; }
  .create-form button:disabled { opacity: 0.4; cursor: default; }

  .empty { text-align: center; color: #6b6560; padding: 2rem 0; font-style: italic; }
  .error { color: #e85050; font-size: 0.85rem; margin-bottom: 0.5rem; }

  .session-list { display: flex; flex-direction: column; gap: 0.5rem; }
  .session-card {
    display: block; padding: 0.75rem 1rem; background: #222; border: 1px solid #333;
    border-radius: 8px; text-decoration: none; color: inherit; transition: border-color 0.2s;
  }
  .session-card:hover { border-color: #4a3f35; }

  .session-top { display: flex; gap: 0.5rem; align-items: center; margin-bottom: 0.3rem; }
  .session-number { font-size: 0.75rem; color: #c9a55a; font-weight: 600; }
  .session-status {
    font-size: 0.6rem; text-transform: uppercase; letter-spacing: 0.06em;
    padding: 0.1rem 0.4rem; border-radius: 3px;
  }
  .session-status.active { color: #5dba5d; background: #1a2e1a; }
  .session-status.reviewing { color: #d4a843; background: #2a2520; }
  .session-status.closed { color: #8b8680; background: #1e1e1e; }
  .session-date { font-size: 0.7rem; color: #6b6560; margin-left: auto; }

  h4 { margin: 0; font-size: 0.9rem; font-weight: 500; color: #f0ece4; }
  .session-summary { margin: 0.3rem 0 0; font-size: 0.8rem; color: #a8a4a0; line-height: 1.4; }
</style>
