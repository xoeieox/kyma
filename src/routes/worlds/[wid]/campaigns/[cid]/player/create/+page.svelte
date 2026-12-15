<script lang="ts">
  import { onMount } from 'svelte';
  import { page } from '$app/stores';
  import { goto } from '$app/navigation';
  import {
    createCharacter, characterExplore, submitCharacter,
    listCharacterExchanges, listCharacters,
    generateNextScenario, submitScenarioAnswer, revealSkeleton, completeSeedQa,
    getBehavioralRecord, listCreationScenarios, listCreationAnswers,
    synthesizeBackstory, synthesizeGmNotes, setConversationShared,
  } from '$lib/tauri';
  import type {
    PlayerCharacter, CharacterExchange,
    ScenarioWithOptions, SkeletonReveal, BehavioralRecord,
    ProposedCharacter, WorldCard,
  } from '$lib/tauri';
  import { getPlayerWorldCards } from '$lib/tauri';
  import LinkedMarkdown from '$lib/components/LinkedMarkdown.svelte';

  // --- Conversation phases (unchanged from prior flow) ---
  type Phase = 'concept' | 'background' | 'connections' | 'finalization';

  const PHASES: { key: Phase; label: string; hint: string }[] = [
    { key: 'concept',      label: 'Concept',      hint: 'Who are you, in one breath?' },
    { key: 'background',   label: 'Background',   hint: 'Where did you come from?' },
    { key: 'connections',  label: 'Connections',  hint: 'How do you fit into this world?' },
    { key: 'finalization', label: 'Finalize',     hint: 'Ready to submit for GM review' },
  ];

  const DEEP_DIVE_MODEL = 'claude-sonnet-4-6';
  // Must match TARGET_SCENARIO_COUNT in src-tauri/src/commands/creation.rs.
  const TARGET_SCENARIO_COUNT = 8;

  // --- Stages of the character-first flow ---
  // intro       → choose a player name, no character yet
  // framing     → permission text before scenarios
  // qa          → scenario loop
  // reveal      → skeleton reveal screen
  // conversation → existing conversational phases
  type Stage = 'intro' | 'framing' | 'qa' | 'reveal' | 'conversation';

  // --- State ---
  let character = $state<PlayerCharacter | null>(null);
  let exchanges = $state<CharacterExchange[]>([]);
  let stage = $state<Stage>('intro');
  let currentPhase = $state<Phase>('concept');
  let playerInput = $state('');
  let exploring = $state(false);
  let error = $state('');
  let loaded = $state(false);

  // Seed QA state
  let record = $state<BehavioralRecord>({ affinities: {}, answered_count: 0 });
  let currentScenario = $state<ScenarioWithOptions | null>(null);
  let scenarioLoading = $state(false);
  let answerLoading = $state(false);
  let customAnswer = $state('');
  let showCustom = $state(false);
  let skeleton = $state<SkeletonReveal | null>(null);

  // Proposed-character cards parsed from each LLM turn, keyed by local exchange id.
  let proposedByExchange = $state<Record<string, ProposedCharacter>>({});

  // World reference drawer (player-visible cards)
  let worldRefCards = $state<WorldCard[]>([]);
  let showWorldRef = $state(false);

  // Intro form state
  let newPlayerName = $state('');
  let creatingCharacter = $state(false);

  // Submit modal state
  let showSubmitModal = $state(false);
  let submitTitle = $state('');
  let submitContent = $state('');
  let submitConcept = $state('');
  let submitShareConversation = $state(false);
  let submitting = $state(false);
  let submitError = $state('');
  let synthesizing = $state(false);

  const worldId = $derived($page.params.wid);
  const campaignId = $derived($page.params.cid);

  function extractCharacterBlock(raw: string): ProposedCharacter | null {
    const open = raw.indexOf('<character>');
    const close = raw.indexOf('</character>');
    if (open === -1 || close === -1 || close <= open) return null;
    const json = raw.slice(open + '<character>'.length, close).trim();
    try {
      const obj = JSON.parse(json);
      if (typeof obj.title !== 'string' || typeof obj.content !== 'string') return null;
      return {
        title: obj.title,
        content: obj.content,
        concept: typeof obj.concept === 'string' ? obj.concept : null,
        connects_to: Array.isArray(obj.connects_to) ? obj.connects_to : [],
      };
    } catch {
      return null;
    }
  }

  function parseMetadata(pc: PlayerCharacter): { qa_completed_at: string | null } {
    if (!pc.metadata_json) return { qa_completed_at: null };
    try {
      const m = JSON.parse(pc.metadata_json);
      return { qa_completed_at: m.qa_completed_at ?? null };
    } catch {
      return { qa_completed_at: null };
    }
  }

  async function hydrateFromCharacter(pc: PlayerCharacter) {
    character = pc;
    const meta = parseMetadata(pc);

    // Load behavioral record + scenario progress
    try {
      record = await getBehavioralRecord(pc.id);
    } catch {
      record = { affinities: {}, answered_count: 0 };
    }

    if (meta.qa_completed_at) {
      // Past the reveal — drop into conversation stage
      stage = 'conversation';
      const [exs, worldCards] = await Promise.all([
        listCharacterExchanges(pc.id),
        getPlayerWorldCards().catch(() => [] as WorldCard[]),
      ]);
      exchanges = exs;
      worldRefCards = worldCards;
      if (exs.length > 0) {
        currentPhase = exs[exs.length - 1].phase as Phase;
      }
      if (pc.concept) submitConcept = pc.concept;
      // Re-parse the <character> block from each prior LLM response so cards
      // persist on reload.
      proposedByExchange = {};
      for (const ex of exs) {
        const p = extractCharacterBlock(ex.llm_response);
        if (p) proposedByExchange[ex.id] = p;
      }
      return;
    }

    // Still in QA or reveal territory
    if (record.answered_count >= TARGET_SCENARIO_COUNT) {
      stage = 'reveal';
      skeleton = await revealSkeleton(pc.id);
      return;
    }

    // Resume unanswered scenario if one exists
    const [scenarios, answers] = await Promise.all([
      listCreationScenarios(pc.id),
      listCreationAnswers(pc.id),
    ]);
    const answered = new Set(answers.map(a => a.scenario_id));
    const unanswered = scenarios.find(s => !answered.has(s.id));
    if (unanswered) {
      stage = 'qa';
      try {
        const options = JSON.parse(unanswered.options_json);
        currentScenario = {
          scenario: unanswered,
          options,
          plot_seed_title: null,
        };
      } catch {
        currentScenario = null;
      }
      return;
    }

    // No scenarios yet → framing screen
    stage = 'framing';
  }

  onMount(async () => {
    try {
      const chars = await listCharacters();
      const draft = chars.find(c => c.status === 'draft');
      if (draft) {
        await hydrateFromCharacter(draft);
      }
    } catch (e) {
      error = String(e);
    }
    loaded = true;
  });

  // --- Intro → framing ---

  async function startCharacter() {
    if (!newPlayerName.trim() || creatingCharacter) return;
    creatingCharacter = true;
    error = '';
    try {
      const pc = await createCharacter(newPlayerName.trim());
      await hydrateFromCharacter(pc);
    } catch (e) {
      error = String(e);
      creatingCharacter = false;
    }
  }

  // --- Framing → first scenario ---

  async function beginSeedQa() {
    if (!character) return;
    stage = 'qa';
    await loadNextScenario();
  }

  async function loadNextScenario() {
    if (!character) return;
    scenarioLoading = true;
    error = '';
    currentScenario = null;
    try {
      currentScenario = await generateNextScenario(character.id);
    } catch (e) {
      error = String(e);
    }
    scenarioLoading = false;
  }

  // --- Scenario answer submission ---

  async function chooseOption(idx: number) {
    if (!currentScenario || answerLoading) return;
    answerLoading = true;
    error = '';
    try {
      record = await submitScenarioAnswer(currentScenario.scenario.id, {
        choice_index: idx,
        free_text: null,
      });
      await advanceAfterAnswer();
    } catch (e) {
      error = String(e);
    }
    answerLoading = false;
  }

  async function submitCustomAnswer() {
    if (!currentScenario || answerLoading || !customAnswer.trim()) return;
    answerLoading = true;
    error = '';
    try {
      record = await submitScenarioAnswer(currentScenario.scenario.id, {
        choice_index: null,
        free_text: customAnswer.trim(),
      });
      customAnswer = '';
      showCustom = false;
      await advanceAfterAnswer();
    } catch (e) {
      error = String(e);
    }
    answerLoading = false;
  }

  async function advanceAfterAnswer() {
    if (!character) return;
    if (record.answered_count >= TARGET_SCENARIO_COUNT) {
      stage = 'reveal';
      skeleton = await revealSkeleton(character.id);
      return;
    }
    await loadNextScenario();
  }

  // --- Reveal → conversation ---

  async function enterConversation() {
    if (!character) return;
    try {
      const [pc, worldCards] = await Promise.all([
        completeSeedQa(character.id),
        getPlayerWorldCards().catch(() => [] as WorldCard[]),
      ]);
      character = pc;
      worldRefCards = worldCards;
      stage = 'conversation';
    } catch (e) {
      error = String(e);
    }
  }

  // --- Conversation (existing behaviour) ---

  async function send(deepDive = false) {
    if (!character || !playerInput.trim() || exploring) return;
    exploring = true;
    error = '';
    const text = playerInput.trim();
    playerInput = '';
    try {
      const resp = await characterExplore(
        character.id,
        currentPhase,
        text,
        deepDive ? DEEP_DIVE_MODEL : undefined,
      );
      character = resp.character;
      const localId = crypto.randomUUID();
      exchanges = [...exchanges, {
        id: localId,
        character_id: character.id,
        phase: resp.phase,
        turn: resp.exchange_number,
        player_text: text,
        llm_response: resp.llm_text,
        model_used: deepDive ? DEEP_DIVE_MODEL : null,
        created_at: new Date().toISOString(),
      }];
      if (resp.proposed_character) {
        proposedByExchange = { ...proposedByExchange, [localId]: resp.proposed_character };
      }
      if (character.concept) submitConcept = character.concept;
    } catch (e) {
      error = String(e);
      playerInput = text;
    }
    exploring = false;
  }

  function movePhase(direction: 1 | -1) {
    const idx = PHASES.findIndex(p => p.key === currentPhase);
    const next = PHASES[idx + direction];
    if (next) currentPhase = next.key;
  }

  function openSubmitModal() {
    if (character?.concept && !submitTitle) submitTitle = character.concept;
    const finalEx = [...exchanges].reverse().find(e => e.phase === 'finalization');
    if (finalEx && !submitContent) submitContent = finalEx.llm_response.slice(0, 300);
    showSubmitModal = true;
  }

  async function runBackstorySynthesis() {
    if (!character || !submitTitle.trim() || synthesizing) return;
    synthesizing = true;
    submitError = '';
    try {
      const prose = await synthesizeBackstory(character.id, submitTitle.trim());
      submitContent = prose;
    } catch (e) {
      submitError = String(e);
    }
    synthesizing = false;
  }

  async function doSubmit() {
    if (!character || !submitTitle.trim() || !submitContent.trim()) return;
    submitting = true;
    submitError = '';
    try {
      await submitCharacter(
        character.id,
        submitTitle.trim(),
        submitContent.trim(),
        submitConcept.trim(),
      );
      // Persist the player's privacy choice BEFORE kicking off GM notes — the GM
      // view is gated on this flag.
      await setConversationShared(character.id, submitShareConversation).catch(() => {});
      // Compost the conversation into GM-relevant threads. Best-effort — if the
      // LLM call fails, the GM view falls back to empty notes.
      synthesizeGmNotes(character.id).catch(() => {});
      goto(`/worlds/${worldId}/campaigns/${campaignId}/player`);
    } catch (e) {
      submitError = String(e);
      submitting = false;
    }
  }

  function handleKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) send();
  }

  const phaseExchanges = $derived(exchanges.filter(ex => ex.phase === currentPhase));
  const allExchangesInPhase = $derived(exchanges.filter(ex => ex.phase === currentPhase).length);
  const currentPhaseInfo = $derived(PHASES.find(p => p.key === currentPhase)!);
  const isLastPhase = $derived(currentPhase === 'finalization');
</script>

<div class="create-shell">
  {#if !loaded}
    <p class="loading">Loading...</p>

  <!-- INTRO: no character yet -->
  {:else if stage === 'intro'}
    <div class="start-screen">
      <h1>Create Your Character</h1>
      <p>You'll find out who your character is by answering a handful of scenarios drawn from the GM's world. Then you and Kyma will deepen them together. Take your time.</p>
      <form class="intro-form" onsubmit={(e) => { e.preventDefault(); startCharacter(); }}>
        <label for="player-name">Your name (as the player)</label>
        <input
          id="player-name"
          type="text"
          bind:value={newPlayerName}
          placeholder="e.g. Marcos"
          autocomplete="off"
          disabled={creatingCharacter}
        />
        {#if error}<p class="error">{error}</p>{/if}
        <button
          type="submit"
          class="btn-primary"
          disabled={!newPlayerName.trim() || creatingCharacter}
        >
          {creatingCharacter ? 'Creating…' : 'Begin Character Creation'}
        </button>
      </form>
    </div>

  <!-- FRAMING: permission text before scenarios -->
  {:else if stage === 'framing'}
    <div class="start-screen framing">
      <h1>One thing before you start</h1>
      <p class="framing-text">
        You'll see scenarios with choices. Answer <strong>as yourself, or as someone you'd want to spend a campaign inhabiting</strong> — it's your call.
      </p>
      <p class="framing-text framing-rule">
        The only rule: choose what sounds <em>fun to play</em>.
      </p>
      <p class="framing-hint">Bigger, weirder, more dramatic answers are welcome. Nothing here is a personality test.</p>
      <button class="btn-primary" onclick={beginSeedQa}>I'm ready — show me the first scenario</button>
    </div>

  <!-- QA: scenario loop -->
  {:else if stage === 'qa'}
    <div class="qa-shell">
      <header class="qa-header">
        <span class="qa-count">Scenario {record.answered_count + 1} of {TARGET_SCENARIO_COUNT}</span>
        <div class="qa-progress"><div class="qa-progress-bar" style="width: {(record.answered_count / TARGET_SCENARIO_COUNT) * 100}%"></div></div>
      </header>

      {#if scenarioLoading || !currentScenario}
        <div class="qa-loading">
          <p class="ellipsis">Kyma is drawing a scene from the GM's world…</p>
          {#if error}<p class="error">{error}</p>{/if}
        </div>
      {:else}
        <article class="scenario">
          {#if currentScenario.plot_seed_title}
            <span class="scenario-seed-label">Rooted in: {currentScenario.plot_seed_title}</span>
          {/if}
          <p class="scenario-prompt">{currentScenario.scenario.prompt}</p>

          <div class="options">
            {#each currentScenario.options as opt, i (i)}
              <button
                class="option"
                disabled={answerLoading}
                onclick={() => chooseOption(i)}
              >
                <span class="option-index">{String.fromCharCode(65 + i)}</span>
                <span class="option-text">{opt.text}</span>
              </button>
            {/each}
          </div>

          {#if !showCustom}
            <button class="btn-ghost custom-toggle" onclick={() => { showCustom = true; }}>
              …or write your own response
            </button>
          {:else}
            <div class="custom-area">
              <textarea
                bind:value={customAnswer}
                placeholder="In your own words, what does your character do?"
                rows={3}
                disabled={answerLoading}
              ></textarea>
              <div class="custom-actions">
                <button class="btn-ghost" onclick={() => { showCustom = false; customAnswer = ''; }}>Cancel</button>
                <button
                  class="btn-primary"
                  disabled={!customAnswer.trim() || answerLoading}
                  onclick={submitCustomAnswer}
                >{answerLoading ? 'Reading…' : 'Submit'}</button>
              </div>
            </div>
          {/if}

          {#if error}<p class="error">{error}</p>{/if}
          {#if answerLoading && !scenarioLoading}<p class="answer-hint">Kyma is weighing your answer…</p>{/if}
        </article>
      {/if}
    </div>

  <!-- REVEAL: archetypal skeleton -->
  {:else if stage === 'reveal'}
    <div class="reveal-shell">
      <h1>Here's what's emerging.</h1>
      <p class="reveal-intro">From how you answered, your character leans into these patterns most strongly:</p>

      {#if skeleton}
        <div class="skeleton-list">
          {#each skeleton.dominant as p, i (p.id)}
            <div class="skeleton-item" style="animation-delay: {i * 200}ms">
              <h3>{p.name}</h3>
              <p class="skeleton-category">{p.category.replace('_', ' ')}</p>
              <p class="skeleton-desc">{p.description}</p>
            </div>
          {/each}
        </div>
      {/if}

      <p class="reveal-next">These aren't a cage — they're a starting shape. Now you and Kyma will talk the rest of the character into being.</p>
      <button class="btn-primary" onclick={enterConversation}>Enter the conversation</button>
      {#if error}<p class="error">{error}</p>{/if}
    </div>

  <!-- CONVERSATION: existing phase-based flow -->
  {:else if stage === 'conversation' && character}
    <div class="creation-layout">
      <nav class="phase-rail">
        {#each PHASES as ph}
          <button
            class="phase-btn"
            class:active={currentPhase === ph.key}
            class:has-exchanges={exchanges.some(e => e.phase === ph.key)}
            onclick={() => { currentPhase = ph.key; }}
          >
            {ph.label}
          </button>
        {/each}
        <div class="rail-spacer"></div>
        <button class="btn-submit-sm" onclick={openSubmitModal}>Submit for Review</button>
      </nav>

      <main class="conversation-area">
        <div class="phase-header">
          <h2>{currentPhaseInfo.label}</h2>
          <span class="phase-hint">{currentPhaseInfo.hint}</span>
        </div>

        <div class="exchanges">
          {#if skeleton && skeleton.dominant.length > 0}
            <div class="skeleton-inline">
              <span class="skeleton-inline-label">Your character leans toward</span>
              <span class="skeleton-inline-chips">
                {#each skeleton.dominant as p}
                  <span class="chip">{p.name}</span>
                {/each}
              </span>
            </div>
          {/if}

          {#each phaseExchanges as ex (ex.id)}
            <div class="exchange">
              <div class="player-bubble">
                <span class="bubble-label">You</span>
                <p>{ex.player_text}</p>
              </div>
              <div class="kyma-bubble">
                <span class="bubble-label">
                  Kyma{ex.model_used === DEEP_DIVE_MODEL ? ' · Deep Dive' : ''}
                </span>
                <LinkedMarkdown text={ex.llm_response} />
              </div>
              {#if proposedByExchange[ex.id]}
                {@const p = proposedByExchange[ex.id]}
                <div class="char-card-preview">
                  <div class="ccp-header">
                    <span class="ccp-label">Proposed Character Card</span>
                    {#if p.concept}<span class="ccp-concept">{p.concept}</span>{/if}
                  </div>
                  <h4>{p.title}</h4>
                  <p class="ccp-content">{p.content}</p>
                  {#if p.connects_to.length > 0}
                    <div class="ccp-edges">
                      {#each p.connects_to as edge}
                        <span class="ccp-edge">{edge.label ?? edge.edge_type} → {edge.target_title}</span>
                      {/each}
                    </div>
                  {/if}
                </div>
              {/if}
            </div>
          {/each}

          {#if exploring}
            <div class="kyma-bubble thinking">
              <span class="bubble-label">Kyma</span>
              <p class="ellipsis">···</p>
            </div>
          {/if}
        </div>

        <div class="input-area">
          {#if error}<p class="error">{error}</p>{/if}
          <textarea
            bind:value={playerInput}
            placeholder={allExchangesInPhase === 0
              ? `Tell Kyma: ${currentPhaseInfo.hint.toLowerCase()}`
              : 'Continue the conversation…'}
            rows={3}
            disabled={exploring}
            onkeydown={handleKey}
          ></textarea>
          <div class="input-actions">
            <div class="nav-buttons">
              {#if PHASES.findIndex(p => p.key === currentPhase) > 0}
                <button class="btn-ghost" onclick={() => movePhase(-1)}>← Back</button>
              {/if}
              {#if !isLastPhase}
                <button class="btn-ghost" onclick={() => movePhase(1)}>Move on →</button>
              {/if}
            </div>
            <div class="send-buttons">
              <button class="btn-deep-dive" disabled={!playerInput.trim() || exploring} onclick={() => send(true)} title="Deep Dive — uses a more capable model">Deep Dive</button>
              <button class="btn-send" disabled={!playerInput.trim() || exploring} onclick={() => send(false)}>Send</button>
            </div>
          </div>
        </div>
      </main>

      <aside class="character-sidebar">
        <h3>Your Character</h3>
        {#if character.concept}
          <div class="concept-block">
            <span class="concept-label">Concept</span>
            <p>{character.concept}</p>
          </div>
        {:else}
          <p class="sidebar-empty">Keep talking to Kyma — your character will take shape here.</p>
        {/if}
        {#if skeleton}
          <div class="concept-block">
            <span class="concept-label">Skeleton</span>
            <ul class="skeleton-chips-v">
              {#each skeleton.dominant as p}
                <li>{p.name}</li>
              {/each}
            </ul>
          </div>
        {/if}

        <!-- World reference drawer -->
        <div class="world-ref">
          <button
            type="button"
            class="world-ref-toggle"
            onclick={() => { showWorldRef = !showWorldRef; }}
          >
            <span>World Reference</span>
            <span class="chev">{showWorldRef ? '▾' : '▸'}</span>
          </button>
          {#if showWorldRef}
            {#if worldRefCards.length === 0}
              <p class="sidebar-empty">No public world cards yet.</p>
            {:else}
              <ul class="world-ref-list">
                {#each worldRefCards as wc (wc.id)}
                  <li class="world-ref-item">
                    <div class="wr-head">
                      <span class="wr-type">{wc.card_type}</span>
                      <span class="wr-title">{wc.title}</span>
                    </div>
                    {#if wc.content}<p class="wr-content">{wc.content}</p>{/if}
                    {#if wc.learned_visible && wc.content_learned}
                      <p class="wr-learned">{wc.content_learned}</p>
                    {/if}
                  </li>
                {/each}
              </ul>
            {/if}
          {/if}
        </div>

        <div class="sidebar-meta">
          <span>{exchanges.length} exchange{exchanges.length === 1 ? '' : 's'}</span>
          <span>{PHASES.filter(p => exchanges.some(e => e.phase === p.key)).length} / {PHASES.length} phases explored</span>
        </div>
      </aside>
    </div>
  {/if}
</div>

<!-- Submit modal -->
{#if showSubmitModal}
  <div
    class="modal-overlay"
    role="presentation"
    onclick={() => { showSubmitModal = false; }}
    onkeydown={(e) => { if (e.key === 'Escape') showSubmitModal = false; }}
  >
    <div class="modal" role="dialog" aria-modal="true" tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={(e) => e.stopPropagation()}>
      <h2>Submit Character for GM Review</h2>
      <p class="modal-note">The GM will review and approve before you're ready to play.</p>

      <label>
        Character Name / Title
        <input type="text" bind:value={submitTitle} placeholder="e.g. Marin, the Forgotten Paladin" />
      </label>

      <label>
        What's publicly known about this person?
        <textarea bind:value={submitContent} rows={8} placeholder="A brief description visible to others at the table…"></textarea>
      </label>

      <button
        type="button"
        class="btn-ghost synth-btn"
        disabled={!submitTitle.trim() || synthesizing}
        onclick={runBackstorySynthesis}
        title={submitTitle.trim() ? 'Weave your answers and conversation into a backstory' : 'Enter a title first'}
      >
        {synthesizing ? 'Synthesizing from your answers…' : submitContent.trim()
          ? 'Re-synthesize backstory'
          : '✨ Synthesize backstory from your answers'}
      </button>

      <div class="share-toggle">
        <label class="checkbox-label">
          <input type="checkbox" bind:checked={submitShareConversation} />
          <span>Share my full creation conversation with the GM</span>
        </label>
        <p class="share-hint">
          By default, your conversation stays private — the GM only sees composted notes (player wishes, hooks) plus the backstory above.
          Share the full transcript only if you want them to read it verbatim.
        </p>
      </div>

      <label>
        Concept (one phrase)
        <input type="text" bind:value={submitConcept} placeholder="e.g. disgraced soldier seeking redemption" />
      </label>

      {#if submitError}<p class="error">{submitError}</p>{/if}

      <div class="modal-actions">
        <button class="btn-ghost" onclick={() => { showSubmitModal = false; }}>Cancel</button>
        <button
          class="btn-primary"
          disabled={!submitTitle.trim() || !submitContent.trim() || submitting}
          onclick={doSubmit}
        >{submitting ? 'Submitting…' : 'Submit to GM'}</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .create-shell { min-height: calc(100vh - 60px); }

  .loading, .error { padding: 2rem; color: #8b8680; text-align: center; }
  .error { color: #e85050; }

  /* Start / framing / reveal shared shell */
  .start-screen, .reveal-shell {
    max-width: 560px;
    margin: 4rem auto;
    padding: 0 1.5rem;
    text-align: center;
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
    align-items: center;
  }
  .start-screen h1, .reveal-shell h1 {
    font-size: 1.6rem; color: #f0ece4; margin: 0;
  }
  .start-screen p { color: #8b8680; line-height: 1.6; }

  .intro-form {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    width: 100%;
    max-width: 340px;
    align-items: stretch;
  }
  .intro-form label {
    font-size: 0.75rem;
    letter-spacing: 0.05em;
    text-transform: uppercase;
    color: #6b6560;
    text-align: left;
  }
  .intro-form input[type="text"] {
    background: #161616;
    border: 1px solid #2a2a2a;
    border-radius: 6px;
    color: #e0dcd6;
    font-size: 0.95rem;
    padding: 0.6rem 0.8rem;
    font-family: inherit;
  }
  .intro-form input[type="text"]:focus { outline: none; border-color: #4a3f35; }
  .intro-form input[type="text"]:disabled { opacity: 0.6; }

  .framing .framing-text {
    color: #d0ccc5;
    font-size: 1rem;
    line-height: 1.7;
  }
  .framing-text strong { color: #e8e0d0; }
  .framing-rule em { color: #c9a55a; font-style: normal; }
  .framing-hint {
    color: #6b6560;
    font-size: 0.85rem;
    font-style: italic;
    max-width: 420px;
  }

  /* QA */
  .qa-shell {
    max-width: 640px;
    margin: 3rem auto;
    padding: 0 1.5rem;
  }
  .qa-header {
    display: flex;
    align-items: center;
    gap: 1rem;
    margin-bottom: 2rem;
  }
  .qa-count {
    font-size: 0.75rem;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: #6b6560;
    white-space: nowrap;
  }
  .qa-progress {
    flex: 1;
    height: 3px;
    background: #2a2a2a;
    border-radius: 2px;
    overflow: hidden;
  }
  .qa-progress-bar {
    height: 100%;
    background: linear-gradient(90deg, #4a7c4a, #c9a55a);
    transition: width 0.4s ease-out;
  }
  .qa-loading {
    text-align: center;
    padding: 3rem 1rem;
  }
  .qa-loading .ellipsis {
    color: #6b6560;
    font-style: italic;
    animation: pulse 1.4s ease-in-out infinite;
  }

  .scenario {
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
  }
  .scenario-seed-label {
    font-size: 0.7rem;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: #c9a55a;
    align-self: flex-start;
    padding: 0.2rem 0.5rem;
    background: #2a2418;
    border: 1px solid #4a3f35;
    border-radius: 3px;
  }
  .scenario-prompt {
    font-size: 1.05rem;
    line-height: 1.65;
    color: #e8e0d0;
    margin: 0;
  }

  .options {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }
  .option {
    display: flex;
    align-items: flex-start;
    gap: 0.75rem;
    text-align: left;
    padding: 0.85rem 1rem;
    background: #1a1a1a;
    border: 1px solid #2a2a2a;
    border-radius: 6px;
    color: #d0ccc5;
    font-size: 0.95rem;
    line-height: 1.55;
    cursor: pointer;
    transition: background 0.15s, border-color 0.15s, transform 0.05s;
    font-family: inherit;
  }
  .option:hover:not(:disabled) { background: #1f1f1f; border-color: #3a3530; transform: translateX(2px); }
  .option:disabled { opacity: 0.4; cursor: default; }
  .option-index {
    font-weight: 600;
    color: #c9a55a;
    font-size: 0.9rem;
    line-height: 1.55;
    flex-shrink: 0;
    width: 1.1rem;
  }
  .option-text { flex: 1; }

  .custom-toggle {
    align-self: center;
    margin-top: 0.5rem;
    font-style: italic;
  }
  .custom-area {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    margin-top: 0.5rem;
  }
  .custom-area textarea {
    width: 100%;
    background: #161616;
    border: 1px solid #2a2a2a;
    border-radius: 6px;
    color: #e0dcd6;
    font-size: 0.9rem;
    padding: 0.6rem 0.8rem;
    resize: vertical;
    line-height: 1.5;
    box-sizing: border-box;
  }
  .custom-area textarea:focus { outline: none; border-color: #3a3a3a; }
  .custom-actions { display: flex; justify-content: flex-end; gap: 0.5rem; }

  .answer-hint {
    text-align: center;
    font-style: italic;
    color: #6b6560;
    font-size: 0.85rem;
  }

  /* Reveal */
  .reveal-shell { max-width: 640px; }
  .reveal-intro, .reveal-next {
    color: #8b8680;
    line-height: 1.6;
  }
  .reveal-next {
    font-style: italic;
    margin-top: 0.5rem;
  }
  .skeleton-list {
    display: flex;
    flex-direction: column;
    gap: 1rem;
    width: 100%;
    margin: 1rem 0;
  }
  .skeleton-item {
    text-align: left;
    padding: 1rem 1.25rem;
    background: #1a1a1a;
    border: 1px solid #2a2a2a;
    border-left: 3px solid #c9a55a;
    border-radius: 4px;
    opacity: 0;
    animation: fade-in 0.5s ease-out forwards;
  }
  .skeleton-item h3 {
    margin: 0 0 0.2rem;
    color: #f0ece4;
    font-size: 1.05rem;
  }
  .skeleton-category {
    margin: 0 0 0.4rem;
    font-size: 0.7rem;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: #6b6560;
  }
  .skeleton-desc {
    margin: 0;
    color: #c0bcb5;
    font-size: 0.9rem;
    line-height: 1.55;
  }

  @keyframes fade-in {
    from { opacity: 0; transform: translateY(6px); }
    to { opacity: 1; transform: translateY(0); }
  }

  /* Skeleton inline (in conversation stage) */
  .skeleton-inline {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    padding: 0.75rem 1rem;
    background: #1a1a1f;
    border: 1px dashed #2a2a35;
    border-radius: 6px;
    margin-bottom: 0.5rem;
  }
  .skeleton-inline-label {
    font-size: 0.7rem;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: #6b6560;
  }
  .skeleton-inline-chips { display: flex; flex-wrap: wrap; gap: 0.4rem; }
  .chip {
    font-size: 0.8rem;
    color: #c9a55a;
    background: #2a2418;
    border: 1px solid #4a3f35;
    border-radius: 3px;
    padding: 0.15rem 0.5rem;
  }

  /* Creation layout (conversation stage) */
  .creation-layout {
    display: grid;
    grid-template-columns: 140px 1fr 200px;
    grid-template-rows: 1fr;
    height: calc(100vh - 60px);
    gap: 0;
  }

  .phase-rail {
    border-right: 1px solid #2a2a2a;
    display: flex;
    flex-direction: column;
    padding: 1rem 0;
    gap: 0.25rem;
  }
  .phase-btn {
    text-align: left; padding: 0.5rem 1rem; background: none; border: none;
    color: #8b8680; cursor: pointer; font-size: 0.85rem;
    border-radius: 0; border-left: 2px solid transparent;
    transition: color 0.15s, border-color 0.15s;
  }
  .phase-btn:hover { color: #c9a55a; }
  .phase-btn.active { color: #c9a55a; border-left-color: #c9a55a; }
  .phase-btn.has-exchanges::after { content: ' ·'; color: #4a7c4a; }
  .rail-spacer { flex: 1; }
  .btn-submit-sm {
    margin: 0.5rem; padding: 0.4rem 0.75rem;
    background: #252e18; border: 1px solid #4a7c4a;
    color: #8ba55a; border-radius: 4px; font-size: 0.75rem;
    cursor: pointer; transition: background 0.15s;
  }
  .btn-submit-sm:hover { background: #2e3a1e; }

  .conversation-area { display: flex; flex-direction: column; overflow: hidden; }
  .phase-header {
    padding: 1rem 1.5rem 0.75rem; border-bottom: 1px solid #2a2a2a;
    display: flex; align-items: baseline; gap: 1rem;
  }
  .phase-header h2 { font-size: 1rem; font-weight: 600; color: #f0ece4; margin: 0; }
  .phase-hint { font-size: 0.8rem; color: #8b8680; font-style: italic; }

  .exchanges {
    flex: 1; overflow-y: auto;
    padding: 1.5rem; display: flex; flex-direction: column; gap: 1.5rem;
  }
  .exchange { display: flex; flex-direction: column; gap: 0.75rem; }
  .player-bubble, .kyma-bubble { display: flex; flex-direction: column; gap: 0.3rem; }
  .bubble-label {
    font-size: 0.7rem; text-transform: uppercase; letter-spacing: 0.08em;
    color: #4a4a4a;
  }
  .player-bubble {
    align-self: flex-end; max-width: 70%;
    background: #1e2a1e; border: 1px solid #2a3a2a;
    border-radius: 8px; padding: 0.75rem;
  }
  .player-bubble .bubble-label { color: #4a7c4a; }
  .player-bubble p { margin: 0; color: #c4c0ba; font-size: 0.9rem; }
  .kyma-bubble {
    align-self: flex-start; max-width: 80%;
    background: #1a1a1f; border: 1px solid #2a2a35;
    border-radius: 8px; padding: 0.75rem;
  }
  .kyma-bubble .bubble-label { color: #7a6a9a; }
  .kyma-bubble :global(p) { margin: 0 0 0.5rem; color: #c4c0ba; font-size: 0.9rem; line-height: 1.6; }
  .kyma-bubble :global(p:last-child) { margin-bottom: 0; }
  .kyma-bubble :global(strong) { color: #e8e0d0; }
  .kyma-bubble.thinking .ellipsis {
    color: #4a4a4a; font-size: 1.2rem; animation: pulse 1.2s ease-in-out infinite;
  }
  @keyframes pulse { 0%, 100% { opacity: 0.3; } 50% { opacity: 1; } }

  /* Inline proposed character card preview */
  .char-card-preview {
    align-self: stretch;
    max-width: 85%;
    margin-top: 0.25rem;
    padding: 0.85rem 1rem;
    background: #1a1815;
    border: 1px solid #4a3f35;
    border-left: 3px solid #c9a55a;
    border-radius: 6px;
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }
  .ccp-header {
    display: flex; align-items: baseline; gap: 0.5rem; flex-wrap: wrap;
  }
  .ccp-label {
    font-size: 0.65rem; letter-spacing: 0.08em; text-transform: uppercase;
    color: #c9a55a;
  }
  .ccp-concept {
    font-size: 0.75rem; font-style: italic; color: #8b8680;
  }
  .char-card-preview h4 {
    margin: 0; font-size: 1rem; color: #f0ece4; font-weight: 500;
  }
  .ccp-content {
    margin: 0; color: #d0ccc5; font-size: 0.9rem; line-height: 1.55;
  }
  .ccp-edges {
    display: flex; flex-wrap: wrap; gap: 0.3rem; margin-top: 0.2rem;
  }
  .ccp-edge {
    font-size: 0.7rem; padding: 0.1rem 0.4rem;
    background: #2a2418; border: 1px solid #4a3f35; border-radius: 3px;
    color: #a09a90;
  }

  .input-area {
    border-top: 1px solid #2a2a2a;
    padding: 1rem 1.5rem;
    display: flex; flex-direction: column; gap: 0.5rem;
  }
  textarea {
    width: 100%; background: #161616; border: 1px solid #2a2a2a;
    border-radius: 6px; color: #e0dcd6; font-size: 0.9rem;
    padding: 0.6rem 0.8rem; resize: none; line-height: 1.5;
    box-sizing: border-box;
  }
  textarea:focus { outline: none; border-color: #3a3a3a; }

  .input-actions {
    display: flex; justify-content: space-between; align-items: center; gap: 0.5rem;
  }
  .nav-buttons, .send-buttons { display: flex; gap: 0.5rem; }

  .btn-ghost {
    padding: 0.4rem 0.8rem; background: none; border: 1px solid #2a2a2a;
    color: #8b8680; border-radius: 4px; cursor: pointer; font-size: 0.8rem;
    transition: color 0.15s, border-color 0.15s;
  }
  .btn-ghost:hover { color: #c9a55a; border-color: #3a3530; }

  .btn-deep-dive {
    padding: 0.4rem 0.8rem; background: #1a1525;
    border: 1px solid #3a2a5a; color: #8a7aaa;
    border-radius: 4px; cursor: pointer; font-size: 0.8rem;
    transition: background 0.15s;
  }
  .btn-deep-dive:hover:not(:disabled) { background: #211a30; }
  .btn-deep-dive:disabled { opacity: 0.4; cursor: default; }

  .btn-send {
    padding: 0.4rem 1rem; background: #2a3a20;
    border: 1px solid #4a7c4a; color: #8ba55a;
    border-radius: 4px; cursor: pointer; font-size: 0.85rem;
    font-weight: 500; transition: background 0.15s;
  }
  .btn-send:hover:not(:disabled) { background: #334a26; }
  .btn-send:disabled { opacity: 0.4; cursor: default; }

  .character-sidebar {
    border-left: 1px solid #2a2a2a; padding: 1.25rem;
    display: flex; flex-direction: column; gap: 1rem;
  }
  .character-sidebar h3 {
    font-size: 0.8rem; text-transform: uppercase; letter-spacing: 0.08em;
    color: #4a4a4a; margin: 0;
  }
  .concept-block { display: flex; flex-direction: column; gap: 0.25rem; }
  .concept-label {
    font-size: 0.7rem; text-transform: uppercase; letter-spacing: 0.06em;
    color: #4a4a4a;
  }
  .concept-block p {
    margin: 0; color: #c9a55a; font-size: 0.85rem; font-style: italic;
  }
  .skeleton-chips-v {
    list-style: none; padding: 0; margin: 0;
    display: flex; flex-direction: column; gap: 0.2rem;
  }
  .skeleton-chips-v li {
    font-size: 0.8rem; color: #c9a55a;
  }

  /* World reference drawer */
  .world-ref {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    border-top: 1px solid #2a2a2a;
    padding-top: 0.75rem;
  }
  .world-ref-toggle {
    display: flex; justify-content: space-between; align-items: center;
    background: none; border: none; padding: 0;
    font-size: 0.75rem; letter-spacing: 0.08em; text-transform: uppercase;
    color: #4a4a4a; cursor: pointer; font-family: inherit;
  }
  .world-ref-toggle:hover { color: #c9a55a; }
  .chev { font-size: 0.7rem; }
  .world-ref-list {
    list-style: none; padding: 0; margin: 0;
    display: flex; flex-direction: column; gap: 0.55rem;
    max-height: 260px; overflow-y: auto;
  }
  .world-ref-item {
    font-size: 0.75rem; line-height: 1.4;
    padding: 0.4rem 0.5rem; background: #161616;
    border: 1px solid #252525; border-radius: 4px;
  }
  .wr-head {
    display: flex; gap: 0.4rem; align-items: baseline; margin-bottom: 0.2rem;
  }
  .wr-type {
    font-size: 0.6rem; letter-spacing: 0.05em; text-transform: uppercase;
    color: #6b6560;
  }
  .wr-title { color: #d0ccc5; font-weight: 500; }
  .wr-content { margin: 0; color: #8b8680; font-size: 0.75rem; }
  .wr-learned {
    margin: 0.2rem 0 0; color: #8ba55a; font-size: 0.75rem; font-style: italic;
  }
  .sidebar-empty {
    color: #4a4a4a; font-size: 0.8rem; font-style: italic;
    line-height: 1.5; margin: 0;
  }
  .sidebar-meta {
    margin-top: auto; display: flex; flex-direction: column; gap: 0.2rem;
    font-size: 0.75rem; color: #3a3a3a;
  }

  /* Submit modal */
  .modal-overlay {
    position: fixed; inset: 0; background: rgba(0, 0, 0, 0.7);
    display: flex; align-items: center; justify-content: center;
    z-index: 100;
  }
  .modal {
    background: #1a1a1a; border: 1px solid #2a2a2a;
    border-radius: 8px; padding: 2rem; width: 480px; max-width: 90vw;
    display: flex; flex-direction: column; gap: 1rem;
  }
  .modal h2 { font-size: 1.1rem; color: #f0ece4; margin: 0; }
  .modal-note { color: #8b8680; font-size: 0.85rem; margin: 0; }
  label {
    display: flex; flex-direction: column; gap: 0.4rem;
    font-size: 0.8rem; color: #8b8680;
  }
  label input, label textarea {
    background: #111; border: 1px solid #2a2a2a; border-radius: 4px;
    color: #e0dcd6; padding: 0.5rem 0.7rem; font-size: 0.9rem; resize: vertical;
  }
  label input:focus, label textarea:focus { outline: none; border-color: #3a3a3a; }
  .modal-actions {
    display: flex; justify-content: flex-end; gap: 0.75rem; margin-top: 0.5rem;
  }
  .btn-primary {
    padding: 0.5rem 1.25rem; background: #2a3a20;
    border: 1px solid #4a7c4a; color: #8ba55a;
    border-radius: 4px; cursor: pointer; font-size: 0.9rem;
    font-weight: 500; transition: background 0.15s;
  }
  .btn-primary:hover:not(:disabled) { background: #334a26; }
  .btn-primary:disabled { opacity: 0.4; cursor: default; }

  .synth-btn {
    align-self: stretch;
    padding: 0.55rem;
    font-size: 0.85rem;
    color: #c9a55a;
    border-color: #4a3f35;
  }
  .synth-btn:hover:not(:disabled) { color: #d4b470; background: #2a2418; border-color: #5a4a2a; }

  .share-toggle {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    padding: 0.65rem 0.75rem;
    background: #161616;
    border: 1px solid #2a2a2a;
    border-radius: 5px;
  }
  .checkbox-label {
    display: flex; align-items: center; gap: 0.5rem;
    font-size: 0.85rem; color: #d0ccc5;
    text-transform: none; letter-spacing: normal; cursor: pointer;
  }
  .checkbox-label input { cursor: pointer; }
  .share-hint {
    margin: 0; color: #6b6560; font-size: 0.75rem; line-height: 1.5; font-style: italic;
  }
</style>
