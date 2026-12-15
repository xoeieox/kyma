<script lang="ts">
  import { onMount } from 'svelte';
  import {
    listCharacters, getCharacter, approveCharacter, rejectCharacter,
    listCharacterExchanges, getWorldCard,
    revealSkeleton, listCreationScenarios, listCreationAnswers,
    getGmNotes, synthesizeGmNotes, getConversationShared,
    importStCard,
    worldbookPreview, worldbookImportConfirm,
  } from '$lib/tauri';
  import type { WorldbookPreview } from '$lib/tauri';
  import type { PlayerCharacter, CharacterExchange, WorldCard, SkeletonReveal, CreationScenario, CreationAnswer, ScenarioOption, GmNote } from '$lib/tauri';
  import { renderMarkdown, stripCharacterBlock } from '$lib/markdown';

  // --- State ---
  let characters = $state<PlayerCharacter[]>([]);
  let selected = $state<PlayerCharacter | null>(null);
  let selectedCard = $state<WorldCard | null>(null);
  let selectedExchanges = $state<CharacterExchange[]>([]);
  let selectedSkeleton = $state<SkeletonReveal | null>(null);
  let selectedScenarios = $state<CreationScenario[]>([]);
  let selectedAnswers = $state<CreationAnswer[]>([]);
  let selectedGmNotes = $state<GmNote[]>([]);
  let gmNotesLoading = $state(false);
  let showRawConversation = $state(false);
  let conversationShared = $state(false);
  let loading = $state(true);
  let error = $state('');
  let acting = $state(false);
  let stImportPath = $state('');
  let stImportStatus = $state('');
  let stImporting = $state(false);

  // r7 SS5: world-info import section (ST-compatible sources only; the
  // AI-free lorebook pipeline: preview persists nothing, confirm is the
  // write gate and targets the selected character's card).
  let wbPath = $state('');
  let wbPreview = $state<WorldbookPreview | null>(null);
  let wbStatus = $state('');
  let wbBusy = $state(false);

  async function runWorldbookPreview() {
    if (!wbPath.trim() || wbBusy) return;
    wbBusy = true;
    wbStatus = '';
    error = '';
    wbPreview = null;
    try {
      const p = await worldbookPreview(wbPath.trim());
      if (p.error) {
        error = p.error;
      } else {
        wbPreview = p;
        wbStatus = `${p.source_kind}: ${p.entries.length} lore entr${p.entries.length === 1 ? 'y' : 'ies'}` +
          (p.persona_instructions ? ', persona instructions present' : '');
      }
    } catch (e) {
      error = String(e);
    }
    wbBusy = false;
  }

  async function runWorldbookConfirm() {
    if (!wbPreview || wbBusy || !selectedCard) return;
    wbBusy = true;
    wbStatus = '';
    error = '';
    try {
      const n = await worldbookImportConfirm(wbPreview.path, selectedCard.id);
      wbStatus = `Confirmed: ${n} lore entr${n === 1 ? 'y' : 'ies'} written to "${selectedCard.title}".`;
    } catch (e) {
      error = String(e);
    }
    wbBusy = false;
  }

  async function runStImport() {
    if (!stImportPath.trim() || stImporting) return;
    stImporting = true;
    stImportStatus = '';
    error = '';
    try {
      const r = await importStCard(stImportPath.trim());
      stImportStatus = `ST card "${r.name}" (v${r.character_version || 'unversioned'}): ${r.outcome}`;
      await reload();
    } catch (e) {
      stImportStatus = '';
      error = String(e);
    }
    stImporting = false;
  }

  onMount(async () => {
    await reload();
  });

  async function reload() {
    loading = true;
    error = '';
    try {
      characters = await listCharacters();
    } catch (e) {
      error = String(e);
    }
    loading = false;
  }

  async function select(pc: PlayerCharacter) {
    selected = pc;
    selectedCard = null;
    selectedExchanges = [];
    selectedSkeleton = null;
    selectedScenarios = [];
    selectedAnswers = [];
    selectedGmNotes = [];
    showRawConversation = false;
    conversationShared = false;
    try {
      const [exchanges, scenarios, answers, gmNotes, shared] = await Promise.all([
        listCharacterExchanges(pc.id),
        listCreationScenarios(pc.id),
        listCreationAnswers(pc.id),
        getGmNotes(pc.id).catch(() => [] as GmNote[]),
        getConversationShared(pc.id).catch(() => false),
      ]);
      selectedExchanges = exchanges;
      selectedScenarios = scenarios;
      selectedAnswers = answers;
      selectedGmNotes = gmNotes;
      conversationShared = shared;
      if (answers.length > 0) {
        try {
          selectedSkeleton = await revealSkeleton(pc.id);
        } catch {
          // Ignore — a character without any Seed QA answers will just have an empty skeleton.
        }
      }
      if (pc.card_id) {
        selectedCard = await getWorldCard(pc.card_id);
      }
    } catch (e) { error = String(e); }
  }

  async function regenerateGmNotes() {
    if (!selected || gmNotesLoading) return;
    gmNotesLoading = true;
    try {
      selectedGmNotes = await synthesizeGmNotes(selected.id);
    } catch (e) {
      error = String(e);
    }
    gmNotesLoading = false;
  }

  function gmNoteKindLabel(kind: string): string {
    switch (kind) {
      case 'player_wish': return 'Player Wish';
      case 'world_contribution': return 'World Contribution';
      case 'open_question': return 'Open Question';
      case 'hook': return 'Hook';
      default: return kind;
    }
  }

  function formatAnswer(scenario: CreationScenario, answer: CreationAnswer | undefined): string {
    if (!answer) return '(no answer recorded)';
    if (answer.free_text) return `"${answer.free_text}"`;
    if (answer.choice_index == null) return '(unknown)';
    try {
      const options: ScenarioOption[] = JSON.parse(scenario.options_json);
      return options[answer.choice_index]?.text ?? '(option missing)';
    } catch {
      return '(options unreadable)';
    }
  }

  function answersByScenario(scenarioId: string): CreationAnswer | undefined {
    return selectedAnswers.find(a => a.scenario_id === scenarioId);
  }

  async function approve() {
    if (!selected || acting) return;
    acting = true;
    try {
      const updated = await approveCharacter(selected.id);
      selected = updated;
      characters = characters.map(c => c.id === updated.id ? updated : c);
    } catch (e) {
      error = String(e);
    }
    acting = false;
  }

  async function reject() {
    if (!selected || acting) return;
    acting = true;
    try {
      const updated = await rejectCharacter(selected.id);
      selected = updated;
      characters = characters.map(c => c.id === updated.id ? updated : c);
    } catch (e) {
      error = String(e);
    }
    acting = false;
  }

  function statusBadge(status: string): string {
    switch (status) {
      case 'draft': return 'Draft';
      case 'pending_review': return 'Needs Review';
      case 'approved': return 'Approved';
      case 'rejected': return 'Returned';
      default: return status;
    }
  }

  function statusClass(status: string): string {
    switch (status) {
      case 'pending_review': return 'badge-pending';
      case 'approved': return 'badge-approved';
      case 'rejected': return 'badge-rejected';
      default: return 'badge-draft';
    }
  }
</script>

<div class="characters-page">
  <header class="page-header">
    <h1>Characters</h1>
    <span class="count">{characters.length} total</span>
  </header>

  <div class="st-import">
    <input
      type="text"
      placeholder="SillyTavern card .json path"
      aria-label="SillyTavern card JSON path"
      bind:value={stImportPath}
    />
    <button onclick={runStImport} disabled={stImporting || !stImportPath.trim()}>
      {stImporting ? 'Importing…' : 'Import ST card'}
    </button>
    {#if stImportStatus}<span class="import-status">{stImportStatus}</span>{/if}
  </div>

  <!-- r7 SS5: world-info / lorebook import (ST-compatible sources locked:
       ST card JSON/PNG or ST world-info export only - the backend preview
       rejects anything else, honestly). -->
  <div class="st-import worldbook-import">
    <input
      type="text"
      placeholder="ST card (.json/.png) or world-info export path"
      aria-label="World-info source path"
      bind:value={wbPath}
    />
    <button onclick={runWorldbookPreview} disabled={wbBusy || !wbPath.trim()}>
      {wbBusy ? 'Working…' : 'Preview world-info'}
    </button>
    {#if wbPreview}
      <button
        class="btn-ghost"
        onclick={runWorldbookConfirm}
        disabled={wbBusy || !selectedCard}
        title={selectedCard ? `Confirm onto "${selectedCard.title}"` : 'Select a character first'}
      >
        Confirm onto selected card
      </button>
    {/if}
    {#if wbStatus}<span class="import-status">{wbStatus}</span>{/if}
  </div>
  {#if wbPreview}
    <div class="wb-preview">
      {#if wbPreview.persona_instructions}
        <p class="wb-persona"><strong>Persona instructions (editable card field):</strong> {wbPreview.persona_instructions}</p>
      {/if}
      {#if wbPreview.entries.length === 0}
        <p class="empty-hint">No lore entries in this source.</p>
      {:else}
        <ul class="wb-entries">
          {#each wbPreview.entries as row (row.entry_key)}
            <li class="wb-entry">
              <span class="wb-key">{row.entry_key}</span>
              <span class="wb-meta">{row.position} · order {row.insertion_order}{row.enabled ? '' : ' · disabled'}</span>
              <p class="wb-content">{row.content.length > 140 ? row.content.slice(0, 140) + '…' : row.content}</p>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {/if}

  {#if error}
    <p class="error">{error}</p>
  {/if}

  {#if loading}
    <p class="loading">Loading characters…</p>
  {:else if characters.length === 0}
    <div class="empty-state">
      <p>No characters yet.</p>
      <p class="empty-hint">Players create characters from the Player View — direct them to <strong>Player View → Create Character</strong>.</p>
    </div>
  {:else}
    <div class="layout">
      <!-- Character list -->
      <aside class="char-list">
        {#each characters as pc (pc.id)}
          <button
            class="char-item"
            class:selected={selected?.id === pc.id}
            onclick={() => select(pc)}
          >
            <div class="char-row">
              <span class="player-name">{pc.player_name}</span>
              <span class="badge {statusClass(pc.status)}">{statusBadge(pc.status)}</span>
            </div>
            {#if pc.concept}
              <span class="concept">{pc.concept}</span>
            {:else}
              <span class="concept empty">No concept yet</span>
            {/if}
          </button>
        {/each}
      </aside>

      <!-- Detail panel -->
      <main class="char-detail">
        {#if !selected}
          <div class="select-prompt">
            <p>Select a character to review.</p>
          </div>
        {:else}
          <div class="detail-header">
            <div class="detail-title">
              <h2>{selectedCard?.title ?? selected.player_name + "'s Character"}</h2>
              <span class="badge {statusClass(selected.status)}">{statusBadge(selected.status)}</span>
            </div>
            <div class="player-info">Player: <strong>{selected.player_name}</strong></div>
            {#if selected.concept}
              <div class="concept-line">{selected.concept}</div>
            {/if}
          </div>

          <!-- World card (submitted content) -->
          {#if selectedCard}
            <section class="card-section">
              <h3>Submitted Character</h3>
              <div class="card-content prose">
                <!-- eslint-disable-next-line svelte/no-at-html-tags -->
                {@html renderMarkdown(selectedCard.content)}
              </div>
            </section>
          {:else if selected.status === 'draft'}
            <div class="draft-notice">
              <p>This character is still being created. The player hasn't submitted it yet.</p>
            </div>
          {/if}

          <!-- Behavioral skeleton + seed QA record -->
          {#if selectedSkeleton && selectedSkeleton.dominant.length > 0}
            <section class="skeleton-section">
              <h3>Behavioral Skeleton <span class="section-hint">from {selectedSkeleton.answered_count} scenario answer{selectedSkeleton.answered_count === 1 ? '' : 's'}</span></h3>
              <div class="skeleton-chips">
                {#each selectedSkeleton.dominant as p (p.id)}
                  <div class="skel-chip">
                    <span class="skel-name">{p.name}</span>
                    <span class="skel-cat">{p.category.replace('_', ' ')}</span>
                    <p class="skel-desc">{p.description}</p>
                  </div>
                {/each}
              </div>
            </section>
          {/if}

          {#if selectedScenarios.length > 0}
            <section class="seed-qa-section">
              <h3>Seed QA Answers <span class="section-hint">{selectedScenarios.length} scenario{selectedScenarios.length === 1 ? '' : 's'}</span></h3>
              <div class="scenario-log">
                {#each selectedScenarios as sc (sc.id)}
                  <div class="scenario-entry">
                    <div class="scenario-header">
                      <span class="scenario-turn">#{sc.turn}</span>
                      {#if sc.plot_seed_card_id}
                        <span class="scenario-seed">· rooted in plot seed</span>
                      {/if}
                    </div>
                    <p class="scenario-prompt">{sc.prompt}</p>
                    <p class="scenario-answer"><strong>Answered:</strong> {formatAnswer(sc, answersByScenario(sc.id))}</p>
                  </div>
                {/each}
              </div>
            </section>
          {/if}

          <!-- GM actions -->
          {#if selected.status === 'pending_review'}
            <div class="action-bar">
              <button class="btn-approve" disabled={acting} onclick={approve}>
                {acting ? '…' : 'Approve'}
              </button>
              <button class="btn-reject" disabled={acting} onclick={reject}>
                {acting ? '…' : 'Return for Revision'}
              </button>
            </div>
          {:else if selected.status === 'approved'}
            <div class="status-notice approved-notice">Character approved — they're ready to play.</div>
          {:else if selected.status === 'rejected'}
            <div class="status-notice rejected-notice">Returned to player for revision.</div>
            <button class="btn-ghost" disabled={acting} onclick={approve}>Approve anyway</button>
          {/if}

          <!-- Composted GM notes (replaces raw conversation by default) -->
          {#if selectedExchanges.length > 0}
            <section class="gm-notes-section">
              <div class="gm-notes-header">
                <h3>Notes for the GM <span class="section-hint">composted from the creation conversation</span></h3>
                <div class="gm-notes-actions">
                  <button class="btn-ghost" disabled={gmNotesLoading} onclick={regenerateGmNotes}>
                    {gmNotesLoading ? 'Composting…' : (selectedGmNotes.length === 0 ? 'Generate notes' : 'Regenerate')}
                  </button>
                  {#if conversationShared}
                    <button class="btn-ghost" onclick={() => { showRawConversation = !showRawConversation; }}>
                      {showRawConversation ? 'Hide raw conversation' : 'Show raw conversation'}
                    </button>
                  {/if}
                </div>
              </div>

              {#if selectedGmNotes.length === 0 && !gmNotesLoading}
                <p class="empty-hint">No composted notes yet. The player's conversation is private until notes are generated.</p>
              {:else}
                <ul class="gm-note-list">
                  {#each selectedGmNotes as note (note.note)}
                    <li class="gm-note-item">
                      <span class="gm-note-kind">{gmNoteKindLabel(note.kind)}</span>
                      <span class="gm-note-body">{note.note}</span>
                    </li>
                  {/each}
                </ul>
              {/if}

              {#if !conversationShared}
                <p class="privacy-note">The player kept their creation conversation private. Only the composted notes above are shared.</p>
              {:else if showRawConversation}
                <details open class="raw-conv">
                  <summary>Raw conversation ({selectedExchanges.length} exchanges) — shared by the player</summary>
                  <div class="exchange-log">
                    {#each selectedExchanges as ex (ex.id)}
                      <div class="ex-entry">
                        <div class="ex-phase-tag">{ex.phase} · turn {ex.turn}</div>
                        <div class="ex-player">
                          <span class="ex-label">Player</span>
                          <p>{ex.player_text}</p>
                        </div>
                        <div class="ex-kyma">
                          <span class="ex-label">Kyma{ex.model_used ? ' · ' + ex.model_used.split('-').slice(0,2).join('-') : ''}</span>
                          <!-- eslint-disable-next-line svelte/no-at-html-tags -->
                          {@html renderMarkdown(stripCharacterBlock(ex.llm_response))}
                        </div>
                      </div>
                    {/each}
                  </div>
                </details>
              {/if}
            </section>
          {/if}
        {/if}
      </main>
    </div>
  {/if}
</div>

<style>
  .worldbook-import { margin-top: 0.4rem; }
  .wb-preview {
    margin: 0.4rem 0 1rem;
    padding: 0.75rem 1rem;
    background: #161616;
    border: 1px solid #2a2a2a;
    border-radius: 6px;
  }
  .wb-persona { color: #c4c0ba; font-size: 0.85rem; margin: 0 0 0.5rem; }
  .wb-entries { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 0.5rem; }
  .wb-entry { border-left: 3px solid #5a8bc9; padding-left: 0.7rem; }
  .wb-key { color: #f0ece4; font-size: 0.88rem; font-weight: 500; margin-right: 0.5rem; }
  .wb-meta { color: #6b6560; font-size: 0.7rem; }
  .wb-content { color: #a09a90; font-size: 0.82rem; margin: 0.2rem 0 0; line-height: 1.5; }

  .characters-page {
    padding: 1.5rem;
    max-width: 1100px;
    margin: 0 auto;
  }

  .page-header {
    display: flex;
    align-items: baseline;
    gap: 1rem;
    margin-bottom: 1.5rem;
  }
  .page-header h1 { font-size: 1.3rem; color: #f0ece4; margin: 0; }
  .count { font-size: 0.8rem; color: #4a4a4a; }

  .error { color: #e85050; margin-bottom: 1rem; }
  .loading { color: #8b8680; }

  .empty-state {
    padding: 3rem;
    text-align: center;
    color: #8b8680;
  }
  .empty-hint { font-size: 0.85rem; margin-top: 0.5rem; }
  .empty-hint strong { color: #c4c0ba; }

  .layout {
    display: grid;
    grid-template-columns: 240px 1fr;
    gap: 1.5rem;
    align-items: start;
  }

  /* Character list */
  .char-list {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    border: 1px solid #2a2a2a;
    border-radius: 6px;
    overflow: hidden;
  }

  .char-item {
    width: 100%;
    text-align: left;
    background: none;
    border: none;
    padding: 0.75rem 1rem;
    cursor: pointer;
    border-bottom: 1px solid #1e1e1e;
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
    transition: background 0.15s;
  }
  .char-item:hover { background: #1e1e1e; }
  .char-item.selected { background: #1e2420; }
  .char-item:last-child { border-bottom: none; }

  .char-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
  }

  .player-name { font-size: 0.9rem; color: #e0dcd6; font-weight: 500; }

  .concept {
    font-size: 0.75rem;
    color: #8b8680;
    font-style: italic;
  }
  .concept.empty { color: #3a3a3a; }

  /* Badges */
  .badge {
    font-size: 0.65rem;
    text-transform: uppercase;
    letter-spacing: 0.07em;
    padding: 0.1rem 0.4rem;
    border-radius: 3px;
    white-space: nowrap;
  }
  .badge-draft { color: #4a4a4a; background: #1e1e1e; }
  .badge-pending { color: #c9a55a; background: #2a2510; }
  .badge-approved { color: #8ba55a; background: #1a2510; }
  .badge-rejected { color: #e85050; background: #2a1010; }

  /* Detail panel */
  .char-detail {
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
  }

  .select-prompt {
    padding: 3rem;
    text-align: center;
    color: #4a4a4a;
  }

  .detail-header {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .detail-title {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }
  .detail-title h2 { font-size: 1.2rem; color: #f0ece4; margin: 0; }

  .player-info { font-size: 0.8rem; color: #8b8680; }
  .player-info strong { color: #c4c0ba; }

  .concept-line {
    font-size: 0.9rem;
    color: #c9a55a;
    font-style: italic;
  }

  .card-section h3, .skeleton-section h3, .seed-qa-section h3, .gm-notes-section h3 {
    font-size: 0.8rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: #4a4a4a;
    margin: 0 0 0.75rem;
  }
  .section-hint {
    font-size: 0.7rem;
    text-transform: none;
    letter-spacing: 0;
    color: #6b6560;
    font-style: italic;
    margin-left: 0.4rem;
  }

  .skeleton-section { margin-top: 1.5rem; }
  .skeleton-chips {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .skel-chip {
    padding: 0.75rem 1rem;
    background: #1a1a1a;
    border: 1px solid #2a2a2a;
    border-left: 3px solid #c9a55a;
    border-radius: 4px;
  }
  .skel-name { font-size: 0.95rem; color: #f0ece4; font-weight: 500; }
  .skel-cat {
    font-size: 0.7rem;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: #6b6560;
    margin-left: 0.5rem;
  }
  .skel-desc {
    margin: 0.35rem 0 0;
    color: #c0bcb5;
    font-size: 0.85rem;
    line-height: 1.55;
  }

  .seed-qa-section { margin-top: 1.5rem; }
  .scenario-log { display: flex; flex-direction: column; gap: 0.75rem; }
  .scenario-entry {
    padding: 0.75rem 1rem;
    background: #161616;
    border: 1px solid #2a2a2a;
    border-radius: 4px;
  }
  .scenario-header {
    display: flex;
    gap: 0.4rem;
    font-size: 0.7rem;
    color: #6b6560;
    letter-spacing: 0.06em;
    margin-bottom: 0.35rem;
  }
  .scenario-turn { color: #c9a55a; font-weight: 600; }
  .scenario-prompt {
    margin: 0 0 0.4rem;
    color: #c4c0ba;
    font-size: 0.9rem;
    line-height: 1.55;
  }
  .scenario-answer {
    margin: 0;
    color: #8b8680;
    font-size: 0.85rem;
    line-height: 1.5;
  }
  .scenario-answer strong { color: #a09a90; font-weight: 500; }

  /* GM composted notes */
  .gm-notes-section { margin-top: 1.5rem; }
  .gm-notes-header {
    display: flex; justify-content: space-between; align-items: baseline;
    gap: 0.75rem; flex-wrap: wrap;
  }
  .gm-notes-actions { display: flex; gap: 0.4rem; }
  .btn-ghost {
    padding: 0.3rem 0.7rem; background: none; border: 1px solid #2a2a2a;
    color: #8b8680; border-radius: 4px; cursor: pointer; font-size: 0.75rem;
    transition: color 0.15s, border-color 0.15s; font-family: inherit;
  }
  .btn-ghost:hover:not(:disabled) { color: #c9a55a; border-color: #3a3530; }
  .btn-ghost:disabled { opacity: 0.5; cursor: default; }

  .empty-hint {
    color: #6b6560; font-size: 0.85rem; font-style: italic;
    margin: 0.5rem 0 0;
  }

  .gm-note-list {
    list-style: none; padding: 0; margin: 0.5rem 0 0;
    display: flex; flex-direction: column; gap: 0.5rem;
  }
  .gm-note-item {
    display: flex; gap: 0.75rem; align-items: baseline;
    padding: 0.65rem 0.85rem;
    background: #161616; border: 1px solid #2a2a2a;
    border-left: 3px solid #5a8bc9; border-radius: 4px;
  }
  .gm-note-kind {
    font-size: 0.65rem; letter-spacing: 0.08em; text-transform: uppercase;
    color: #5a8bc9; white-space: nowrap;
    padding: 0.1rem 0.4rem; background: #1e2530; border-radius: 3px;
    flex-shrink: 0;
  }
  .gm-note-body { color: #c4c0ba; font-size: 0.88rem; line-height: 1.5; }

  .raw-conv {
    margin-top: 1rem; padding-top: 0.75rem;
    border-top: 1px dashed #2a2a2a;
  }
  .raw-conv summary {
    font-size: 0.75rem; color: #6b6560; cursor: pointer;
    padding: 0.2rem 0;
  }
  .raw-conv summary:hover { color: #c9a55a; }

  .privacy-note {
    margin: 0.75rem 0 0;
    padding: 0.6rem 0.8rem;
    background: #161620;
    border: 1px dashed #2a2a3a;
    border-radius: 4px;
    color: #8b8680;
    font-size: 0.82rem;
    font-style: italic;
  }

  .card-content {
    background: #1a1a1a;
    border: 1px solid #2a2a2a;
    border-radius: 6px;
    padding: 1rem;
  }
  .card-content :global(p) { margin: 0 0 0.75rem; color: #c4c0ba; line-height: 1.6; }
  .card-content :global(p:last-child) { margin-bottom: 0; }
  .card-content :global(strong) { color: #e8e0d0; }
  .card-content :global(em) { color: #c9a55a; }
  .card-content :global(ul), .card-content :global(ol) { margin: 0.5rem 0 0.75rem; padding-left: 1.25rem; color: #c4c0ba; }

  .draft-notice {
    padding: 1rem;
    background: #1a1a1e;
    border: 1px solid #2a2a35;
    border-radius: 6px;
    color: #8b8680;
    font-size: 0.85rem;
  }

  .action-bar {
    display: flex;
    gap: 0.75rem;
  }

  .btn-approve {
    padding: 0.5rem 1.25rem;
    background: #1a2510;
    border: 1px solid #4a7c4a;
    color: #8ba55a;
    border-radius: 4px;
    cursor: pointer;
    font-size: 0.9rem;
    font-weight: 500;
    transition: background 0.15s;
  }
  .btn-approve:hover:not(:disabled) { background: #253015; }
  .btn-approve:disabled { opacity: 0.4; cursor: default; }

  .btn-reject {
    padding: 0.5rem 1.25rem;
    background: #2a1010;
    border: 1px solid #7c4a4a;
    color: #c87070;
    border-radius: 4px;
    cursor: pointer;
    font-size: 0.9rem;
    transition: background 0.15s;
  }
  .btn-reject:hover:not(:disabled) { background: #351515; }
  .btn-reject:disabled { opacity: 0.4; cursor: default; }

  .btn-ghost {
    padding: 0.4rem 0.8rem;
    background: none;
    border: 1px solid #2a2a2a;
    color: #8b8680;
    border-radius: 4px;
    cursor: pointer;
    font-size: 0.8rem;
    transition: color 0.15s, border-color 0.15s;
  }
  .btn-ghost:hover { color: #c9a55a; border-color: #3a3530; }

  .status-notice {
    padding: 0.6rem 1rem;
    border-radius: 4px;
    font-size: 0.85rem;
  }
  .approved-notice { background: #1a2510; color: #8ba55a; }
  .rejected-notice { background: #2a1010; color: #c87070; margin-bottom: 0.5rem; }

  /* Conversation log */
  .exchange-log {
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
    max-height: 500px;
    overflow-y: auto;
    border: 1px solid #2a2a2a;
    border-radius: 6px;
    padding: 1rem;
  }

  .ex-entry {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .ex-phase-tag {
    font-size: 0.7rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: #3a3a3a;
  }

  .ex-player, .ex-kyma {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .ex-label {
    font-size: 0.7rem;
    text-transform: uppercase;
    letter-spacing: 0.07em;
    color: #4a4a4a;
  }

  .ex-player {
    align-self: flex-end;
    max-width: 70%;
    background: #1e2a1e;
    border: 1px solid #2a3a2a;
    border-radius: 6px;
    padding: 0.6rem 0.75rem;
  }
  .ex-player .ex-label { color: #4a7c4a; }
  .ex-player p { margin: 0; color: #c4c0ba; font-size: 0.85rem; }

  .ex-kyma {
    max-width: 80%;
    background: #1a1a1f;
    border: 1px solid #2a2a35;
    border-radius: 6px;
    padding: 0.6rem 0.75rem;
  }
  .ex-kyma .ex-label { color: #7a6a9a; }
  .ex-kyma :global(p) { margin: 0 0 0.4rem; color: #c4c0ba; font-size: 0.85rem; line-height: 1.6; }
  .ex-kyma :global(p:last-child) { margin-bottom: 0; }
  .ex-kyma :global(strong) { color: #e8e0d0; }
</style>
