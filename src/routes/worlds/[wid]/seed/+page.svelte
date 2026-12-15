<script lang="ts">
  import { onMount } from 'svelte';
  import { getSeed, setSeed, setSeedAxis, explore, sealWorld, acceptCards, rejectCards, listExplorationExchanges, listWorldCards } from '$lib/tauri';
  import type { Seed, ExploreResponse, WorldCard, WorldEdge, StructuralContext, ExplorationExchange as DbExchange } from '$lib/tauri';
  import { page } from '$app/stores';
  import { renderMarkdown, stripCardsBlock } from '$lib/markdown';

  // --- State ---
  let seed = $state<Seed | null>(null);
  let seedInput = $state('');
  let planting = $state(false);
  let loaded = $state(false);

  // Exploration state
  type Phase = 'seed' | 'axis_above' | 'axis_here' | 'axis_below' | 'connections' | 'review';
  const PHASES: { key: Phase; label: string }[] = [
    { key: 'seed', label: 'Seed' },
    { key: 'axis_above', label: 'Above' },
    { key: 'axis_here', label: 'Here' },
    { key: 'axis_below', label: 'Below' },
    { key: 'connections', label: 'Connections' },
    { key: 'review', label: 'Review' },
  ];

  // World is sealed only when the GM explicitly clicks "Seal the world"
  let worldSealed = $state(false);

  interface Exchange {
    phase: Phase;
    gmText: string;
    llmText: string;
    cards: WorldCard[];
    edges: WorldEdge[];
    context: StructuralContext | null;
    modelUsed: string | null;
  }

  const DEEP_DIVE_MODEL = 'claude-sonnet-4-6';

  let currentPhase = $state<Phase>('seed');
  let exchanges = $state<Exchange[]>([]);
  let latestContext = $state<StructuralContext | null>(null);
  let gmInput = $state('');
  let exploring = $state(false);
  let error = $state('');

  // Card evolution: track recently-updated card IDs for flash animation
  let recentlyUpdatedIds = $state<Set<string>>(new Set());

  onMount(async () => {
    try {
      seed = await getSeed();
      if (seed) {
        worldSealed = seed.sealed;
        // Reload prior exchanges from DB
        try {
          const dbExchanges = await listExplorationExchanges();
          const allCards = await listWorldCards();

          if (dbExchanges.length > 0) {
            exchanges = dbExchanges.map(ex => {
              let cards: WorldCard[] = [];
              if (ex.cards_extracted_json) {
                try {
                  const proposed = JSON.parse(ex.cards_extracted_json) as Array<{ title: string }>;
                  cards = proposed
                    .map(p => allCards.find(c => c.title === p.title))
                    .filter((c): c is WorldCard => c != null);
                } catch { /* ignore parse errors */ }
              }
              return {
                phase: ex.phase as Phase,
                gmText: ex.gm_text,
                llmText: stripCardsBlock(ex.llm_response),
                cards,
                edges: [],
                context: ex.cpu_context_json ? (() => { try { return JSON.parse(ex.cpu_context_json); } catch { return null; } })() : null,
                modelUsed: ex.model_used ?? null,
              };
            });

            currentPhase = dbExchanges[dbExchanges.length - 1].phase as Phase;
          } else {
            currentPhase = 'axis_above';
          }
        } catch {
          currentPhase = 'axis_above';
        }
      }
    } catch (e) {
      error = String(e);
    } finally {
      loaded = true;
    }
  });

  async function handlePlant(event: Event) {
    event.preventDefault();
    const text = seedInput.trim();
    if (!text) return;
    planting = true;
    error = '';
    try {
      seed = await setSeed(text);

      // Immediately send seed to LLM for the seed reflection phase
      const resp = await explore('seed', text);
      latestContext = resp.structural_context;
      exchanges = [...exchanges, {
        phase: 'seed',
        gmText: text,
        llmText: stripCardsBlock(resp.llm_text),
        cards: resp.proposed_cards,
        edges: resp.proposed_edges,
        context: resp.structural_context,
        modelUsed: null,
      }];
      currentPhase = 'axis_above';
      seedInput = '';
    } catch (e) {
      error = String(e);
    } finally {
      planting = false;
    }
  }

  async function handleExplore(event: Event, deepDive = false) {
    event.preventDefault();
    const text = gmInput.trim();
    if (!text) return;
    exploring = true;
    error = '';
    const modelOverride = deepDive ? DEEP_DIVE_MODEL : undefined;
    try {
      const resp = await explore(currentPhase, text, modelOverride);
      latestContext = resp.structural_context;

      // Card evolution: update existing cards in prior exchanges
      if (resp.updated_card_ids.length > 0) {
        const updatedMap = new Map(
          resp.proposed_cards
            .filter(c => resp.updated_card_ids.includes(c.id))
            .map(c => [c.id, c])
        );
        // Update cards in prior exchanges to reflect evolution
        exchanges = exchanges.map(ex => ({
          ...ex,
          cards: ex.cards.map(c => updatedMap.get(c.id) ?? c)
        }));
        // Trigger flash animation
        recentlyUpdatedIds = new Set(resp.updated_card_ids);
        setTimeout(() => { recentlyUpdatedIds = new Set(); }, 2500);
      }

      // Only include genuinely new cards (not updates) in this exchange
      const newOnlyCards = resp.proposed_cards.filter(c => !resp.updated_card_ids.includes(c.id));

      exchanges = [...exchanges, {
        phase: currentPhase,
        gmText: text,
        llmText: stripCardsBlock(resp.llm_text),
        cards: newOnlyCards,
        edges: resp.proposed_edges,
        context: resp.structural_context,
        modelUsed: deepDive ? DEEP_DIVE_MODEL : null,
      }];
      gmInput = '';
    } catch (e) {
      error = String(e);
    } finally {
      exploring = false;
    }
  }

  async function advancePhase() {
    // Persist axis text when leaving an axis phase
    const axisMap: Record<string, string> = {
      axis_above: 'above',
      axis_here: 'here',
      axis_below: 'below',
    };
    const axisKey = axisMap[currentPhase];
    if (axisKey) {
      const phaseExchanges = exchanges.filter(e => e.phase === currentPhase);
      const lastExchange = phaseExchanges[phaseExchanges.length - 1];
      if (lastExchange) {
        try {
          seed = await setSeedAxis(axisKey, lastExchange.llmText);
        } catch (_) {
          // Non-critical — axis display may be empty but exploration continues
        }
      }
    }

    const idx = PHASES.findIndex(p => p.key === currentPhase);
    if (idx < PHASES.length - 1) {
      currentPhase = PHASES[idx + 1].key;
    }
  }

  function skipPhase() {
    advancePhase();
  }

  async function handleAcceptCard(card: WorldCard) {
    try {
      await acceptCards([card.id]);
      exchanges = exchanges.map(ex => ({
        ...ex,
        cards: ex.cards.map(c => c.id === card.id ? { ...c, status: 'accepted' } : c)
      }));
    } catch (e) {
      error = String(e);
    }
  }

  async function handleRejectCard(card: WorldCard) {
    try {
      await rejectCards([card.id]);
      exchanges = exchanges.map(ex => ({
        ...ex,
        cards: ex.cards.map(c => c.id === card.id ? { ...c, status: 'rejected' } : c)
      }));
    } catch (e) {
      error = String(e);
    }
  }

  function phaseLabel(phase: string): string {
    return PHASES.find(p => p.key === phase)?.label ?? phase;
  }

  function phasePrompt(phase: Phase): string {
    switch (phase) {
      case 'axis_above': return 'What powers, themes, or cosmic forces govern this world from above?';
      case 'axis_here': return 'Who lives in this world now? What factions, tensions, or daily realities define it?';
      case 'axis_below': return "What's buried? What history, unresolved conflicts, or secrets lie beneath the surface?";
      case 'connections': return 'How do these elements relate to each other? What tensions, alliances, or dependencies exist?';
      case 'review': return 'Anything else to add before we summarize your world?';
      default: return '';
    }
  }

  let sealing = $state(false);

  async function handleSealWorld() {
    if (!confirm('Seal this world? You can still browse and edit cards, but the guided exploration is complete.')) return;
    sealing = true;
    error = '';
    try {
      // Persist any axis text from current phase before sealing
      await advancePhase();
      seed = await sealWorld();
      worldSealed = true;
    } catch (e) {
      error = String(e);
    } finally {
      sealing = false;
    }
  }

  let allProposedCards = $derived(exchanges.flatMap(e => e.cards).filter(c => c.status === 'proposed' || c.status === 'revised'));
  let isReviewPhase = $derived(currentPhase === 'review');

  // The furthest phase reached — prevents submitting from past phases
  let furthestPhaseIdx = $derived(() => {
    let max = 0;
    for (const ex of exchanges) {
      const idx = PHASES.findIndex(p => p.key === ex.phase);
      if (idx > max) max = idx;
    }
    return max;
  });
  let currentPhaseIdx = $derived(PHASES.findIndex(p => p.key === currentPhase));
  let isViewingPast = $derived(currentPhaseIdx < furthestPhaseIdx());
</script>

<div class="seed-page">
  {#if !loaded}
    <p class="loading">Loading...</p>
  {:else if !seed}
    <!-- The opening question -->
    <div class="seed-prompt">
      <h2>World Seed</h2>
      <p class="opening-question">
        What is the one thing at the center of your world &mdash; the image, place, tension,
        or person that everything else exists because of?
      </p>
      <form onsubmit={handlePlant}>
        <textarea
          bind:value={seedInput}
          placeholder="A temple built over a wound in the earth that won't stop bleeding..."
          rows={4}
          disabled={planting}
        ></textarea>
        <div class="actions">
          <span class="hint">One to three sentences is perfect.</span>
          <button type="submit" disabled={!seedInput.trim() || planting}>
            {planting ? 'Planting...' : 'Plant the Seed'}
          </button>
        </div>
      </form>
      {#if error}
        <p class="error">{error}</p>
      {/if}
    </div>
  {:else}
    <!-- Exploration flow -->
    <div class="exploration-layout">
    <div class="exploration">
      <!-- Phase indicator -->
      <nav class="phase-bar">
        {#each PHASES as phase, i}
          {@const phaseCount = exchanges.filter(e => e.phase === phase.key).length}
          <button
            class="phase-pill"
            class:active={currentPhase === phase.key}
            class:done={phaseCount > 0}
            disabled={i > furthestPhaseIdx()}
            onclick={() => { currentPhase = phase.key; }}
          >
            {phase.label}
            {#if phaseCount > 0}
              <span class="turn-check">&#10003;</span>
            {/if}
          </button>
        {/each}
      </nav>

      <!-- Seed display -->
      <div class="seed-display">
        <span class="seed-label">Center</span>
        <p class="seed-text">{seed.center_text}</p>
      </div>

      <!-- Exchange history -->
      <div class="exchanges">
        {#each exchanges as exchange, i}
          <div class="exchange">
            <div class="exchange-phase">{phaseLabel(exchange.phase)}</div>
            <div class="gm-turn">
              <span class="turn-label">You</span>
              <p>{exchange.gmText}</p>
            </div>
            <div class="kyma-turn" class:deep-dive={exchange.modelUsed != null}>
              <span class="turn-label">Kyma{#if exchange.modelUsed}<span class="deep-dive-badge">deep dive</span>{/if}</span>
              <div class="kyma-text">{@html renderMarkdown(exchange.llmText)}</div>
            </div>
          </div>
        {/each}
      </div>

      <!-- Input for current phase -->
      {#if !worldSealed}
        {#if isViewingPast}
          <div class="explore-input">
            <p class="viewing-past">Viewing earlier exchanges. <button class="link-btn" onclick={() => { currentPhase = PHASES[furthestPhaseIdx()].key; }}>Return to current phase</button></p>
          </div>
        {:else}
          <div class="explore-input">
            <p class="phase-prompt">{phasePrompt(currentPhase)}</p>
            <form onsubmit={handleExplore}>
              <textarea
                bind:value={gmInput}
                placeholder="Describe what comes to mind..."
                rows={3}
                disabled={exploring}
              ></textarea>
              <div class="actions">
                <div class="actions-left">
                  {#if !isReviewPhase}
                    <button type="button" class="skip-btn" onclick={skipPhase} disabled={exploring}>
                      Skip to {PHASES[PHASES.findIndex(p => p.key === currentPhase) + 1]?.label ?? 'end'}
                    </button>
                    {#if exchanges.filter(e => e.phase === currentPhase).length > 0}
                      <button type="button" class="move-on-btn" onclick={advancePhase} disabled={exploring}>
                        Move on &rarr;
                      </button>
                    {/if}
                  {:else}
                    <button type="button" class="seal-btn" onclick={handleSealWorld} disabled={exploring || sealing}>
                      {sealing ? 'Sealing...' : 'Seal the World'}
                    </button>
                  {/if}
                </div>
                <div class="send-buttons">
                  <button type="submit" disabled={!gmInput.trim() || exploring}>
                    {exploring ? 'Exploring...' : 'Continue'}
                  </button>
                  <button type="button" class="deep-dive-btn" disabled={!gmInput.trim() || exploring}
                    onclick={(e) => handleExplore(e, true)}
                    title="Send to a more capable model for deeper exploration"
                  >
                    Deep Dive
                  </button>
                </div>
              </div>
            </form>
            {#if error}
              <p class="error">{error}</p>
            {/if}
          </div>
        {/if}
      {:else}
        <div class="complete">
          <h3>World seeded.</h3>
          <p>Your world has a center, depth, and connections.</p>
          <nav class="complete-nav">
            <a href="/worlds/{$page.params.wid}">View Overview</a>
            <a href="/worlds/{$page.params.wid}/cards">Browse Cards</a>
          </nav>
        </div>
      {/if}
    </div>

    <!-- Cards sidebar -->
    {#if seed}
      <aside class="cards-sidebar">
        <h4>Forming Cards</h4>
        {#each allProposedCards as card}
          <div class="sidebar-card"
            class:accepted={card.status === 'accepted'}
            class:rejected={card.status === 'rejected'}
            class:revised={card.status === 'revised'}
            class:just-updated={recentlyUpdatedIds.has(card.id)}
          >
            <div class="card-header">
              <span class="card-type">{card.card_type}</span>
              <span class="card-title">{card.title}</span>
              {#if card.status === 'revised'}
                <span class="revised-badge">revised</span>
              {/if}
            </div>
            <div class="card-content">{@html renderMarkdown(card.content)}</div>
            {#if card.status === 'proposed' || card.status === 'revised'}
              <div class="card-actions">
                <button class="accept-btn" onclick={() => handleAcceptCard(card)}>Accept</button>
                <button class="reject-btn" onclick={() => handleRejectCard(card)}>Dismiss</button>
              </div>
            {:else}
              <span class="card-status">{card.status}</span>
            {/if}
          </div>
        {/each}

        <!-- Structural insights collapsed at bottom -->
        {#if latestContext}
          <div class="sidebar-insights">
            <h5>Insights</h5>
            <div class="stats">
              <span>{latestContext.card_count} cards</span>
              <span>{latestContext.edge_count} connections</span>
            </div>
            {#if latestContext.gaps.length > 0}
              {#each latestContext.gaps as gap}
                <p class="gap-item">{gap}</p>
              {/each}
            {/if}
          </div>
        {/if}
      </aside>
    {/if}
    </div>
  {/if}
</div>

<style>
  .seed-page {
    min-height: 60vh;
  }

  .seed-prompt {
    max-width: 560px;
    margin: 0 auto;
    padding-top: 8vh;
  }

  h2 {
    font-size: 1.3rem;
    font-weight: 300;
    letter-spacing: 0.1em;
    color: #f0ece4;
    margin: 0 0 1.5rem;
  }

  .opening-question {
    font-size: 1.1rem;
    line-height: 1.7;
    color: #c9a55a;
    margin-bottom: 2rem;
    font-style: italic;
  }

  textarea {
    width: 100%;
    padding: 1rem;
    background: #252525;
    border: 1px solid #3a3a3a;
    border-radius: 8px;
    color: #e8e6e3;
    font-size: 0.95rem;
    line-height: 1.6;
    resize: vertical;
    outline: none;
    font-family: inherit;
    transition: border-color 0.2s;
    box-sizing: border-box;
  }

  textarea:focus { border-color: #c9a55a; }
  textarea::placeholder { color: #5a5550; font-style: italic; }

  .actions {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-top: 0.75rem;
  }

  .hint {
    font-size: 0.8rem;
    color: #6b6560;
  }

  button {
    padding: 0.6rem 1.2rem;
    background: #2a2520;
    border: 1px solid #4a3f35;
    border-radius: 6px;
    color: #c9a55a;
    font-size: 0.85rem;
    cursor: pointer;
    transition: background 0.2s, border-color 0.2s;
  }

  button:hover:not(:disabled) { background: #352e26; border-color: #c9a55a; }
  button:disabled { opacity: 0.4; cursor: default; }

  .error { color: #e85050; font-size: 0.85rem; margin-top: 0.5rem; }
  .viewing-past { color: #8b8680; font-size: 0.85rem; font-style: italic; text-align: center; padding: 1rem 0; }
  .link-btn { background: none; border: none; color: #c9a55a; cursor: pointer; font-size: 0.85rem; text-decoration: underline; padding: 0; }
  .link-btn:hover { color: #e8d5a0; }
  .loading { text-align: center; color: #6b6560; }

  /* Phase bar */
  .phase-bar {
    display: flex;
    gap: 0.4rem;
    margin-bottom: 1.5rem;
    flex-wrap: wrap;
    position: sticky;
    top: 49px;
    z-index: 10;
    background: #1a1a1a;
    padding: 0.75rem 0.5rem;
    margin: -0.5rem -0.5rem 1.5rem;
    border-bottom: 1px solid #2a2a2a;
    border-radius: 0;
  }

  .phase-pill {
    padding: 0.35rem 0.8rem;
    font-size: 0.75rem;
    background: #1e1e1e;
    border: 1px solid #333;
    border-radius: 20px;
    color: #6b6560;
  }

  .phase-pill.active { border-color: #c9a55a; color: #c9a55a; }
  .phase-pill.done { color: #8b8680; background: #252525; }
  .phase-pill:disabled { opacity: 0.3; cursor: not-allowed; }

  /* Seed display */
  .seed-display {
    padding: 1rem 1.2rem;
    background: #1e1e1e;
    border-left: 3px solid #c9a55a;
    border-radius: 0 6px 6px 0;
    margin-bottom: 2rem;
  }

  .seed-label {
    font-size: 0.7rem;
    text-transform: uppercase;
    letter-spacing: 0.1em;
    color: #c9a55a;
  }

  .seed-text {
    margin: 0.3rem 0 0;
    color: #e8e6e3;
    line-height: 1.6;
  }

  /* Exchanges */
  .exchanges {
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
    margin-bottom: 2rem;
  }

  .exchange {
    border: 1px solid #2a2a2a;
    border-radius: 8px;
    overflow: hidden;
  }

  .exchange-phase {
    padding: 0.4rem 1rem;
    background: #1a1a1a;
    font-size: 0.7rem;
    text-transform: uppercase;
    letter-spacing: 0.1em;
    color: #6b6560;
    border-bottom: 1px solid #2a2a2a;
  }

  .gm-turn, .kyma-turn {
    padding: 0.8rem 1rem;
  }

  .gm-turn { background: #222; }
  .kyma-turn { background: #1e1e1e; border-top: 1px solid #2a2a2a; }

  .turn-label {
    font-size: 0.7rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: #6b6560;
  }

  .gm-turn p {
    margin: 0.3rem 0 0;
    color: #d0ccc5;
    line-height: 1.6;
    font-size: 0.95rem;
    white-space: pre-wrap;
  }

  .kyma-text {
    margin: 0.3rem 0 0;
  }

  .card-header {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin-bottom: 0.3rem;
  }

  .card-type {
    font-size: 0.65rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: #8b8680;
    padding: 0.15rem 0.4rem;
    background: #1e1e1e;
    border-radius: 3px;
  }

  .card-title {
    font-size: 0.9rem;
    font-weight: 500;
    color: #f0ece4;
  }

  .card-content {
    margin: 0;
    font-size: 0.85rem;
    color: #a8a4a0;
    line-height: 1.5;
  }

  .card-actions {
    display: flex;
    gap: 0.4rem;
    margin-top: 0.5rem;
  }

  .accept-btn { font-size: 0.75rem; padding: 0.3rem 0.7rem; }
  .reject-btn {
    font-size: 0.75rem;
    padding: 0.3rem 0.7rem;
    color: #6b6560;
    background: transparent;
    border-color: #333;
  }

  .card-status {
    font-size: 0.7rem;
    color: #6b6560;
    margin-top: 0.4rem;
    display: block;
  }

  /* Explore input */
  .explore-input {
    border-top: 1px solid #2a2a2a;
    padding-top: 1.5rem;
  }

  .phase-prompt {
    font-size: 0.95rem;
    color: #c9a55a;
    font-style: italic;
    margin-bottom: 1rem;
    line-height: 1.6;
  }

  .actions-left {
    display: flex;
    gap: 0.4rem;
  }

  .skip-btn {
    color: #6b6560;
    background: transparent;
    border-color: #333;
    font-size: 0.8rem;
  }

  .move-on-btn {
    color: #c9a55a;
    background: #2a2520;
    border-color: #4a3f35;
    font-size: 0.8rem;
  }

  .seal-btn {
    color: #c9a55a;
    background: #2a2520;
    border: 1px solid #c9a55a;
    font-size: 0.85rem;
    font-weight: 500;
    letter-spacing: 0.04em;
  }

  .seal-btn:hover:not(:disabled) {
    background: #352e26;
  }

  .send-buttons {
    display: flex;
    gap: 0.4rem;
  }

  .deep-dive-btn {
    color: #7db8e8;
    background: #1a2530;
    border-color: #2a4050;
    font-size: 0.8rem;
  }

  .deep-dive-btn:hover:not(:disabled) {
    background: #223040;
    border-color: #7db8e8;
  }

  .kyma-turn.deep-dive {
    border-left: 2px solid #7db8e8;
  }

  .deep-dive-badge {
    font-size: 0.55rem;
    color: #7db8e8;
    background: #1a2530;
    padding: 0.1rem 0.35rem;
    border-radius: 3px;
    margin-left: 0.4rem;
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  /* Complete */
  .complete {
    text-align: center;
    padding: 2rem 0;
  }

  .complete h3 {
    font-size: 1.1rem;
    font-weight: 300;
    letter-spacing: 0.08em;
    color: #c9a55a;
    margin: 0 0 0.5rem;
  }

  .complete p {
    color: #6b6560;
    font-size: 0.9rem;
  }

  .complete-nav {
    display: flex;
    gap: 0.75rem;
    justify-content: center;
    margin-top: 1rem;
  }

  .complete-nav a {
    padding: 0.6rem 1.2rem;
    background: #222;
    border: 1px solid #333;
    border-radius: 6px;
    color: #c9a55a;
    text-decoration: none;
    font-size: 0.85rem;
    transition: background 0.2s, border-color 0.2s;
  }

  .complete-nav a:hover {
    background: #2a2520;
    border-color: #4a3f35;
  }

  /* Exploration layout with sidebar */
  .exploration-layout {
    display: flex;
    gap: 1.5rem;
    align-items: flex-start;
  }

  .exploration {
    flex: 1;
    min-width: 0;
  }

  .cards-sidebar {
    width: 280px;
    flex-shrink: 0;
    position: sticky;
    top: 3.5rem;
    max-height: calc(100vh - 5rem);
    overflow-y: auto;
    padding: 1rem;
    background: #1a1a1a;
    border: 1px solid #2a2a2a;
    border-radius: 8px;
    font-size: 0.8rem;
  }

  .cards-sidebar h4 {
    margin: 0 0 0.75rem;
    font-size: 0.75rem;
    text-transform: uppercase;
    letter-spacing: 0.1em;
    color: #c9a55a;
    font-weight: 500;
  }

  .cards-sidebar h5 {
    margin: 0.75rem 0 0.3rem;
    font-size: 0.7rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: #6b6560;
    font-weight: 500;
  }

  .sidebar-card {
    padding: 0.6rem;
    background: #252525;
    border: 1px solid #333;
    border-radius: 6px;
    margin-bottom: 0.5rem;
    transition: border-color 0.2s;
  }

  .sidebar-card.accepted { border-color: #4a8c5c; }
  .sidebar-card.rejected { opacity: 0.4; }
  .sidebar-card.revised { border-color: #c9a55a; }

  @keyframes card-evolved {
    0% { border-color: #c9a55a; box-shadow: 0 0 8px rgba(201, 165, 90, 0.5); }
    100% { border-color: #333; box-shadow: none; }
  }

  .sidebar-card.just-updated {
    animation: card-evolved 2.5s ease-out forwards;
  }

  .revised-badge {
    font-size: 0.55rem;
    color: #c9a55a;
    background: #2a2520;
    padding: 0.1rem 0.35rem;
    border-radius: 3px;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    margin-left: auto;
  }

  .sidebar-insights {
    margin-top: 1rem;
    padding-top: 0.75rem;
    border-top: 1px solid #2a2a2a;
  }

  .stats {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }

  .stats span {
    font-size: 0.7rem;
    padding: 0.15rem 0.4rem;
    background: #252525;
    border-radius: 3px;
    color: #8b8680;
  }

  .gap-item {
    margin: 0.3rem 0;
    color: #8b8680;
    line-height: 1.4;
    font-size: 0.78rem;
  }

  /* Markdown content styling */
  .kyma-text :global(p) {
    margin: 0.4rem 0;
    color: #d0ccc5;
    line-height: 1.6;
    font-size: 0.95rem;
  }

  .kyma-text :global(p:first-child) { margin-top: 0; }
  .kyma-text :global(p:last-child) { margin-bottom: 0; }

  .kyma-text :global(strong) {
    color: #f0ece4;
    font-weight: 600;
  }

  .kyma-text :global(em) {
    color: #c9a55a;
  }

  .kyma-text :global(ul), .kyma-text :global(ol) {
    margin: 0.4rem 0;
    padding-left: 1.2rem;
  }

  .kyma-text :global(li) {
    margin: 0.2rem 0;
    color: #d0ccc5;
    line-height: 1.5;
  }

  .card-content :global(p) {
    margin: 0;
    color: #a8a4a0;
    line-height: 1.5;
    font-size: 0.85rem;
  }

  .card-content :global(strong) {
    color: #d0ccc5;
    font-weight: 600;
  }

  .turn-check {
    font-size: 0.6rem;
    color: #4a8c5c;
    margin-left: 0.15rem;
  }

  @media (max-width: 800px) {
    .exploration-layout {
      flex-direction: column;
    }
    .cards-sidebar {
      width: 100%;
      position: static;
      max-height: none;
    }
  }
</style>
