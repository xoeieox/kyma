<script lang="ts">
  // Backstage (handoff §6): the room behind the stage, where the player sets up
  // what comes next with Kyma. Going there pauses the scene. Facts set here are
  // not in play yet: the model hears them only through the people who know them,
  // until the story reveals them. Nothing said here enters the log. The page
  // slides the stage off to show this, and reads the session again on the way back.
  import { draft as keep } from '$lib/kyma/drafts';
  import { onMount, tick } from 'svelte';
  import type { SessionView } from '$lib/kyma/chat';
  import { message } from '$lib/kyma/chat';
  import Recorder from '$lib/kyma/components/Recorder.svelte';
  import { sceneBeats, type BeatNow } from '$lib/kyma/stage';
  import {
    backstageBring,
    backstageGet,
    backstageResolve,
    backstageSend,
    backstageUnset,
    backstageWithdraw,
    cardOf,
    KIND_TAG,
    type BackstageTurn,
    type BackstageView,
    type CardKind,
    type CardRef,
    type Proposal,
    type SetFact,
    type StagedEntrance
  } from '$lib/kyma/backstage';

  interface Props {
    session: SessionView;
    /** The room's look: a data-bs layer from tokens.css. */
    theme: 'worklight' | 'wings' | 'blackout' | 'plum';
    recording: 'ask' | 'keep' | 'quiet' | 'sandbox';
    /** Designer view: the scene's beats still waiting show under Coming up. */
    designer?: boolean;
    onback: () => void;
    /** A line named in the Canon tab: back to the stage, at that line. */
    onjump: (messageId: string) => void;
  }

  let { session, theme, recording, designer = false, onback, onjump }: Props = $props();

  let view = $state<BackstageView | null>(null);
  let beats = $state<BeatNow[]>([]);
  let error = $state('');
  let tab = $state<'material' | 'canon'>('material');
  let filter = $state('');
  let draft = $state('');
  /** The player's line, shown while Kyma answers it. */
  let sending = $state<string | null>(null);
  /** The turn being settled, so its buttons wait. */
  let acting = $state<string | null>(null);
  /** Who knows, per fact, for each proposal the player is picking (a turn id). */
  let picks = $state<Record<string, string[][]>>({});
  /** A proposal the player has edited (a turn id), kept until it is settled. */
  let edits = $state<Record<string, Proposal>>({});
  /** The proposal being edited inline. */
  let editing = $state<string | null>(null);

  let input = $state<HTMLTextAreaElement>();
  let thread = $state<HTMLDivElement>();
  let loadSeq = 0;

  onMount(() => input?.focus({ preventScroll: true }));

  async function load(sid: string) {
    const mine = ++loadSeq;
    try {
      const v = await backstageGet(sid);
      if (mine === loadSeq) {
        view = v;
        error = '';
      }
    } catch (e) {
      if (mine === loadSeq) error = message(e);
    }
  }

  // Read the room again when the session is read again (on the way back in).
  $effect(() => {
    load(session.id);
  });

  // Only the designer sees the scene's beats here.
  $effect(() => {
    const sid = session.id;
    if (!designer) {
      beats = [];
      return;
    }
    sceneBeats(sid)
      .then((list) => (beats = list.filter((b) => b.state === 'waiting')))
      .catch(() => {});
  });

  // ── derived ──────────────────────────────────────────────────────────

  const turns = $derived(view?.turns ?? []);
  const setFacts = $derived<SetFact[]>(view?.set ?? []);
  const staged = $derived<StagedEntrance[]>(view?.staged ?? []);
  const brought = $derived(turns.map(cardOf).filter((c): c is CardRef => c !== null));
  const pendingCount = $derived(turns.filter((t) => t.role === 'kyma' && t.state === 'pending').length);

  const q = $derived(filter.trim().toLowerCase());
  const hit = (name: string) => !q || name.toLowerCase().includes(q);
  const castRows = $derived((view?.cast ?? []).filter((c) => hit(c.name)));
  const propRows = $derived((view?.props ?? []).filter((p) => hit(p.name)));
  const settingRows = $derived((view?.settings ?? []).filter((s) => hit(s.name)));
  const sceneRows = $derived((view?.scenes ?? []).filter((s) => hit(s.name)));
  const journalRows = $derived((view?.journals ?? []).filter((j) => hit(j.name)));
  const nothingFound = $derived(
    !!q && !castRows.length && !propRows.length && !settingRows.length && !sceneRows.length && !journalRows.length
  );

  const hint = $derived(
    sending !== null || acting !== null
      ? 'Kyma is working it in…'
      : pendingCount > 0
        ? 'Pick who knows, then accept.'
        : draft.trim()
          ? 'Press ↵ to send.'
          : turns.length <= 1
            ? 'Bring someone in from the right, or drop anything there into the chat.'
            : "Head back to the stage when you're ready."
  );

  /** A proposal as the player sees it: their edits over Kyma's. */
  function shown(t: BackstageTurn): Proposal | null {
    return edits[t.id] ?? t.proposal;
  }

  /** Who knows, per fact: the player's picks, or Kyma's. */
  function picksOf(t: BackstageTurn): string[][] {
    if (picks[t.id]) return picks[t.id];
    return (t.proposal?.facts ?? []).map((f) => [...f.knows]);
  }

  function nameOf(id: string): string {
    if (id === 'pc') return `${session.user_name} (you)`;
    return (
      view?.cast.find((c) => c.id === id)?.name ??
      brought.find((c) => c.id === id)?.name ??
      setFacts.flatMap((f) => f.knows).find((k) => k.id === id)?.name ??
      id
    );
  }

  /** The people who can know a fact: the cast, anyone brought in, the entrance, and the player last. */
  function candidates(t: BackstageTurn): { id: string; name: string }[] {
    const p = shown(t);
    const ids = [
      ...(view?.cast ?? []).filter((c) => c.where !== 'library').map((c) => c.id),
      ...brought.map((c) => c.id),
      ...(p?.entrance ? [p.entrance.character_id] : []),
      ...(p?.facts.flatMap((f) => f.knows) ?? [])
    ];
    const others = [...new Set(ids)].filter((id) => id !== 'pc');
    return [...others.map((id) => ({ id, name: nameOf(id) })), { id: 'pc', name: nameOf('pc') }];
  }

  function itemCount(p: Proposal): number {
    return p.facts.length + (p.entrance ? 1 : 0);
  }
  function acceptLabel(p: Proposal): string {
    const n = itemCount(p);
    return n <= 1 ? 'Accept' : n === 2 ? 'Accept both' : 'Accept all';
  }

  // ── actions ──────────────────────────────────────────────────────────

  function scrollEnd() {
    if (thread) thread.scrollTop = thread.scrollHeight;
  }
  $effect(() => {
    void turns.length;
    void sending;
    tick().then(scrollEnd);
  });

  async function send() {
    const text = draft.trim();
    if (!text || sending !== null) return;
    draft = '';
    sending = text;
    error = '';
    try {
      view = await backstageSend(session.id, text);
    } catch (e) {
      error = message(e);
      draft = text;
    } finally {
      sending = null;
    }
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      send();
    }
  }

  /** Material is dropped into the chat: a person, an item, a setting, a scene or a journal. */
  async function bring(kind: CardKind, id: string) {
    error = '';
    try {
      view = await backstageBring(session.id, kind, id);
    } catch (e) {
      error = message(e);
    }
  }

  /** A word from the conversation goes into the composer. */
  function useWord(w: string) {
    draft = draft ? `${draft} ${w}` : w;
    input?.focus();
  }

  function toggleKnows(t: BackstageTurn, i: number, id: string) {
    const cur = picksOf(t).map((k) => [...k]);
    cur[i] = cur[i].includes(id) ? cur[i].filter((x) => x !== id) : [...cur[i], id];
    picks[t.id] = cur;
  }

  function startEdit(t: BackstageTurn) {
    if (!t.proposal) return;
    if (!edits[t.id]) edits[t.id] = JSON.parse(JSON.stringify(t.proposal)) as Proposal;
    editing = t.id;
  }

  function setFactText(tid: string, i: number, text: string) {
    const p = edits[tid];
    if (p) edits[tid] = { ...p, facts: p.facts.map((f, j) => (j === i ? { ...f, text } : f)) };
  }

  function setCue(tid: string, cue: string) {
    const p = edits[tid];
    if (p?.entrance) edits[tid] = { ...p, entrance: { ...p.entrance, cue } };
  }

  /** Accept sends who knows, per fact, and any edits. Set aside sends neither. */
  async function resolve(t: BackstageTurn, accept: boolean) {
    if (acting !== null) return;
    acting = t.id;
    error = '';
    try {
      view = await backstageResolve(
        session.id,
        t.id,
        accept,
        accept ? picksOf(t) : null,
        accept ? (edits[t.id] ?? null) : null
      );
      if (editing === t.id) editing = null;
      delete edits[t.id];
      delete picks[t.id];
    } catch (e) {
      error = message(e);
    } finally {
      acting = null;
    }
  }

  async function unset(f: SetFact) {
    error = '';
    try {
      view = await backstageUnset(session.id, f.id);
    } catch (e) {
      error = message(e);
    }
  }

  async function withdraw(e: StagedEntrance) {
    error = '';
    try {
      view = await backstageWithdraw(session.id, e.id);
    } catch (err) {
      error = message(err);
    }
  }
</script>

<div class="bs" data-bs={theme}>
  <header class="bs-bar">
    <span class="wm">kyma</span>
    <span class="bs-title">Backstage</span>
    {#if view?.paused_at}
      <span class="bar-sep" aria-hidden="true"></span>
      <span class="paused">
        <span class="paused-k">PAUSED AT</span>
        <b>{view.paused_at.name}</b>
        <i>“{view.paused_at.line}”</i>
      </span>
    {:else}
      <span class="spacer"></span>
    {/if}
    <button aria-label="Back to the stage" type="button" class="back" onclick={onback}>← Back to the stage</button>
  </header>

  <div class="bs-body">
    <!-- Left: what is coming up for this scene, and what is set this session. -->
    <aside class="left" aria-label="Coming up and set">
      <span class="label">COMING UP · THIS SCENE</span>
      {#each staged as e (e.id)}
        <div class="card">
          <span><b>{e.name}</b>{e.what ? `, ${e.what}` : ''}</span>
          <span class="sub">cue · {e.cue}</span>
          <div class="card-acts">
            <button aria-label="Withdraw {e.name}" type="button" class="text-btn" disabled={acting !== null} onclick={() => withdraw(e)}>Withdraw</button>
          </div>
        </div>
      {/each}
      {#each beats as b (b.key)}
        <div class="card">
          <span><b>{b.name}</b></span>
          <span class="sub">cue · {b.cue}</span>
        </div>
      {/each}
      {#if staged.length === 0 && beats.length === 0}
        <span class="sub">Nothing is waiting for its cue.</span>
      {/if}

      <span class="label set-label">SET THIS SESSION · {setFacts.length}</span>
      {#if setFacts.length === 0}
        <p class="sub note">What you accept here is listed here, so you can see what's set before you go back.</p>
      {/if}
      {#each setFacts as f (f.id)}
        <div class="set">
          <div class="set-top">
            <span class="set-text">{f.text}</span>
            <button type="button" class="x" aria-label="Unset: {f.text}" onclick={() => unset(f)}>×</button>
          </div>
          <span class="sub"
            ><span class="not-yet">not in play yet</span> · knows: {f.knows.length ? f.knows.map((k) => k.name).join(', ') : 'nobody yet'}</span
          >
        </div>
      {/each}
    </aside>

    <!-- Centre: Kyma's conversation, and the composer. -->
    <main class="centre">
      <div class="thread" bind:this={thread}>
        <div class="turns">
          {#if error}<p class="err" role="alert">{error}</p>{/if}
          {#if view === null && !error}<p class="sub">Reading the backstage…</p>{/if}

          {#each turns as t, ti (t.id)}
            {@const p = shown(t)}
            {#if t.role === 'kyma'}
              <div class="kyma">
                <span class="diamond" aria-hidden="true"></span>
                <div class="kyma-body">
                  <span class="label kyma-label">KYMA</span>
                  <span class="say">{t.content}</span>
                  {#if p}
                    <div class="prop" class:settled={t.state !== 'pending'}>
                      {#if t.state === 'pending'}
                        <span class="label prop-head">◇ PROPOSED · <span class="not-yet">NOT IN PLAY YET</span></span>
                      {:else if t.state === 'accepted'}
                        <span class="label prop-head">✓ SET · <span class="not-yet">NOT IN PLAY YET</span></span>
                      {:else}
                        <span class="label prop-head">SET ASIDE</span>
                      {/if}

                      {#each p.facts as f, i (i)}
                        <div class="fact">
                          <div class="fact-row">
                            <span class="tag">{KIND_TAG[f.kind]}</span>
                            {#if editing === t.id && t.state === 'pending'}
                              <input
                                class="edit-text"
                                value={f.text}
                                aria-label="Fact {i + 1}"
                                oninput={(e) => setFactText(t.id, i, e.currentTarget.value)}
                              />
                            {:else}
                              <span class="fact-text">{f.text}</span>
                            {/if}
                          </div>
                          {#if t.state === 'pending'}
                            <div class="knows">
                              <span class="ksub">Who knows</span>
                              {#each candidates(t) as c (c.id)}
                                {@const on = picksOf(t)[i]?.includes(c.id) ?? false}
                                <button aria-label="{c.name} knows fact {i + 1} of proposal {ti + 1}"
                                  type="button"
                                  class="chip"
                                  class:on
                                  aria-pressed={on}
                                  onclick={() => toggleKnows(t, i, c.id)}
                                >
                                  <span class="ring" aria-hidden="true"></span>{c.name}{#if on}<span class="mark" aria-hidden="true">✓</span>{/if}
                                </button>
                              {/each}
                            </div>
                          {/if}
                        </div>
                      {/each}

                      {#if p.entrance}
                        <div class="ent">
                          <span class="ent-line">On deck: <b>{nameOf(p.entrance.character_id)}</b>{p.entrance.what ? `, ${p.entrance.what}` : ''}</span>
                          {#if editing === t.id && t.state === 'pending'}
                            <label class="cue-edit">
                              <span class="ksub">cue ·</span>
                              <input
                                class="edit-text"
                                value={p.entrance.cue}
                                aria-label="Cue of proposal {ti + 1}"
                                oninput={(e) => setCue(t.id, e.currentTarget.value)}
                              />
                            </label>
                          {:else}
                            <span class="ksub">cue · {p.entrance.cue}</span>
                          {/if}
                        </div>
                      {/if}

                      {#if t.state === 'pending'}
                        <span class="foot">The model hears these only through the people who know them.</span>
                        <div class="acts">
                          <button aria-label="Accept proposal {ti + 1}" type="button" class="act-primary" disabled={acting !== null} onclick={() => resolve(t, true)}>
                            {acceptLabel(p)}
                          </button>
                          {#if editing === t.id}
                            <button aria-label="Done editing proposal {ti + 1}" type="button" class="act-outline" onclick={() => (editing = null)}>Done editing</button>
                          {:else}
                            <button aria-label="Edit proposal {ti + 1}" type="button" class="act-outline" onclick={() => startEdit(t)}>Edit</button>
                          {/if}
                          <button aria-label="Set aside proposal {ti + 1}" type="button" class="act-outline" disabled={acting !== null} onclick={() => resolve(t, false)}>
                            Set aside
                          </button>
                        </div>
                      {/if}
                    </div>
                  {/if}
                </div>
              </div>
            {:else if t.role === 'card'}
              {@const c = cardOf(t)}
              {#if c}
                <div class="card-turn">
                  <span class="label">YOU</span>
                  <div class="card-who">
                    <span class="avatar" aria-hidden="true">{c.name.trim().charAt(0) || '?'}</span>
                    <div>
                      <b>{c.name}</b>
                      <div class="sub">{c.kind}{c.sub ? ` · ${c.sub}` : ''}</div>
                    </div>
                  </div>
                </div>
              {/if}
            {:else}
              <div class="you-turn">{t.content}</div>
            {/if}
          {/each}

          {#if sending !== null}
            <div class="you-turn">{sending}</div>
          {/if}
        </div>
      </div>

      <div class="compose-wrap">
        <div class="compose">
          <textarea
            bind:this={input}
            bind:value={draft}
            use:keep={{ key: `backstage:${session.id}`, value: draft }}
            rows="1"
            placeholder="Tell Kyma…"
            aria-label="Tell Kyma"
            onkeydown={onKey}
          ></textarea>
          <button type="button" class="send" aria-label="Send" disabled={!draft.trim() || sending !== null} onclick={send}>↵</button>
        </div>
        <span class="hint-line">{hint}</span>
      </div>
    </main>

    <!-- Right: material to bring in, or the canon. -->
    <aside class="right" aria-label="Material and canon">
      <div class="seg" role="group" aria-label="Right panel">
        <button aria-label="Material tab" type="button" class="seg-btn" class:on={tab === 'material'} aria-pressed={tab === 'material'} onclick={() => (tab = 'material')}>
          Material
        </button>
        <button aria-label="Canon tab" type="button" class="seg-btn" class:on={tab === 'canon'} aria-pressed={tab === 'canon'} onclick={() => (tab = 'canon')}>
          Canon
        </button>
      </div>

      {#if tab === 'material'}
        <div class="mat">
          <input type="search" class="find" bind:value={filter} placeholder="Find anything…" aria-label="Find anything" />

          <span class="label follow">◇ FOLLOWING THE CONVERSATION</span>
          <div class="words">
            {#each view?.following ?? [] as w (w)}
              <button aria-label="Use the word {w}" type="button" class="word" onclick={() => useWord(w)}>{w}</button>
            {:else}
              <span class="sub">Nothing named lately.</span>
            {/each}
          </div>

          {#if castRows.length}
            <span class="label grp">CAST</span>
            {#each castRows as c (c.id)}
              <div class="row">
                <span class="glyph circle" aria-hidden="true"></span>
                <span class="row-name">{c.name}</span>
                {#if c.where === 'library' && brought.some((b) => b.id === c.id)}
                  <span class="row-where">in this talk</span>
                {:else}
                  <span class="row-where">{c.where}</span>
                  {#if c.where === 'library'}
                    <button aria-label="Bring in {c.name}" type="button" class="bring" onclick={() => bring('person', c.id)}>bring in →</button>
                  {/if}
                {/if}
              </div>
            {/each}
          {/if}

          {#if propRows.length}
            <span class="label grp">PROPS · WHO HAS WHAT</span>
            {#each propRows as p (p.id)}
              <button aria-label="Bring in the item {p.name}" type="button" class="row item" onclick={() => bring('item', p.id)}>
                <span class="glyph diamond" aria-hidden="true"></span>
                <span class="row-name">{p.name}</span>
                <span class="row-where">{p.holder ?? ''}</span>
              </button>
            {/each}
          {/if}

          {#if settingRows.length || sceneRows.length}
            <span class="label grp">SETTINGS · SCENES</span>
            {#each settingRows as s (s.id)}
              <button aria-label="Bring in the setting {s.name}" type="button" class="row item" onclick={() => bring('setting', s.id)}>
                <span class="glyph square" aria-hidden="true"></span>
                <span class="row-name">{s.name}</span>
                <span class="row-where">{s.where}</span>
              </button>
            {/each}
            {#each sceneRows as s (s.id)}
              <button aria-label="Bring in the scene {s.name}" type="button" class="row item" onclick={() => bring('scene', s.id)}>
                <span class="glyph square" aria-hidden="true"></span>
                <span class="row-name">{s.name}</span>
              </button>
            {/each}
          {/if}

          {#if journalRows.length}
            <span class="label grp">MY JOURNALS</span>
            {#each journalRows as j (j.story_id)}
              <button aria-label="Bring in from the journal: {j.name}" type="button" class="row item" onclick={() => bring('journal', j.story_id)}>
                <span class="glyph book" aria-hidden="true"></span>
                <span class="row-name">{j.name}</span>
                <span class="row-where">{j.kept} kept</span>
              </button>
            {/each}
          {/if}

          {#if nothingFound}
            <span class="sub">Nothing matches “{filter.trim()}”.</span>
          {/if}
        </div>
      {:else}
        <div class="canon">
          <Recorder sessionId={session.id} {recording} logKey={session.messages.length} {onjump} />
        </div>
      {/if}
    </aside>
  </div>
</div>

<style>
  .bs {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    background: var(--bg);
    color: var(--ink);
    font: 14px var(--ui);
  }
  .bs-bar {
    height: 48px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 0 20px;
    border-bottom: 1px solid var(--line);
  }
  .wm {
    font: italic 21px var(--prose);
    color: var(--ink2);
  }
  .bs-title {
    font-size: 13.5px;
    font-weight: 700;
    color: var(--ink2);
  }
  .bar-sep {
    width: 1px;
    height: 18px;
    flex: none;
    background: var(--line);
  }
  .paused {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 13.5px;
    color: var(--ink2);
  }
  .paused b {
    color: var(--ink);
  }
  .paused i {
    font-family: var(--prose);
  }
  .paused-k {
    margin-right: 6px;
    font: 500 10px var(--mono);
    letter-spacing: 0.14em;
    color: var(--acc);
  }
  .spacer {
    flex: 1;
  }
  .back {
    flex: none;
    padding: 6px 14px;
    font-size: 13px;
    font-weight: 700;
    white-space: nowrap;
    color: var(--ink);
    background: transparent;
    border: 1.5px solid var(--edge);
    border-radius: 999px;
    cursor: pointer;
  }
  .back:hover {
    background: var(--raise);
  }

  .bs-body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 300px minmax(0, 1fr) 320px;
  }

  /* Left: coming up, then what is set */
  .left {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-height: 0;
    padding: 18px;
    overflow: auto;
    background: var(--panel);
    border-right: 1px solid var(--line);
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 10px 12px;
    background: var(--raise);
    border: 1px solid var(--line);
    border-radius: 10px;
  }
  .card-acts {
    margin-top: 4px;
  }
  .set-label {
    margin-top: 10px;
  }
  .set {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 2px 0 2px 10px;
    border-left: 2px solid var(--kyma);
  }
  .set-top {
    display: flex;
    align-items: flex-start;
    gap: 6px;
  }
  .set-text {
    flex: 1;
    font-size: 13.5px;
    color: var(--ink);
  }
  .x {
    flex: none;
    padding: 0 4px;
    font-size: 16px;
    line-height: 1.2;
    color: var(--muted);
    background: transparent;
    border: 0;
    cursor: pointer;
  }
  .note {
    line-height: 1.45;
    font-size: 13px;
  }

  /* Centre: the conversation, bottom-aligned, and the composer */
  .centre {
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: 0 28px;
  }
  .thread {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: auto;
  }
  .turns {
    width: 100%;
    max-width: 560px;
    margin: auto auto 0;
    display: flex;
    flex-direction: column;
    gap: 20px;
    padding: 26px 0 20px;
  }
  .kyma {
    display: flex;
    gap: 12px;
  }
  .diamond {
    width: 9px;
    height: 9px;
    flex: none;
    margin-top: 7px;
    border: 1.5px solid var(--kyma);
    transform: rotate(45deg);
  }
  .kyma-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .kyma-label {
    color: var(--kyma);
  }
  .say {
    font-size: 15px;
    line-height: 1.5;
    color: var(--ink);
  }
  .prop {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
    background: color-mix(in srgb, var(--kyma) 7%, var(--raise));
    border: 1.5px dashed var(--kyma);
    border-radius: 10px;
  }
  .prop.settled {
    border-style: solid;
  }
  .prop-head {
    color: var(--muted);
  }
  .fact {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .fact-row {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 6px 10px;
    align-items: baseline;
    font-size: 14.5px;
  }
  .fact-text {
    color: var(--ink);
  }
  .tag {
    font: 500 9.5px var(--mono);
    letter-spacing: 0.1em;
    color: var(--muted);
    border: 1px solid var(--edge);
    border-radius: 4px;
    padding: 1px 5px;
  }
  .knows {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .ksub {
    font-size: 12.5px;
    color: var(--muted);
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 3px 10px 3px 3px;
    font-size: 12.5px;
    color: var(--ink);
    background: var(--raise);
    border: 1px solid var(--edge);
    border-radius: 999px;
    cursor: pointer;
  }
  .chip:hover {
    background: var(--panel);
  }
  .chip.on {
    padding: 2px 9px 2px 2px;
    border: 2px solid var(--pc);
  }
  .ring {
    width: 18px;
    height: 18px;
    flex: none;
    box-sizing: border-box;
    border: 1.5px solid var(--edge);
    border-radius: 50%;
    background: var(--panel);
  }
  .mark {
    font-weight: 700;
    color: var(--pc);
  }
  .ent {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 14px;
  }
  .ent-line b {
    font-weight: 700;
  }
  .cue-edit {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .foot {
    font-size: 12px;
    color: var(--muted);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .act-primary,
  .act-outline {
    padding: 5px 14px;
    font: 700 13px var(--ui);
    border-radius: 8px;
    cursor: pointer;
  }
  .act-primary {
    color: var(--bg);
    background: var(--ink);
    border: 1.5px solid var(--ink);
  }
  .act-outline {
    color: var(--ink2);
    background: transparent;
    border: 1.5px solid var(--edge);
  }
  .act-outline:hover {
    background: var(--raise);
  }
  .edit-text {
    flex: 1;
    min-width: 0;
    padding: 4px 8px;
    font: 14.5px var(--ui);
    color: var(--ink);
    background: var(--panel);
    border: 1.5px solid var(--edge);
    border-radius: 8px;
  }
  .you-turn {
    align-self: flex-end;
    max-width: 80%;
    padding: 10px 14px;
    font-size: 15px;
    line-height: 1.5;
    background: var(--raise);
    border: 1px solid var(--line);
    border-radius: 14px;
  }
  .card-turn {
    align-self: flex-end;
    width: min(380px, 80%);
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
    background: var(--raise);
    border: 1px solid var(--line);
    border-radius: 14px;
  }
  .card-who {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .avatar {
    width: 36px;
    height: 36px;
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    font-family: var(--prose);
    font-size: 16px;
    background: var(--panel);
    border: 1.5px solid var(--edge);
    border-radius: 50%;
  }
  .compose-wrap {
    width: 100%;
    max-width: 560px;
    margin: 0 auto;
    padding-bottom: 20px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .compose {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 12px 12px 18px;
    background: var(--raise);
    border: 1px solid var(--line);
    border-radius: 14px;
  }
  .compose textarea {
    flex: 1;
    min-width: 0;
    max-height: 140px;
    resize: none;
    padding: 0;
    font: 16px var(--prose);
    color: var(--ink);
    background: transparent;
    border: 0;
    outline: none;
  }
  .compose textarea::placeholder {
    color: var(--muted);
  }
  .send {
    flex: none;
    padding: 5px 12px;
    font-size: 12.5px;
    font-weight: 700;
    color: var(--bg);
    background: var(--ink);
    border: 0;
    border-radius: 8px;
    cursor: pointer;
  }
  .send:disabled {
    color: var(--muted);
    background: var(--line);
    cursor: default;
  }
  .hint-line {
    padding-left: 4px;
    font-size: 12px;
    color: var(--muted);
  }

  /* Right: material, or the canon */
  .right {
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--panel);
    border-left: 1px solid var(--line);
  }
  .seg {
    display: flex;
    margin: 14px 16px 0;
    border: 1.5px solid var(--edge);
    border-radius: 10px;
    overflow: hidden;
  }
  .seg-btn {
    flex: 1;
    padding: 6px 0;
    text-align: center;
    font-size: 13px;
    font-weight: 700;
    color: var(--ink);
    background: transparent;
    border: 0;
    cursor: pointer;
  }
  .seg-btn.on {
    color: var(--bg);
    background: var(--ink);
  }
  .mat {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px 16px;
    overflow: auto;
  }
  .find {
    height: 36px;
    padding: 0 12px;
    font: 13.5px var(--ui);
    color: var(--ink);
    background: var(--raise);
    border: 1.5px solid var(--edge);
    border-radius: 10px;
  }
  .find::placeholder {
    color: var(--muted);
  }
  .follow {
    color: var(--kyma);
  }
  .words {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .word {
    padding: 2px 10px;
    font-size: 12.5px;
    color: var(--ink2);
    background: transparent;
    border: 1px solid var(--line);
    border-radius: 999px;
    cursor: pointer;
  }
  .word:hover {
    background: var(--raise);
  }
  .grp {
    margin-top: 6px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    width: calc(100% + 16px);
    margin: 0 -8px;
    padding: 7px 8px;
    font-size: 14px;
    color: var(--ink);
    background: transparent;
    border: 0;
    border-radius: 8px;
    text-align: left;
  }
  button.row {
    cursor: pointer;
  }
  button.row:hover {
    background: var(--raise);
  }
  .row-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .row-where {
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
  }
  .bring {
    flex: none;
    font-size: 12px;
    font-weight: 700;
    color: var(--kyma);
    background: transparent;
    border: 0;
    cursor: pointer;
  }
  .glyph {
    width: 22px;
    height: 22px;
    flex: none;
    box-sizing: border-box;
    background: var(--raise);
    border: 1.5px solid var(--edge);
  }
  .glyph.circle {
    border-radius: 50%;
  }
  .glyph.diamond {
    border-radius: 3px;
    transform: rotate(45deg) scale(0.78);
  }
  .glyph.square {
    border-radius: 4px;
  }
  .glyph.book {
    border-radius: 2px 6px 6px 2px;
  }
  .canon {
    flex: 1;
    min-height: 0;
    padding: 16px;
    overflow: auto;
  }

  /* shared */
  .label {
    font: 500 10px var(--mono);
    letter-spacing: 0.14em;
    color: var(--muted);
  }
  .kyma-label {
    color: var(--kyma);
  }
  .sub {
    font-size: 12px;
    color: var(--muted);
  }
  .not-yet {
    font-weight: 700;
    color: var(--acc);
  }
  .text-btn {
    padding: 0;
    font-size: 12.5px;
    font-weight: 700;
    color: var(--ink2);
    background: transparent;
    border: 0;
    text-decoration: underline;
    cursor: pointer;
  }
  .err {
    padding: 8px 10px;
    font-size: 12.5px;
    color: var(--ink);
    border: 2px dashed var(--hostile);
    border-radius: 8px;
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  button:focus-visible,
  input:focus-visible,
  textarea:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .compose textarea:focus-visible {
    outline: none;
  }
  .compose:focus-within {
    border-color: var(--focus);
  }
</style>
