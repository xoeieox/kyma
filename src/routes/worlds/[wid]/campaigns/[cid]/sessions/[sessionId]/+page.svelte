<script lang="ts">
  import { onMount, onDestroy, tick } from 'svelte';
  import { page } from '$app/stores';
  import { goto } from '$app/navigation';
  import { listen } from '@tauri-apps/api/event';
  import {
    getSession, endSession,
    addSessionEntry, listSessionEntries, deleteSessionEntry, sessionGmReply,
    searchWorld, resetSurfacing,
    startRecording, stopRecording, isRecording as checkRecording,
    getModelStatus, downloadModel,
  } from '$lib/tauri';
  import type { Session, SessionEntry, CardSearchResult, SurfacedCard, CardPoolSnapshot } from '$lib/tauri';
  import ModelSeatChooser from '$lib/components/ModelSeatChooser.svelte';
  import { SESSION_TAGS as tags, tagLabel, tagClass } from '$lib/session-tags';

  const worldId = $derived($page.params.wid ?? '');
  const campaignId = $derived($page.params.cid ?? '');
  const sessionId = $derived($page.params.sessionId ?? '');

  let session = $state<Session | null>(null);
  let entries = $state<SessionEntry[]>([]);
  let loading = $state(true);
  let error = $state('');

  // Entry input
  let entryContent = $state('');
  let entryTag = $state('note');
  let submitting = $state(false);
  let ending = $state(false);

  // A2 §B (R1 RESOLVED by Erah, main-session webchat ~15:05 PDT 2026-10-07):
  // the GM-reply checkbox is default ON in the playground / OFF elsewhere,
  // VISIBLE in both contexts - no hidden magic either way. The playground
  // world id is CPU-owned (commands/playground.rs PLAYGROUND_WORLD_ID).
  const isPlayground = $derived(worldId === 'kyma-playground');
  let gmReply = $state(isPlayground);
  let gmThinking = $state(false);
  let gmFailed = $state(false);

  let timelineEl: HTMLDivElement | undefined = $state();

  // Recording
  let recording = $state(false);
  let modelReady = $state(false);
  let downloading = $state(false);
  let downloadPercent = $state(0);
  let unlistenTranscription: (() => void) | null = null;
  let unlistenProgress: (() => void) | null = null;

  // Search
  let searchQuery = $state('');
  let searchResults = $state<CardSearchResult[]>([]);
  let searching = $state(false);
  let searchTimer: ReturnType<typeof setTimeout> | null = null;

  // Live surfacing
  let surfacedCards = $state<SurfacedCard[]>([]);
  let unlistenSurfacing: (() => void) | null = null;

  onMount(async () => {
    try {
      session = await getSession(sessionId);
      if (!session) {
        error = 'Session not found';
        return;
      }
      if (session.status !== 'active') {
        goto(`/worlds/${worldId}/campaigns/${campaignId}/sessions/${sessionId}/review`, { replaceState: true });
        return;
      }
      entries = await listSessionEntries(sessionId);

      // Check recording and model status
      recording = await checkRecording();
      const status = await getModelStatus();
      modelReady = status.downloaded;

      // Listen for transcription entries
      unlistenTranscription = await listen<SessionEntry>('transcription-entry', async (event) => {
        entries = [...entries, event.payload];
        await tick();
        timelineEl?.scrollTo({ top: timelineEl.scrollHeight, behavior: 'smooth' });
      });

      // Listen for model download progress
      unlistenProgress = await listen<number>('model-download-progress', (event) => {
        downloadPercent = event.payload;
      });

      // Listen for live surfaced cards
      unlistenSurfacing = await listen<CardPoolSnapshot>('surfaced-cards', (event) => {
        surfacedCards = event.payload.cards;
      });
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  });

  onDestroy(() => {
    unlistenTranscription?.();
    unlistenProgress?.();
    unlistenSurfacing?.();
  });

  async function handleAddEntry(event: Event) {
    event.preventDefault();
    if (!entryContent.trim() || submitting) return;
    submitting = true;
    error = '';
    gmFailed = false;
    try {
      // Single-shot flow (spec §B): append the user row via the existing
      // validated insert, then run the reply leg - the submitting latch is
      // held across BOTH invokes (double-send guard, Acceptance #9).
      const entry = await addSessionEntry(sessionId, entryContent.trim(), entryTag);
      entries = [...entries, entry];
      entryContent = '';
      if (gmReply) {
        await askGm();
      }
      await tick();
      timelineEl?.scrollTo({ top: timelineEl.scrollHeight, behavior: 'smooth' });
    } catch (e) {
      error = String(e);
    } finally {
      submitting = false;
    }
  }

  // A2 §B error path: reply failures never block the next send and never
  // lose the user entry (journal-first, §A.11). The no-refuse contract
  // (§A.8) makes "Ask GM again" legal on its own - the command appends
  // only the assistant row, so a retry can never duplicate the user line.
  async function askGm() {
    gmThinking = true;
    error = '';
    try {
      const reply = await sessionGmReply(sessionId);
      entries = [...entries, reply];
      gmFailed = false;
      await tick();
      timelineEl?.scrollTo({ top: timelineEl.scrollHeight, behavior: 'smooth' });
    } catch (e) {
      error = String(e);
      gmFailed = true;
    } finally {
      gmThinking = false;
    }
  }

  async function handleDeleteEntry(id: string) {
    try {
      await deleteSessionEntry(id);
      entries = entries.filter(e => e.id !== id);
    } catch (e) {
      error = String(e);
    }
  }

  async function handleEndSession() {
    if (!confirm('End this session and move to review?')) return;
    ending = true;
    error = '';
    try {
      await endSession(sessionId);
      goto(`/worlds/${worldId}/campaigns/${campaignId}/sessions/${sessionId}/review`, { replaceState: true });
    } catch (e) {
      error = String(e);
      ending = false;
    }
  }

  function formatTime(iso: string): string {
    try {
      return new Date(iso).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
    } catch { return ''; }
  }

  async function handleToggleRecording() {
    error = '';
    try {
      if (recording) {
        await stopRecording();
        recording = false;
        surfacedCards = [];
      } else {
        if (!modelReady) {
          downloading = true;
          downloadPercent = 0;
          await downloadModel();
          modelReady = true;
          downloading = false;
        }
        await resetSurfacing();
        await startRecording(sessionId);
        recording = true;
      }
    } catch (e) {
      error = String(e);
      recording = false;
      downloading = false;
    }
  }

  function handleSearchInput() {
    if (searchTimer) clearTimeout(searchTimer);
    if (!searchQuery.trim()) {
      searchResults = [];
      return;
    }
    searchTimer = setTimeout(async () => {
      searching = true;
      try {
        searchResults = await searchWorld(searchQuery.trim());
      } catch (e) {
        console.error('Search error:', e);
        searchResults = [];
      } finally {
        searching = false;
      }
    }, 300);
  }
</script>

{#if loading}
  <p class="empty">Loading session...</p>
{:else if error && !session}
  <p class="error">{error}</p>
{:else if session}
  <div class="live-session">
    <div class="session-header">
      <div class="session-info">
        <span class="session-number">Session #{session.session_number}</span>
        <h2>{session.title}</h2>
      </div>
      <ModelSeatChooser sessionId={session.id} />
      <div class="header-actions">
        {#if downloading}
          <span class="download-status">Downloading model... {downloadPercent.toFixed(0)}%</span>
        {:else}
          <button
            class="record-btn"
            class:active={recording}
            onclick={handleToggleRecording}
            disabled={ending}
          >
            <span class="record-dot" class:pulsing={recording}></span>
            {recording ? 'Stop' : 'Record'}
          </button>
        {/if}
        <button class="end-btn" onclick={handleEndSession} disabled={ending}>
          {ending ? 'Ending...' : 'End Session'}
        </button>
      </div>
    </div>

    {#if error}
      <p class="error">{error}</p>
    {/if}
    {#if gmFailed && !submitting}
      <div class="gm-retry-row">
        <button type="button" class="gm-again-btn" onclick={askGm}>Ask GM again</button>
      </div>
    {/if}

    <div class="split-layout">
      <!-- Left: Timeline + entry input -->
      <div class="timeline-panel">
        <div class="timeline" bind:this={timelineEl}>
          {#if entries.length === 0}
            <p class="empty">No entries yet. Drop your first note below.</p>
          {:else}
            {#each entries as entry (entry.id)}
              <div class="entry">
                <div class="entry-meta">
                  <span class="entry-time">{formatTime(entry.created_at)}</span>
                  <span class="entry-tag {tagClass(entry.tag)}">{tagLabel(entry.tag)}</span>
                </div>
                <div class="entry-content">{entry.content}</div>
                <button class="entry-del" onclick={() => handleDeleteEntry(entry.id)}>&times;</button>
              </div>
            {/each}
          {/if}
          {#if gmThinking}
            <p class="gm-thinking empty">The GM is thinking…</p>
          {/if}
        </div>

        <form class="entry-form" onsubmit={handleAddEntry}>
          <div class="tag-bar">
            {#each tags as t}
              <button
                type="button"
                class="tag-btn {tagClass(t.value)}"
                class:active={entryTag === t.value}
                onclick={() => { entryTag = t.value; }}
              >
                {t.label}
              </button>
            {/each}
            <!-- A2 §B (R1 approved by Erah 2026-10-07): checkbox beside the
                 tag selector; default ON playground / OFF campaign. -->
            <label class="gm-reply-check">
              <input type="checkbox" bind:checked={gmReply} />
              GM reply
            </label>
          </div>
          <div class="input-row">
            <textarea
              placeholder="What just happened..."
              bind:value={entryContent}
              rows={2}
              onkeydown={(e) => {
                if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
                  handleAddEntry(e);
                }
              }}
            ></textarea>
            <button type="submit" class="send-btn" disabled={!entryContent.trim() || submitting}>
              {submitting ? '...' : 'Add'}
            </button>
          </div>
        </form>
      </div>

      <!-- Right: Live context (recording) or World search (idle) -->
      <div class="search-panel">
        {#if recording}
          <h3>Live Context</h3>
          {#if surfacedCards.length === 0}
            <p class="pool-empty">Cards surface as you talk...</p>
          {:else}
            <div class="surfaced-pool">
              {#each surfacedCards as card (card.card_id)}
                <div class="surfaced-card" style="--brt: {card.brightness}">
                  <div class="result-top">
                    <span class="result-type">{card.card_type}</span>
                    {#if card.axis_layer}
                      <span class="result-layer">{card.axis_layer}</span>
                    {/if}
                    <div class="hit-pips">
                      {#each Array(Math.min(card.hit_count, 6)) as _}
                        <span class="hit-pip"></span>
                      {/each}
                    </div>
                  </div>
                  <h4>{card.title}</h4>
                  <p class="result-content">{card.content_snippet}</p>
                  {#if card.connected_titles.length > 0}
                    <div class="connected">
                      <span class="connected-label">Connected:</span>
                      {#each card.connected_titles as title}
                        <span class="connected-card">{title}</span>
                      {/each}
                    </div>
                  {/if}
                </div>
              {/each}
            </div>
          {/if}
        {:else}
          <h3>World Query</h3>
          <input
            type="text"
            class="search-input"
            placeholder="Search world cards..."
            bind:value={searchQuery}
            oninput={handleSearchInput}
          />
          {#if searching}
            <p class="search-status">Searching...</p>
          {:else if searchQuery.trim() && searchResults.length === 0}
            <p class="search-status">No matches.</p>
          {/if}
          <div class="search-results">
            {#each searchResults as result (result.card.id)}
              <div class="result-card">
                <div class="result-top">
                  <span class="result-type">{result.card.card_type}</span>
                  {#if result.card.axis_layer}
                    <span class="result-layer">{result.card.axis_layer}</span>
                  {/if}
                  <span class="result-relevance">{(result.relevance * 100).toFixed(0)}%</span>
                </div>
                <h4>{result.card.title}</h4>
                <p class="result-content">{result.card.content}</p>
                {#if result.connected_cards.length > 0}
                  <div class="connected">
                    <span class="connected-label">Connected:</span>
                    {#each result.connected_cards.slice(0, 3) as conn}
                      <span class="connected-card">{conn.title}</span>
                    {/each}
                  </div>
                {/if}
              </div>
            {/each}
          </div>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .live-session {
    display: flex; flex-direction: column; height: calc(100vh - 120px);
    max-width: 1100px;
  }

  .split-layout {
    display: flex; gap: 1rem; flex: 1; min-height: 0;
  }

  .timeline-panel {
    flex: 1; display: flex; flex-direction: column; min-width: 0;
  }

  .search-panel {
    width: 300px; flex-shrink: 0; display: flex; flex-direction: column;
    border-left: 1px solid #2a2a2a; padding-left: 1rem;
  }
  .search-panel h3 {
    font-size: 0.75rem; font-weight: 400; color: #8b8680;
    letter-spacing: 0.08em; text-transform: uppercase; margin: 0 0 0.5rem;
  }
  .search-input {
    width: 100%; box-sizing: border-box; padding: 0.5rem 0.7rem;
    background: #252525; border: 1px solid #3a3a3a; border-radius: 6px;
    color: #e8e6e3; font-size: 0.8rem; font-family: inherit; outline: none;
    margin-bottom: 0.5rem;
  }
  .search-input:focus { border-color: #c9a55a; }
  .search-status { font-size: 0.75rem; color: #6b6560; font-style: italic; }
  .search-results { flex: 1; overflow-y: auto; display: flex; flex-direction: column; gap: 0.4rem; }

  .result-card {
    padding: 0.6rem 0.7rem; background: #1e1e1e; border: 1px solid #2a2a2a;
    border-radius: 6px;
  }
  .result-top { display: flex; gap: 0.3rem; align-items: center; margin-bottom: 0.2rem; }
  .result-type {
    font-size: 0.55rem; text-transform: uppercase; letter-spacing: 0.06em;
    color: #8b8680; padding: 0.1rem 0.25rem; background: #252525; border-radius: 3px;
  }
  .result-layer { font-size: 0.55rem; color: #6b6560; }
  .result-relevance { font-size: 0.55rem; color: #c9a55a; margin-left: auto; }
  .result-card h4 { margin: 0; font-size: 0.8rem; font-weight: 500; color: #f0ece4; }
  .result-content {
    margin: 0.2rem 0 0; font-size: 0.72rem; color: #a8a4a0; line-height: 1.35;
    display: -webkit-box; -webkit-line-clamp: 3; -webkit-box-orient: vertical; overflow: hidden;
  }
  .connected { margin-top: 0.3rem; display: flex; gap: 0.25rem; flex-wrap: wrap; align-items: center; }
  .connected-label { font-size: 0.6rem; color: #6b6560; }
  .connected-card {
    font-size: 0.6rem; color: #c9a55a; padding: 0.1rem 0.3rem;
    background: #2a2520; border-radius: 3px;
  }

  @media (max-width: 700px) {
    .split-layout { flex-direction: column; }
    .search-panel { width: 100%; border-left: none; border-top: 1px solid #2a2a2a; padding-left: 0; padding-top: 0.75rem; }
  }

  .session-header {
    display: flex; justify-content: space-between; align-items: center;
    padding-bottom: 0.75rem; border-bottom: 1px solid #2a2a2a; margin-bottom: 0.75rem;
  }
  .session-info { display: flex; flex-direction: column; gap: 0.2rem; }
  .session-number { font-size: 0.7rem; color: #c9a55a; text-transform: uppercase; letter-spacing: 0.08em; }
  h2 { margin: 0; font-size: 1rem; font-weight: 400; color: #f0ece4; }

  .header-actions { display: flex; gap: 0.5rem; align-items: center; }

  .record-btn {
    display: flex; align-items: center; gap: 0.4rem;
    padding: 0.5rem 1rem; background: #1a2520; border: 1px solid #305a40;
    border-radius: 6px; color: #7dba7d; font-size: 0.8rem; cursor: pointer;
  }
  .record-btn:hover { background: #203020; border-color: #7dba7d; }
  .record-btn.active { background: #2a1a1a; border-color: #e85050; color: #e85050; }
  .record-btn:disabled { opacity: 0.4; cursor: default; }

  .record-dot {
    display: inline-block; width: 8px; height: 8px;
    background: #7dba7d; border-radius: 50%;
  }
  .record-btn.active .record-dot { background: #e85050; }
  .record-dot.pulsing {
    animation: pulse 1.5s ease-in-out infinite;
  }
  @keyframes pulse {
    0%, 100% { opacity: 1; }
    50% { opacity: 0.3; }
  }

  .download-status {
    font-size: 0.75rem; color: #8a9aa8; font-style: italic;
  }

  .end-btn {
    padding: 0.5rem 1rem; background: #2a1a1a; border: 1px solid #5a3030;
    border-radius: 6px; color: #e85050; font-size: 0.8rem; cursor: pointer;
  }
  .end-btn:hover { background: #3a2020; border-color: #e85050; }
  .end-btn:disabled { opacity: 0.4; cursor: default; }

  .timeline {
    flex: 1; overflow-y: auto; padding: 0.5rem 0;
    display: flex; flex-direction: column; gap: 0.4rem;
  }

  .entry {
    display: flex; align-items: flex-start; gap: 0.5rem;
    padding: 0.5rem 0.75rem; background: #222; border: 1px solid #2a2a2a;
    border-radius: 6px;
  }
  .entry-meta { display: flex; flex-direction: column; gap: 0.15rem; min-width: 60px; }
  .entry-time { font-size: 0.65rem; color: #6b6560; }
  .entry-tag {
    font-size: 0.55rem; text-transform: uppercase; letter-spacing: 0.05em;
    padding: 0.1rem 0.3rem; border-radius: 3px; width: fit-content;
  }
  .tag-note { color: #8b8680; background: #1e1e1e; }
  .tag-npc { color: #7db8e8; background: #1a2530; }
  .tag-location { color: #7dba7d; background: #1a2e1a; }
  .tag-decision { color: #d4a843; background: #2a2520; }
  .tag-tension { color: #e85050; background: #2a1a1a; }
  .tag-item { color: #b89de8; background: #251a30; }
  .tag-combat { color: #e8a070; background: #2a2015; }
  .tag-transcription { color: #8a9aa8; background: #1a2025; font-style: italic; }

  .entry-content { flex: 1; font-size: 0.85rem; color: #e8e6e3; line-height: 1.4; }
  .entry-del {
    background: none; border: none; color: #4a4540; font-size: 1rem;
    cursor: pointer; padding: 0 0.3rem; line-height: 1;
  }
  .entry-del:hover { color: #e85050; }

  .entry-form {
    border-top: 1px solid #2a2a2a; padding-top: 0.75rem; margin-top: 0.5rem;
  }
  .tag-bar {
    display: flex; gap: 0.3rem; margin-bottom: 0.5rem; flex-wrap: wrap;
  }
  .tag-btn {
    padding: 0.35rem 0.6rem; font-size: 0.7rem; border-radius: 20px;
    border: 1px solid #333; cursor: pointer; background: #1e1e1e;
    transition: border-color 0.15s;
  }
  .tag-btn.active { border-color: currentColor; }
  .tag-btn:not(.active) { opacity: 0.5; }

  .input-row { display: flex; gap: 0.5rem; }
  .input-row textarea {
    flex: 1; padding: 0.6rem 0.8rem; background: #252525; border: 1px solid #3a3a3a;
    border-radius: 6px; color: #e8e6e3; font-size: 0.85rem; font-family: inherit;
    outline: none; resize: none;
  }
  .input-row textarea:focus { border-color: #c9a55a; }
  .send-btn {
    padding: 0.6rem 1.2rem; background: #2a2520; border: 1px solid #4a3f35;
    border-radius: 6px; color: #c9a55a; font-size: 0.85rem; cursor: pointer;
    align-self: flex-end;
  }
  .send-btn:hover { background: #352e26; border-color: #c9a55a; }
  .send-btn:disabled { opacity: 0.4; cursor: default; }

  .empty { text-align: center; color: #6b6560; padding: 2rem 0; font-style: italic; }
  .error { color: #e85050; font-size: 0.85rem; margin-bottom: 0.5rem; }

  /* Live surfacing */
  .pool-empty {
    font-size: 0.8rem; color: #6b6560; font-style: italic;
    text-align: center; padding: 2rem 0;
  }
  .surfaced-pool {
    flex: 1; overflow-y: auto; display: flex; flex-direction: column; gap: 0.4rem;
  }
  .surfaced-card {
    padding: 0.6rem 0.7rem; background: #1e1e1e; border: 1px solid #2a2a2a;
    border-radius: 6px; position: relative; overflow: hidden;
    animation: card-enter 0.3s ease forwards;
    transition: border-color 0.4s, opacity 0.4s;
    border-color: rgba(201, 165, 90, calc(var(--brt, 0) * 0.7));
  }
  .surfaced-card h4 {
    margin: 0; font-size: 0.8rem; font-weight: 500; color: #f0ece4;
    opacity: calc(0.5 + var(--brt, 0) * 0.5);
    transition: opacity 0.4s;
  }
  @keyframes card-enter {
    from { opacity: 0; transform: translateY(-6px); }
    to   { opacity: 1; transform: translateY(0); }
  }
  .hit-pips {
    display: flex; gap: 2px; margin-left: auto;
  }
  .hit-pip {
    width: 5px; height: 5px; border-radius: 50%;
    background: #c9a55a;
    opacity: calc(0.3 + var(--brt, 0) * 0.7);
    transition: opacity 0.4s;
  }
  /* A2 §B: GM-reply affordances (thinking copy reuses the .empty style) */
  .gm-reply-check {
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    font-size: 0.85rem;
    opacity: 0.9;
    cursor: pointer;
  }
  .gm-thinking {
    margin: 0.25rem 0 0;
  }
  .gm-again-btn {
    padding: 0.3rem 0.7rem;
    font-size: 0.85rem;
  }
</style>
