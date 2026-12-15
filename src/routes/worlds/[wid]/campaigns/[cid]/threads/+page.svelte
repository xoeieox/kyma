<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/stores';
  import { surfaceThreads, getWorldSummary, listSessions } from '$lib/tauri';
  import type { SurfacedThread, WorldSummary, Session } from '$lib/tauri';

  const worldId = $derived($page.params.wid ?? '');
  const campaignId = $derived($page.params.cid ?? '');

  let threads = $state<SurfacedThread[]>([]);
  let summary = $state<WorldSummary | null>(null);
  let sessions = $state<Session[]>([]);
  let loading = $state(true);
  let error = $state('');

  onMount(async () => {
    try {
      const [t, s, sess] = await Promise.all([
        surfaceThreads(),
        getWorldSummary(),
        listSessions(),
      ]);
      threads = t;
      summary = s;
      sessions = sess;
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  });

  function threadTypeLabel(t: string): string {
    switch (t) {
      case 'untouched_faction': return 'untouched faction';
      case 'untouched_location': return 'untouched location';
      case 'seed_divergence': return 'divergence';
      case 'unresolved_tension': return 'tension';
      case 'recently_touched': return 'active';
      default: return t;
    }
  }

  function threadTypeClass(t: string): string {
    switch (t) {
      case 'unresolved_tension': return 'thread-tension';
      case 'seed_divergence': return 'thread-divergence';
      case 'untouched_faction':
      case 'untouched_location': return 'thread-untouched';
      default: return 'thread-default';
    }
  }

  function formatDate(iso: string): string {
    try {
      return new Date(iso).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
    } catch { return iso; }
  }

  let closedSessions = $derived(sessions.filter(s => s.status === 'closed'));
</script>

<div class="threads-page">
  <h2>Between Sessions</h2>

  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#if loading}
    <p class="empty">Loading...</p>
  {:else}
    <!-- World state overview -->
    {#if summary}
      <section class="world-overview">
        {#if summary.seed_center}
          <div class="seed-center">
            <span class="label">Seed</span>
            <p>{summary.seed_center}</p>
          </div>
        {/if}
        <div class="stats-row">
          <div class="stat">
            <span class="stat-value">{summary.card_count}</span>
            <span class="stat-label">cards</span>
          </div>
          <div class="stat">
            <span class="stat-value">{summary.edge_count}</span>
            <span class="stat-label">connections</span>
          </div>
          <div class="stat">
            <span class="stat-value">{summary.graph_components}</span>
            <span class="stat-label">clusters</span>
          </div>
          <div class="stat">
            <span class="stat-value">{sessions.length}</span>
            <span class="stat-label">sessions</span>
          </div>
        </div>
      </section>
    {/if}

    <!-- Surfaced threads -->
    <section class="section">
      <h3>Threads to Develop</h3>
      {#if threads.length === 0}
        <p class="empty">No threads to surface yet — run some sessions first.</p>
      {:else}
        <div class="thread-list">
          {#each threads as thread}
            <div class="thread-card">
              <div class="thread-top">
                <span class="thread-type {threadTypeClass(thread.thread_type)}">
                  {threadTypeLabel(thread.thread_type)}
                </span>
                <span class="thread-weight">{(thread.weight * 100).toFixed(0)}%</span>
              </div>
              <h4>{thread.title}</h4>
              <p>{thread.description}</p>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- Session history -->
    {#if closedSessions.length > 0}
      <section class="section">
        <h3>Session History</h3>
        <div class="session-history">
          {#each closedSessions as session}
            <a href="/worlds/{worldId}/campaigns/{campaignId}/sessions/{session.id}/review" class="history-card" data-sveltekit-reload>
              <div class="history-top">
                <span class="history-number">#{session.session_number}</span>
                <span class="history-date">{formatDate(session.started_at)}</span>
              </div>
              <h4>{session.title}</h4>
              {#if session.summary}
                <p>{session.summary.slice(0, 100)}{session.summary.length > 100 ? '...' : ''}</p>
              {/if}
            </a>
          {/each}
        </div>
      </section>
    {/if}
  {/if}
</div>

<style>
  .threads-page { max-width: 800px; }
  h2 { font-size: 1.1rem; font-weight: 300; letter-spacing: 0.1em; color: #f0ece4; margin: 0 0 1.5rem; }

  .world-overview {
    padding: 1rem; background: #1e1e1e; border: 1px solid #2a2a2a;
    border-radius: 8px; margin-bottom: 2rem;
  }
  .seed-center { margin-bottom: 0.75rem; }
  .seed-center .label {
    font-size: 0.6rem; text-transform: uppercase; letter-spacing: 0.1em;
    color: #c9a55a;
  }
  .seed-center p { margin: 0.2rem 0 0; font-size: 0.85rem; color: #e8e6e3; line-height: 1.4; }
  .stats-row { display: flex; gap: 1.5rem; }
  .stat { display: flex; flex-direction: column; align-items: center; }
  .stat-value { font-size: 1.1rem; font-weight: 600; color: #f0ece4; }
  .stat-label { font-size: 0.6rem; color: #6b6560; text-transform: uppercase; letter-spacing: 0.05em; }

  .section { margin-bottom: 2rem; }
  h3 { font-size: 0.85rem; font-weight: 400; color: #8b8680; margin: 0 0 0.75rem; letter-spacing: 0.05em; }

  .thread-list { display: flex; flex-direction: column; gap: 0.5rem; }
  .thread-card {
    padding: 0.75rem 1rem; background: #222; border: 1px solid #2a2a2a;
    border-radius: 8px;
  }
  .thread-top { display: flex; gap: 0.4rem; align-items: center; margin-bottom: 0.3rem; }
  .thread-type {
    font-size: 0.55rem; text-transform: uppercase; letter-spacing: 0.06em;
    padding: 0.1rem 0.35rem; border-radius: 3px;
  }
  .thread-tension { color: #e85050; background: #2a1a1a; }
  .thread-divergence { color: #b89de8; background: #251a30; }
  .thread-untouched { color: #7db8e8; background: #1a2530; }
  .thread-default { color: #8b8680; background: #1e1e1e; }
  .thread-weight { font-size: 0.55rem; color: #c9a55a; margin-left: auto; }
  .thread-card h4 { margin: 0; font-size: 0.9rem; font-weight: 500; color: #f0ece4; }
  .thread-card p { margin: 0.2rem 0 0; font-size: 0.8rem; color: #a8a4a0; line-height: 1.4; }

  .session-history { display: flex; flex-direction: column; gap: 0.4rem; }
  .history-card {
    display: block; padding: 0.6rem 0.8rem; background: #222; border: 1px solid #2a2a2a;
    border-radius: 6px; text-decoration: none; color: inherit; transition: border-color 0.2s;
  }
  .history-card:hover { border-color: #4a3f35; }
  .history-top { display: flex; gap: 0.5rem; align-items: center; margin-bottom: 0.2rem; }
  .history-number { font-size: 0.7rem; color: #c9a55a; font-weight: 600; }
  .history-date { font-size: 0.65rem; color: #6b6560; }
  .history-card h4 { margin: 0; font-size: 0.85rem; font-weight: 500; color: #f0ece4; }
  .history-card p { margin: 0.2rem 0 0; font-size: 0.75rem; color: #a8a4a0; line-height: 1.3; }

  .empty { text-align: center; color: #6b6560; padding: 2rem 0; font-style: italic; }
  .error { color: #e85050; font-size: 0.85rem; margin-bottom: 0.5rem; }
</style>
