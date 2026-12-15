<script lang="ts">
  // The Journal: what you kept from one story, a page per session. Size 1 is
  // the side card (a third of the screen, the parent positions it); size 2
  // fills the area below the top bar, with a rail of pages. Keeping is
  // deliberate: nothing here reaches the model. Every write returns the whole
  // view, so the list is replaced from the reply.
  import { draft as keep } from '$lib/kyma/drafts';
  import { tick, untrack } from 'svelte';
  import { message } from '$lib/kyma/chat';
  import {
    journalAllNotes,
    journalGet,
    journalNote,
    journalSetClue,
    type JournalEntry,
    type JournalNote,
    type JournalView,
    type NoteLink,
    type UseAs
  } from '$lib/kyma/journal';

  interface Props {
    sessionId: string;
    storyTitle: string;
    size: 1 | 2;
    onsize: (size: 1 | 2) => void;
    onclose: () => void;
    /** Open a line in the log (the source chip). */
    onjump: (messageId: string) => void;
    /** "Use in Create": the parent files the phrase (and records it with journalUse). */
    oncreate: (entry: JournalEntry, as: UseAs) => void | Promise<void>;
    /** A highlight or line to write about: opens the note composer with the quote and a link. */
    noteDraft?: { quote: string; messageIds: string[] } | null;
  }

  let { sessionId, storyTitle, size, onsize, onclose, onjump, oncreate, noteDraft = null }: Props = $props();

  type Where = 'page' | 'notes' | 'clues' | 'liked' | 'sent' | 'all';

  const USE_WORDS: Record<UseAs, string> = {
    'voice-example': 'voice example',
    seed: 'seed',
    'scene-note': 'scene note'
  };

  let jv = $state<JournalView | null>(null);
  let error = $state('');
  let where = $state<Where>('page');
  /** The session page on show; null means the current one. */
  let pageN = $state<number | null>(null);
  let selId = $state<string | null>(null);
  /** The entry whose "Use in Create" choices are open. */
  let useFor = $state<string | null>(null);
  let everyNote = $state<JournalNote[] | null>(null);

  // The note composer.
  let noteText = $state('');
  let noteQuote = $state<string | null>(null);
  let noteLink = $state<NoteLink | null>(null);
  let noteTurn = $state<number | null>(null);
  let noteEl: HTMLInputElement | undefined = $state();

  let loadSeq = 0;
  let allSeq = 0;

  async function load(sid: string) {
    const mine = ++loadSeq;
    try {
      const v = await journalGet(sid);
      if (mine === loadSeq) jv = v;
    } catch (e) {
      if (mine === loadSeq) error = message(e);
    }
  }

  /** Run a write; on success the reply replaces the view. */
  async function write(p: Promise<JournalView>): Promise<boolean> {
    error = '';
    try {
      jv = await p;
      return true;
    } catch (e) {
      error = message(e);
      return false;
    }
  }

  // A different session starts from nothing.
  $effect(() => {
    const sid = sessionId;
    jv = null;
    pageN = null;
    selId = null;
    useFor = null;
    where = 'page';
    load(sid);
  });

  // Every story's notes, read when the All my notes page opens.
  $effect(() => {
    if (where !== 'all') return;
    const mine = ++allSeq;
    journalAllNotes()
      .then((n) => {
        if (mine === allSeq) everyNote = n;
      })
      .catch((e) => {
        if (mine === allSeq) error = message(e);
      });
  });

  // A highlight or line to write about: the composer takes its quote, linked to
  // this session. The link is to the current session; the parent does not say
  // which session the lines came from.
  $effect(() => {
    if (!noteDraft) return;
    noteQuote = noteDraft.quote;
    noteLink = { sitting: untrack(() => jv?.sitting ?? 1), message_ids: noteDraft.messageIds };
    noteTurn = null;
    where = 'notes';
    tick().then(() => noteEl?.focus());
  });

  // ── derived lists ──────────────────────────────────────────────────────

  /** Newest first. */
  function newest<T extends { created_at: string }>(list: T[]): T[] {
    return [...list].sort((a, b) => b.created_at.localeCompare(a.created_at));
  }

  const cur = $derived(jv?.sitting ?? 1);
  const page = $derived(pageN ?? cur);
  const entries = $derived(jv?.entries ?? []);
  const notes = $derived(newest(jv?.notes ?? []));
  const openClues = $derived(newest(entries.filter((e) => e.mark === 'clue' && e.clue_status === 'open')));
  const answeredClues = $derived(newest(entries.filter((e) => e.mark === 'clue' && e.clue_status !== 'open')));
  const clues = $derived([...openClues, ...answeredClues]);
  const liked = $derived(newest(entries.filter((e) => e.mark === 'liked')));
  const sent = $derived(newest(entries.filter((e) => e.used_in.length > 0)));
  const tonight = $derived(newest(entries.filter((e) => e.sitting === cur && !(e.mark === 'clue' && e.clue_status === 'open'))));
  const tonightNotes = $derived(notes.filter((n) => n.link?.sitting === cur));
  const pageEntries = $derived(newest(entries.filter((e) => e.sitting === page)));
  const pageNoteN = $derived(notes.filter((n) => n.link?.sitting === page).length);
  const sittings = $derived([...(jv?.sittings ?? [])].sort((a, b) => b.n - a.n));
  const allList = $derived(newest(everyNote ?? []));
  const composerHere = $derived(where === 'notes' || (where === 'page' && page === cur));

  const head = $derived.by(() => {
    switch (where) {
      case 'page':
        return { title: `Chapter ${page}${page === cur ? ' · tonight' : ''}`, sub: '' };
      case 'notes':
        return { title: 'Notes', sub: 'this story · newest first' };
      case 'clues':
        return { title: 'Clues', sub: 'open first · every chapter' };
      case 'liked':
        return { title: 'Liked', sub: 'every chapter' };
      case 'sent':
        return { title: 'Sent to Create', sub: 'still here, and in Create' };
      case 'all':
        return { title: 'All my notes', sub: 'every story' };
    }
  });

  const list = $derived(
    where === 'page' ? pageEntries : where === 'clues' ? clues : where === 'liked' ? liked : where === 'sent' ? sent : []
  );

  // ── labels ─────────────────────────────────────────────────────────────

  function markLabel(e: JournalEntry): string {
    if (e.mark === 'liked') return '♡ liked';
    return e.clue_status === 'answered' ? '? clue · answered' : '? clue · open';
  }

  /** "turn 51", or "turns 51–52" for a selection across lines; null for hidden lines. */
  function turnLabel(e: JournalEntry): string | null {
    const t = e.turns ?? [];
    if (!t.length) return null;
    const lo = Math.min(...t);
    const hi = Math.max(...t);
    return lo === hi ? `turn ${lo}` : `turns ${lo}–${hi}`;
  }

  function sourceLabel(e: JournalEntry): string {
    return [`s${e.sitting}`, turnLabel(e), e.speaker].filter(Boolean).join(' · ');
  }

  function sentLabel(e: JournalEntry): string {
    const last = e.used_in[e.used_in.length - 1];
    return last ? `↗ Sent to Create · ${USE_WORDS[last.as]}` : '';
  }

  function linkLabel(n: JournalNote): string {
    return n.link ? `↗ chapter ${n.link.sitting}` : 'no link';
  }

  const linkText = $derived(
    noteLink ? `linked to chapter ${noteLink.sitting}${noteTurn !== null ? ` · turn ${noteTurn}` : ''} ✕` : '↗ link to now'
  );

  // ── actions ────────────────────────────────────────────────────────────

  /** Size 1: a click opens the entry at full size, selected, on its page. */
  function openEntry(e: JournalEntry) {
    selId = e.id;
    pageN = e.sitting;
    where = 'page';
    useFor = null;
    onsize(2);
  }

  function showPage(n: number) {
    pageN = n;
    where = 'page';
    selId = null;
    useFor = null;
  }

  function showWhere(w: Where) {
    where = w;
    selId = null;
    useFor = null;
  }

  function jumpTo(e: JournalEntry) {
    const id = e.message_ids[0];
    if (id && e.turns?.length) onjump(id);
  }

  async function setClue(e: JournalEntry) {
    await write(journalSetClue(sessionId, e.id, e.clue_status === 'open' ? 'answered' : 'open'));
  }

  function addNoteTo(e: JournalEntry) {
    noteQuote = e.quote;
    noteLink = { sitting: e.sitting, message_ids: e.message_ids };
    noteTurn = e.turns?.[0] ?? null;
    selId = null;
    where = 'notes';
    tick().then(() => noteEl?.focus());
  }

  async function create(e: JournalEntry, as: UseAs) {
    useFor = null;
    try {
      await oncreate(e, as);
    } catch (err) {
      error = message(err);
      return;
    }
    await load(sessionId);
  }

  function toggleLink() {
    noteLink = noteLink ? null : { sitting: cur };
    noteTurn = null;
  }

  async function addNote(ev: SubmitEvent) {
    ev.preventDefault();
    const text = noteText.trim();
    if (!text) return;
    if (await write(journalNote(sessionId, text, noteQuote, noteLink))) {
      noteText = '';
      noteQuote = null;
      noteLink = null;
      noteTurn = null;
    }
  }

  function isSel(e: JournalEntry): boolean {
    return selId === e.id;
  }
</script>

{#snippet composer()}
  <form class="composer" onsubmit={addNote}>
    {#if noteQuote}
      <p class="quoted">
        <i>“{noteQuote}”</i>
        <button type="button" class="x" onclick={() => (noteQuote = null)} aria-label="Remove the quote">✕</button>
      </p>
    {/if}
    <div class="field">
      <input bind:this={noteEl} type="text" bind:value={noteText} use:keep={{ key: `journal-note:${sessionId}`, value: noteText }} placeholder="Write a note to yourself…" aria-label="Write a note to yourself" />
      <button aria-label="Add the note" type="submit" class="add" disabled={!noteText.trim()}>Add</button>
    </div>
    <div class="linkrow">
      <button aria-label={linkText} type="button" class="chip" class:on={!!noteLink} aria-pressed={!!noteLink} onclick={toggleLink}>{linkText}</button>
      <span class="foot">Yours only. Never sent to the model.</span>
    </div>
  </form>
{/snippet}

{#snippet entryCard(e: JournalEntry)}
  <article class="entry" class:clue={e.mark === 'clue'} class:answered={e.clue_status === 'answered'} class:sel={isSel(e)}>
    <button aria-label="Journal entry: {e.quote}" type="button" class="pick" aria-pressed={isSel(e)} onclick={() => (selId = isSel(e) ? null : e.id)}>
      <span class="q">“{e.quote}”</span>
    </button>
    <div class="meta">
      <span class="mark">{markLabel(e)}</span>
      {#if turnLabel(e)}
        <button aria-label="Go to the line of: {e.quote}" type="button" class="src link" onclick={() => jumpTo(e)}>{sourceLabel(e)} ↗</button>
      {:else}
        <span class="src">{sourceLabel(e)}</span>
      {/if}
      {#if e.used_in.length}<span class="sent">{sentLabel(e)}</span>{/if}
    </div>
    {#if isSel(e)}
      {#if useFor === e.id}
        <div class="acts">
          {#if e.speaker !== 'narrator'}
            <button aria-label="Use as a voice example for {e.speaker}" type="button" class="act primary" onclick={() => create(e, 'voice-example')}>Voice example for {e.speaker}</button>
          {/if}
          <button aria-label="Use as a seed to build on" type="button" class="act" class:primary={e.speaker === 'narrator'} onclick={() => create(e, 'seed')}>A seed to build on</button>
          <button aria-label="Use as a note on a scene" type="button" class="act" onclick={() => create(e, 'scene-note')}>A note on a scene</button>
          <button aria-label="Cancel using it in Create" type="button" class="act" onclick={() => (useFor = null)}>Cancel</button>
        </div>
      {:else}
        <div class="acts">
          {#if e.mark === 'clue'}
            <button aria-label={e.clue_status === 'open' ? 'Mark the clue answered' : 'Reopen the clue'} type="button" class="act" onclick={() => setClue(e)}>{e.clue_status === 'open' ? 'Mark answered' : 'Reopen'}</button>
          {/if}
          <button aria-label="Add a note to this entry" type="button" class="act" onclick={() => addNoteTo(e)}>✎ Add a note</button>
          <button aria-label="Use in Create" type="button" class="act" onclick={() => (useFor = e.id)}>Use in Create ▾</button>
        </div>
      {/if}
    {/if}
  </article>
{/snippet}

{#snippet noteRow(n: JournalNote, withStory: boolean)}
  <div class="note">
    {#if n.quote}<p class="nq">“{n.quote}”</p>{/if}
    <p class="ntext">{n.text}</p>
    <div class="meta">
      {#if withStory}<span class="src">{n.story_title}</span>{/if}
      {#if n.link && where === 'notes'}
        <button aria-label="Go to {linkLabel(n)}: {n.text}" type="button" class="src link" onclick={() => showPage(n.link?.sitting ?? cur)}>{linkLabel(n)} ↗</button>
      {:else}
        <span class="src">{linkLabel(n)}</span>
      {/if}
    </div>
  </div>
{/snippet}

{#snippet railItem(w: Where, label: string, count: number)}
  <button aria-label={label} type="button" class="ritem" aria-current={where === w ? 'true' : undefined} onclick={() => showWhere(w)}>
    <span class="lbl">{label}</span>
    <span class="c">{count}</span>
  </button>
{/snippet}

{#if size === 1}
  <section class="card" aria-label="Journal">
    <header class="head">
      <h2 class="name">Journal</h2>
      <span class="where">Chapter {cur} · tonight</span>
      <button type="button" class="ico" onclick={() => onsize(2)} aria-label="Open the whole Journal" title="Open the whole Journal">⤢</button>
      <button type="button" class="ico" onclick={onclose} aria-label="Close the Journal">✕</button>
    </header>

    <div class="body">
      {#if error}<p class="err" role="alert">{error}</p>{/if}
      {#if !jv}
        <p class="soft">Reading the Journal…</p>
      {:else}
        <h3 class="label">Open clues · {openClues.length}</h3>
        {#each openClues as e (e.id)}
          <button aria-label="Open clue: {e.quote}" type="button" class="mini clue" onclick={() => openEntry(e)}>
            <span class="q">“{e.quote}”</span>
            <span class="src">{sourceLabel(e)}</span>
          </button>
        {:else}
          <p class="soft">No open clues.</p>
        {/each}

        <h3 class="label">Tonight · {tonight.length + tonightNotes.length}</h3>
        {#each tonight as e (e.id)}
          <button aria-label="Open tonight's entry: {e.quote}" type="button" class="mini" class:clue={e.mark === 'clue'} onclick={() => openEntry(e)}>
            <span class="q">“{e.quote}”</span>
            <span class="src">{markLabel(e)} · {sourceLabel(e)}</span>
          </button>
        {/each}
        {#each tonightNotes as n (n.id)}
          <div class="note-mini">
            {#if n.quote}<i class="nq">“{n.quote}”</i>{/if}
            <span class="ntext">{n.text}</span>
            <span class="src">{linkLabel(n)}</span>
          </div>
        {/each}
        {#if !tonight.length && !tonightNotes.length}
          <p class="soft">Nothing kept tonight yet.</p>
        {/if}
      {/if}
    </div>

    <footer class="compose">
      {@render composer()}
    </footer>
  </section>
{:else}
  <section class="full" aria-label="Journal">
    <header class="fhead">
      <h2 class="name">Journal</h2>
      <span class="story">{storyTitle}</span>
      <button aria-label="Back to the side" type="button" class="back" onclick={() => onsize(1)}>⤡ Back to the side</button>
    </header>

    <div class="cols">
      <nav class="rail" aria-label="Journal pages">
        <h3 class="label">Yours</h3>
        {@render railItem('notes', '✎ Notes', notes.length)}
        {@render railItem('clues', '? Clues', clues.length)}
        {@render railItem('liked', '♡ Liked', liked.length)}
        {@render railItem('sent', '↗ Sent to Create', sent.length)}

        <h3 class="label pages">Pages</h3>
        {#each sittings as s (s.n)}
          <button aria-label="Chapter {s.n}"
            type="button"
            class="ritem"
            aria-current={where === 'page' && page === s.n ? 'true' : undefined}
            onclick={() => showPage(s.n)}
          >
            <span class="lbl">Chapter {s.n}{s.n === cur ? ' · tonight' : ''}</span>
            <span class="c">{s.entries}</span>
          </button>
        {/each}

        <div class="all">
          <button aria-label="All my notes" type="button" class="ritem" aria-current={where === 'all' ? 'true' : undefined} onclick={() => showWhere('all')}>
            <span class="lbl">All my notes</span>
            <span class="c">{jv?.all_notes ?? 0}</span>
          </button>
        </div>
      </nav>

      <div class="main">
        <div class="inner">
          {#if error}<p class="err" role="alert">{error}</p>{/if}
          {#if !jv}
            <p class="soft">Reading the Journal…</p>
          {:else}
            <div class="ph">
              <h3 class="ptitle">{head.title}</h3>
              {#if head.sub}<span class="psub">{head.sub}</span>{/if}
            </div>

            {#if where === 'page' && pageNoteN}
              <button aria-label="Your notes on this page" type="button" class="nlink" onclick={() => showWhere('notes')}>
                {pageNoteN} of your notes {pageNoteN === 1 ? 'links' : 'link'} here ↗
              </button>
            {/if}

            {#if where === 'notes'}
              {#each notes as n (n.id)}{@render noteRow(n, false)}{:else}<p class="soft">Nothing here yet.</p>{/each}
            {:else if where === 'all'}
              {#if !everyNote}
                <p class="soft">Reading your notes…</p>
              {:else}
                {#each allList as n (n.id)}{@render noteRow(n, true)}{:else}<p class="soft">Nothing here yet.</p>{/each}
              {/if}
            {:else}
              {#each list as e (e.id)}{@render entryCard(e)}{:else}<p class="soft">Nothing here yet.</p>{/each}
            {/if}

            {#if composerHere}
              <div class="compose-main">{@render composer()}</div>
            {/if}
          {/if}
        </div>
      </div>
    </div>
  </section>
{/if}

<style>
  /* Side card (size 1): the parent positions it; it fills the height it is given. */
  .card {
    display: flex;
    flex-direction: column;
    width: 340px;
    max-width: 100%;
    height: 100%;
    box-sizing: border-box;
    overflow: hidden;
    background: color-mix(in srgb, var(--panel) 92%, transparent);
    backdrop-filter: blur(10px);
    border: 1px solid var(--line);
    border-radius: 14px;
    color: var(--ink2);
  }
  /* Full (size 2): fills the area below the top bar. */
  .full {
    display: flex;
    flex-direction: column;
    width: 100%;
    height: 100%;
    min-height: 0;
    box-sizing: border-box;
    background: var(--bg);
    border-top: 1px solid var(--line);
    color: var(--ink2);
  }
  .head,
  .fhead {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: none;
    border-bottom: 1px solid var(--line);
  }
  .head {
    padding: 12px 14px;
  }
  .fhead {
    padding: 12px 24px;
    gap: 10px;
    background: var(--panel);
  }
  .name {
    margin: 0;
    font: 700 15px var(--ui);
    color: var(--ink);
  }
  .fhead .name {
    font-size: 16px;
  }
  .head .name {
    flex: 1;
  }
  .where {
    font: 500 10px var(--mono);
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .ico {
    width: 28px;
    height: 28px;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 8px;
    font-size: 15px;
    color: var(--ink2);
  }
  .story {
    flex: 1;
    font: 400 13.5px var(--ui);
    color: var(--muted);
  }
  .back {
    padding: 4px 6px;
    border-radius: 6px;
    font: 700 13px var(--ui);
    color: var(--ink);
  }

  .body {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    font: 400 13.5px/1.4 var(--ui);
  }
  .compose {
    flex: none;
    padding: 12px;
    border-top: 1px solid var(--line);
  }
  .label {
    margin: 0;
    font: 500 10px var(--mono);
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--ink);
  }
  .soft,
  .err {
    margin: 0;
    font: 400 14px var(--ui);
    color: var(--muted);
  }
  .err {
    color: var(--ink);
  }

  /* Side card rows. */
  .mini {
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 2px 0 2px 9px;
    border: 0;
    border-left: 3px solid var(--edge);
    background: transparent;
    color: inherit;
    text-align: left;
  }
  .mini.clue {
    border-left-color: var(--pc);
  }
  .note-mini {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding-left: 12px;
  }
  .q {
    font: italic 400 14px/1.45 var(--prose);
    color: var(--ink);
  }
  .src {
    font: 500 10.5px var(--mono);
    color: var(--muted);
  }
  .src.link {
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--pc);
    text-align: left;
  }
  .nq {
    margin: 0;
    font: italic 400 13px/1.45 var(--prose);
    color: var(--ink2);
  }
  .ntext {
    color: var(--pc);
  }

  /* Composer. */
  .composer {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .quoted {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    margin: 0;
    padding-left: 8px;
    border-left: 3px solid var(--edge);
    font: 400 13px/1.45 var(--prose);
    color: var(--ink2);
  }
  .quoted .x {
    flex: none;
    font-size: 12px;
    color: var(--muted);
  }
  .field {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 6px 6px 10px;
    background: var(--raise);
    border: 1px solid var(--edge);
    border-radius: 10px;
  }
  .field:focus-within {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .field input {
    flex: 1;
    min-width: 0;
    padding: 0;
    border: 0;
    outline: none;
    background: transparent;
    font: inherit;
    color: var(--ink);
  }
  .field input::placeholder {
    color: var(--muted);
    opacity: 1;
  }
  .add {
    padding: 4px 12px;
    border-radius: 7px;
    font: 700 12.5px var(--ui);
    background: var(--ink);
    color: var(--bg);
  }
  .add:disabled {
    background: transparent;
    color: var(--muted);
  }
  .linkrow {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  .chip {
    padding: 1px 8px;
    border: 1px solid var(--edge);
    border-radius: 999px;
    font: 500 10.5px var(--mono);
    color: var(--muted);
    background: transparent;
  }
  .chip.on {
    border-color: var(--pc);
    color: var(--pc);
  }
  .foot {
    font: 400 11.5px var(--ui);
    color: var(--muted);
  }

  /* Full view: rail. */
  .cols {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 220px minmax(0, 1fr);
  }
  .rail {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-height: 0;
    padding: 18px;
    background: var(--panel);
    border-right: 1px solid var(--line);
    overflow: auto;
  }
  .rail .label {
    margin-bottom: 4px;
    color: var(--muted);
  }
  .rail .label.pages {
    margin: 16px 0 4px;
  }
  .ritem {
    width: calc(100% + 20px);
    margin: 0 -10px;
    display: flex;
    gap: 8px;
    padding: 6px 10px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--ink2);
    font: 400 14px var(--ui);
    text-align: left;
  }
  .ritem .lbl {
    flex: 1;
  }
  .ritem .c {
    font: 500 11px var(--mono);
  }
  .ritem[aria-current='true'] {
    background: var(--ink);
    color: var(--bg);
  }
  .all {
    margin-top: auto;
    padding-top: 10px;
    border-top: 1px solid var(--line);
  }

  /* Full view: centre column. */
  .main {
    min-height: 0;
    overflow: auto;
    padding: 28px 40px;
  }
  .inner {
    max-width: 640px;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .ph {
    display: flex;
    align-items: baseline;
    gap: 10px;
  }
  .ptitle {
    margin: 0;
    flex: 1;
    font: 600 24px var(--prose);
    color: var(--ink);
  }
  .psub {
    font: 400 13px var(--ui);
    color: var(--muted);
  }
  .nlink {
    align-self: flex-start;
    padding: 0;
    border: 0;
    background: transparent;
    font: 700 13px var(--ui);
    color: var(--pc);
  }
  .compose-main {
    margin-top: 6px;
  }

  .entry {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0 -12px;
    padding: 10px 12px;
    border: 1.5px solid transparent;
    border-radius: 10px;
    background: transparent;
  }
  .entry.sel {
    border-color: var(--edge);
    background: var(--raise);
  }
  .entry.answered {
    opacity: 0.65;
  }
  .pick {
    display: block;
    width: 100%;
    padding: 0 0 0 10px;
    border: 0;
    border-left: 3px solid var(--edge);
    background: transparent;
    color: inherit;
    text-align: left;
  }
  .entry.clue .pick {
    border-left-color: var(--pc);
  }
  .pick .q {
    font-size: 16px;
    line-height: 1.5;
  }
  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    padding-left: 13px;
    font: 400 12px var(--ui);
  }
  .mark {
    font-weight: 700;
    color: var(--ink2);
  }
  .sent {
    font-weight: 700;
    color: var(--kyma);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding-left: 13px;
  }
  .act {
    padding: 3px 11px;
    border: 1.5px solid var(--edge);
    border-radius: 7px;
    background: var(--raise);
    font: 700 12px var(--ui);
    color: var(--ink);
  }
  .act.primary {
    border-color: var(--pc);
    background: var(--pc);
    color: var(--bg);
  }

  .note {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 0;
    border-bottom: 1px solid var(--line);
  }
  .note .ntext {
    margin: 0;
    font-size: 15px;
  }

  button:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }

  /* Phone width: the rail stacks above the page. */
  @media (max-width: 700px) {
    .cols {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: auto minmax(0, 1fr);
    }
    .rail {
      border-right: 0;
      border-bottom: 1px solid var(--line);
      max-height: 40vh;
    }
    .main {
      padding: 20px 16px;
    }
  }
</style>
