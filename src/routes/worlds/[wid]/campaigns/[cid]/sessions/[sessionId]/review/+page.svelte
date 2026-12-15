<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/stores';
  import { goto } from '$app/navigation';
  import {
    getSession, closeSession,
    listSessionEntries, updateSessionEntry, deleteSessionEntry,
    updateSessionSummary, generateSessionSummary,
    generateSessionFlags, listSessionFlags, resolveFlag,
  } from '$lib/tauri';
  import type { Session, SessionEntry, SessionFlag } from '$lib/tauri';
  import { renderMarkdown } from '$lib/markdown';
  import { SESSION_TAGS as tags, tagLabel, tagClass } from '$lib/session-tags';

  const worldId = $derived($page.params.wid ?? '');
  const campaignId = $derived($page.params.cid ?? '');
  const sessionId = $derived($page.params.sessionId ?? '');

  let session = $state<Session | null>(null);
  let entries = $state<SessionEntry[]>([]);
  let loading = $state(true);
  let error = $state('');

  // Editing
  let editingId = $state<string | null>(null);
  let editContent = $state('');
  let editTag = $state('');

  // Summary
  let summaryText = $state('');
  let savingSummary = $state(false);
  let generatingSummary = $state(false);

  let closing = $state(false);

  // Flags
  let flags = $state<SessionFlag[]>([]);
  let flagsLoading = $state(false);
  let flagsGenerated = $state(false);

  // Flag resolution — creating a card from a flag
  let resolvingFlagId = $state<string | null>(null);
  let newCardType = $state('npc');
  let newCardTitle = $state('');
  let newCardContent = $state('');
  let newCardLayer = $state('');

  onMount(async () => {
    try {
      session = await getSession(sessionId);
      if (!session) { error = 'Session not found'; return; }
      if (session.status === 'active') {
        goto(`/worlds/${worldId}/campaigns/${campaignId}/sessions/${sessionId}`, { replaceState: true });
        return;
      }
      entries = await listSessionEntries(sessionId);
      summaryText = session.summary ?? '';
      // Load existing flags
      flags = await listSessionFlags(sessionId);
      flagsGenerated = flags.length > 0;
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  });

  function startEdit(entry: SessionEntry) {
    editingId = entry.id;
    editContent = entry.content;
    editTag = entry.tag;
  }

  async function saveEdit() {
    if (!editingId) return;
    error = '';
    try {
      const updated = await updateSessionEntry(editingId, editContent, editTag);
      entries = entries.map(e => e.id === updated.id ? updated : e);
      editingId = null;
    } catch (e) {
      error = String(e);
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

  async function handleSaveSummary() {
    savingSummary = true;
    error = '';
    try {
      session = await updateSessionSummary(sessionId, summaryText);
    } catch (e) {
      error = String(e);
    } finally {
      savingSummary = false;
    }
  }

  async function handleClose() {
    if (!confirm('Close this session? You can still view it afterward.')) return;
    closing = true;
    error = '';
    try {
      session = await closeSession(sessionId);
    } catch (e) {
      error = String(e);
      closing = false;
    }
  }

  function formatTime(iso: string): string {
    try { return new Date(iso).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' }); }
    catch { return ''; }
  }

  async function handleGenerateSummary() {
    generatingSummary = true;
    error = '';
    try {
      const summary = await generateSessionSummary(sessionId);
      summaryText = summary;
      session = await getSession(sessionId);
    } catch (e) {
      error = String(e);
    } finally {
      generatingSummary = false;
    }
  }

  async function handleGenerateFlags() {
    flagsLoading = true;
    error = '';
    try {
      flags = await generateSessionFlags(sessionId);
      flagsGenerated = true;
    } catch (e) {
      error = String(e);
    } finally {
      flagsLoading = false;
    }
  }

  function startResolveFlag(flag: SessionFlag) {
    resolvingFlagId = flag.id;
    newCardTitle = flag.title;
    newCardContent = '';
    newCardType = 'npc';
    newCardLayer = '';
  }

  async function handleResolveFlag(flagId: string, resolution: string) {
    error = '';
    try {
      if (resolution === 'accepted' && resolvingFlagId === flagId && newCardTitle.trim()) {
        const updated = await resolveFlag(
          flagId, resolution,
          newCardType, newCardTitle.trim(), newCardContent.trim(),
          newCardLayer || undefined,
        );
        flags = flags.map(f => f.id === flagId ? updated : f);
      } else {
        const updated = await resolveFlag(flagId, resolution);
        flags = flags.map(f => f.id === flagId ? updated : f);
      }
      resolvingFlagId = null;
    } catch (e) {
      error = String(e);
    }
  }

  let pendingFlags = $derived(flags.filter(f => f.resolution === 'pending'));
  let resolvedFlags = $derived(flags.filter(f => f.resolution !== 'pending'));
  let isReadOnly = $derived(session?.status === 'closed');
</script>

{#if loading}
  <p class="empty">Loading review...</p>
{:else if error && !session}
  <p class="error">{error}</p>
{:else if session}
  <div class="review-page">
    <div class="review-header">
      <div>
        <span class="session-number">Session #{session.session_number}</span>
        <h2>{session.title}</h2>
        <span class="status-label" class:reviewing={session.status === 'reviewing'} class:closed={session.status === 'closed'}>
          {session.status === 'reviewing' ? 'In Review' : 'Closed'}
        </span>
      </div>
      <a href="/worlds/{worldId}/campaigns/{campaignId}/sessions" class="back-link" data-sveltekit-reload>&larr; Sessions</a>
    </div>

    {#if error}
      <p class="error">{error}</p>
    {/if}

    <!-- Session timeline -->
    <section class="section">
      <h3>Session Log ({entries.length} entries)</h3>
      {#if entries.length === 0}
        <p class="empty">No entries recorded.</p>
      {:else}
        <div class="entry-list">
          {#each entries as entry (entry.id)}
            <div class="entry" class:editing={editingId === entry.id}>
              {#if editingId === entry.id}
                <div class="edit-form">
                  <select bind:value={editTag}>
                    {#each tags as t}
                      <option value={t.value}>{t.label}</option>
                    {/each}
                  </select>
                  <textarea bind:value={editContent} rows={2}></textarea>
                  <div class="edit-actions">
                    <button class="save-btn" onclick={saveEdit}>Save</button>
                    <button class="cancel-btn" onclick={() => { editingId = null; }}>Cancel</button>
                  </div>
                </div>
              {:else}
                <div class="entry-meta">
                  <span class="entry-time">{formatTime(entry.created_at)}</span>
                  <span class="entry-tag {tagClass(entry.tag)}">{tagLabel(entry.tag)}</span>
                </div>
                <div class="entry-content">{entry.content}</div>
                {#if !isReadOnly}
                  <div class="entry-actions">
                    <button class="edit-btn" onclick={() => startEdit(entry)}>Edit</button>
                    <button class="del-btn" onclick={() => handleDeleteEntry(entry.id)}>&times;</button>
                  </div>
                {/if}
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- Flags -->
    <section class="section">
      <div class="flags-header">
        <h3>Flags ({pendingFlags.length} pending)</h3>
        {#if !isReadOnly && !flagsGenerated}
          <button class="generate-flags-btn" onclick={handleGenerateFlags} disabled={flagsLoading}>
            {flagsLoading ? 'Scanning...' : 'Scan for Flags'}
          </button>
        {/if}
      </div>

      {#if flags.length === 0 && flagsGenerated}
        <p class="empty">No flags found — everything looks consistent.</p>
      {:else if flags.length === 0}
        <p class="empty">Click "Scan for Flags" to detect gaps and new entities.</p>
      {/if}

      {#if pendingFlags.length > 0}
        <div class="flag-list">
          {#each pendingFlags as flag (flag.id)}
            <div class="flag-card">
              <div class="flag-top">
                <span class="flag-type">{flag.flag_type.replace(/_/g, ' ')}</span>
              </div>
              <h4>{flag.title}</h4>
              <p class="flag-desc">{flag.description}</p>
              {#if !isReadOnly}
                {#if resolvingFlagId === flag.id}
                  <div class="resolve-form">
                    <div class="form-row">
                      <select bind:value={newCardType}>
                        <option value="faction">Faction</option>
                        <option value="npc">NPC</option>
                        <option value="location">Location</option>
                        <option value="item">Item / Object</option>
                        <option value="tension">Tension</option>
                        <option value="history">History</option>
                        <option value="theme">Theme</option>
                      </select>
                      <select bind:value={newCardLayer}>
                        <option value="">No layer</option>
                        <option value="above">Above</option>
                        <option value="here">Here</option>
                        <option value="below">Below</option>
                      </select>
                    </div>
                    <input type="text" placeholder="Card title..." bind:value={newCardTitle} />
                    <textarea placeholder="Description..." bind:value={newCardContent} rows={2}></textarea>
                    <div class="resolve-actions">
                      <button class="accept-btn" onclick={() => handleResolveFlag(flag.id, 'accepted')}>Create Card</button>
                      <button class="cancel-btn" onclick={() => { resolvingFlagId = null; }}>Cancel</button>
                    </div>
                  </div>
                {:else}
                  <div class="flag-actions">
                    <button class="accept-btn" onclick={() => startResolveFlag(flag)}>Create Card</button>
                    <button class="dismiss-btn" onclick={() => handleResolveFlag(flag.id, 'dismissed')}>Dismiss</button>
                  </div>
                {/if}
              {/if}
            </div>
          {/each}
        </div>
      {/if}

      {#if resolvedFlags.length > 0}
        <details class="resolved-section">
          <summary>{resolvedFlags.length} resolved</summary>
          <div class="flag-list resolved">
            {#each resolvedFlags as flag (flag.id)}
              <div class="flag-card resolved">
                <div class="flag-top">
                  <span class="flag-type">{flag.flag_type.replace(/_/g, ' ')}</span>
                  <span class="flag-resolution {flag.resolution}">{flag.resolution}</span>
                </div>
                <h4>{flag.title}</h4>
              </div>
            {/each}
          </div>
        </details>
      {/if}
    </section>

    <!-- Summary -->
    <section class="section">
      <div class="summary-header">
        <h3>Session Summary</h3>
        {#if !isReadOnly && !summaryText.trim()}
          <button class="generate-summary-btn" onclick={handleGenerateSummary} disabled={generatingSummary}>
            {generatingSummary ? 'Generating...' : 'Generate with AI'}
          </button>
        {/if}
      </div>
      {#if isReadOnly}
        {#if session.summary}
          <div class="summary-text">{@html renderMarkdown(session.summary)}</div>
        {:else}
          <p class="empty">No summary written.</p>
        {/if}
      {:else}
        <textarea
          class="summary-input"
          placeholder="Write a summary of what happened this session, or click Generate..."
          bind:value={summaryText}
          rows={4}
        ></textarea>
        <button class="save-summary-btn" onclick={handleSaveSummary} disabled={savingSummary}>
          {savingSummary ? 'Saving...' : 'Save Summary'}
        </button>
      {/if}
    </section>

    <!-- Close session -->
    {#if session.status === 'reviewing'}
      <div class="close-bar">
        <button class="close-btn" onclick={handleClose} disabled={closing}>
          {closing ? 'Closing...' : 'Close Session'}
        </button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .review-page { max-width: 800px; }

  .review-header {
    display: flex; justify-content: space-between; align-items: flex-start;
    margin-bottom: 1.5rem; padding-bottom: 0.75rem; border-bottom: 1px solid #2a2a2a;
  }
  .session-number { font-size: 0.7rem; color: #c9a55a; text-transform: uppercase; letter-spacing: 0.08em; }
  h2 { margin: 0.2rem 0 0.3rem; font-size: 1rem; font-weight: 400; color: #f0ece4; }
  .status-label {
    font-size: 0.6rem; text-transform: uppercase; letter-spacing: 0.06em;
    padding: 0.15rem 0.5rem; border-radius: 3px;
  }
  .status-label.reviewing { color: #d4a843; background: #2a2520; }
  .status-label.closed { color: #8b8680; background: #1e1e1e; }
  .back-link { color: #8b8680; text-decoration: none; font-size: 0.8rem; }
  .back-link:hover { color: #c9a55a; }

  .section { margin-bottom: 2rem; }
  h3 { font-size: 0.85rem; font-weight: 400; color: #8b8680; margin: 0 0 0.75rem; letter-spacing: 0.05em; }

  .entry-list { display: flex; flex-direction: column; gap: 0.35rem; }
  .entry {
    display: flex; align-items: flex-start; gap: 0.5rem;
    padding: 0.5rem 0.75rem; background: #222; border: 1px solid #2a2a2a; border-radius: 6px;
  }
  .entry.editing { border-color: #c9a55a; }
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
  .entry-actions { display: flex; gap: 0.2rem; }
  .edit-btn {
    background: none; border: none; color: #6b6560; font-size: 0.7rem;
    cursor: pointer; padding: 0.1rem 0.3rem;
  }
  .edit-btn:hover { color: #c9a55a; }
  .del-btn {
    background: none; border: none; color: #4a4540; font-size: 1rem;
    cursor: pointer; padding: 0 0.3rem; line-height: 1;
  }
  .del-btn:hover { color: #e85050; }

  .edit-form { flex: 1; display: flex; flex-direction: column; gap: 0.4rem; }
  .edit-form select, .edit-form textarea {
    padding: 0.4rem; background: #252525; border: 1px solid #3a3a3a;
    border-radius: 4px; color: #e8e6e3; font-size: 0.8rem; font-family: inherit; outline: none;
  }
  .edit-form select { width: fit-content; }
  .edit-form textarea { resize: vertical; }
  .edit-actions { display: flex; gap: 0.4rem; }
  .save-btn, .cancel-btn {
    padding: 0.3rem 0.6rem; font-size: 0.75rem; border-radius: 4px; cursor: pointer;
  }
  .save-btn { background: #2a2520; border: 1px solid #4a3f35; color: #c9a55a; }
  .cancel-btn { background: none; border: 1px solid #333; color: #8b8680; }

  .summary-header { display: flex; justify-content: space-between; align-items: center; }
  .generate-summary-btn {
    padding: 0.3rem 0.7rem; background: #2a2520; border: 1px solid #4a3f35;
    border-radius: 6px; color: #c9a55a; font-size: 0.7rem; cursor: pointer;
  }
  .generate-summary-btn:hover { background: #352e26; border-color: #c9a55a; }
  .generate-summary-btn:disabled { opacity: 0.4; cursor: default; }

  .summary-input {
    width: 100%; box-sizing: border-box; padding: 0.6rem 0.8rem;
    background: #252525; border: 1px solid #3a3a3a; border-radius: 6px;
    color: #e8e6e3; font-size: 0.85rem; font-family: inherit; outline: none;
    resize: vertical; margin-bottom: 0.5rem;
  }
  .summary-input:focus { border-color: #c9a55a; }
  .save-summary-btn {
    padding: 0.4rem 1rem; background: #2a2520; border: 1px solid #4a3f35;
    border-radius: 6px; color: #c9a55a; font-size: 0.8rem; cursor: pointer;
  }
  .save-summary-btn:disabled { opacity: 0.4; }
  .summary-text { font-size: 0.85rem; color: #e8e6e3; line-height: 1.5; }

  .close-bar {
    padding-top: 1rem; border-top: 1px solid #2a2a2a;
    display: flex; justify-content: flex-end;
  }
  .close-btn {
    padding: 0.5rem 1.2rem; background: #2a2520; border: 1px solid #4a3f35;
    border-radius: 6px; color: #c9a55a; font-size: 0.85rem; cursor: pointer;
  }
  .close-btn:hover { background: #352e26; border-color: #c9a55a; }
  .close-btn:disabled { opacity: 0.4; cursor: default; }

  /* Flags */
  .flags-header { display: flex; justify-content: space-between; align-items: center; }
  .generate-flags-btn {
    padding: 0.4rem 0.8rem; background: #2a2520; border: 1px solid #4a3f35;
    border-radius: 6px; color: #c9a55a; font-size: 0.75rem; cursor: pointer;
  }
  .generate-flags-btn:hover { background: #352e26; border-color: #c9a55a; }
  .generate-flags-btn:disabled { opacity: 0.4; cursor: default; }

  .flag-list { display: flex; flex-direction: column; gap: 0.4rem; }
  .flag-card {
    padding: 0.6rem 0.75rem; background: #222; border: 1px solid #2a2a2a;
    border-radius: 6px;
  }
  .flag-card.resolved { opacity: 0.6; }
  .flag-top { display: flex; gap: 0.4rem; align-items: center; margin-bottom: 0.2rem; }
  .flag-type {
    font-size: 0.55rem; text-transform: uppercase; letter-spacing: 0.06em;
    color: #d4a843; padding: 0.1rem 0.3rem; background: #2a2520; border-radius: 3px;
  }
  .flag-resolution {
    font-size: 0.55rem; text-transform: uppercase; letter-spacing: 0.06em;
    padding: 0.1rem 0.3rem; border-radius: 3px; margin-left: auto;
  }
  .flag-resolution.accepted { color: #5dba5d; background: #1a2e1a; }
  .flag-resolution.dismissed { color: #8b8680; background: #1e1e1e; }
  .flag-card h4 { margin: 0; font-size: 0.85rem; font-weight: 500; color: #f0ece4; }
  .flag-desc { margin: 0.2rem 0 0; font-size: 0.78rem; color: #a8a4a0; line-height: 1.4; }

  .flag-actions { display: flex; gap: 0.4rem; margin-top: 0.5rem; }
  .accept-btn {
    padding: 0.3rem 0.6rem; background: #1a2e1a; border: 1px solid #2a4a2a;
    border-radius: 4px; color: #5dba5d; font-size: 0.75rem; cursor: pointer;
  }
  .accept-btn:hover { border-color: #5dba5d; }
  .dismiss-btn {
    padding: 0.3rem 0.6rem; background: none; border: 1px solid #333;
    border-radius: 4px; color: #8b8680; font-size: 0.75rem; cursor: pointer;
  }
  .dismiss-btn:hover { color: #e8e6e3; border-color: #555; }

  .resolve-form {
    margin-top: 0.5rem; padding: 0.5rem; background: #1e1e1e;
    border: 1px solid #3a3a3a; border-radius: 6px;
    display: flex; flex-direction: column; gap: 0.4rem;
  }
  .resolve-form .form-row { display: flex; gap: 0.4rem; }
  .resolve-form select, .resolve-form input, .resolve-form textarea {
    padding: 0.4rem; background: #252525; border: 1px solid #3a3a3a;
    border-radius: 4px; color: #e8e6e3; font-size: 0.8rem; font-family: inherit; outline: none;
  }
  .resolve-form select { flex: 1; }
  .resolve-form input { width: 100%; box-sizing: border-box; }
  .resolve-form textarea { width: 100%; resize: vertical; box-sizing: border-box; }
  .resolve-actions { display: flex; gap: 0.4rem; }

  .resolved-section { margin-top: 0.75rem; }
  .resolved-section summary {
    font-size: 0.75rem; color: #6b6560; cursor: pointer; padding: 0.3rem 0;
  }

  .empty { text-align: center; color: #6b6560; padding: 1rem 0; font-style: italic; font-size: 0.85rem; }
  .error { color: #e85050; font-size: 0.85rem; margin-bottom: 0.5rem; }
</style>
