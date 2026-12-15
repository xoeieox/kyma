<script lang="ts">
  // The Canon tab of the stage panel: what this session's story has established.
  // The engine records facts as play goes (or keeps them waiting for the player
  // to accept, when asked); the player can also write a fact down, which never
  // appears in the log. Every write returns the whole canon, so the view is
  // replaced from the reply rather than patched here.
  import { draft as keep, clearDraft, readDraft } from '$lib/kyma/drafts';
  import { untrack, type Snippet } from 'svelte';
  import {
    canonAdd,
    canonEdit,
    canonGet,
    canonRecordNow,
    canonRemove,
    canonResolve,
    canonSetState,
    message,
    onCanonChanged,
    type CanonControl,
    type CanonFact,
    type CanonView
  } from '$lib/kyma/chat';
  import { waitingOf } from '$lib/kyma/stage';

  interface Props {
    sessionId: string;
    recording: 'ask' | 'keep' | 'quiet' | 'sandbox';
    /** Bumped when the log changes, so the canon is read again. */
    logKey: number;
    /** "As canon" from a highlight: opens the form with its words. */
    draft?: { text: string; messageId: string | null } | null;
    onjump: (messageId: string) => void;
    /** Waiting facts plus open two-versions, after every change. */
    onwaiting?: (n: number) => void;
  }

  let { sessionId, recording, logKey, draft = null, onjump, onwaiting }: Props = $props();

  const KINDS: CanonFact['kind'][] = ['person', 'place', 'thing', 'event', 'rule'];
  const KIND_LABEL: Record<CanonFact['kind'], string> = {
    person: 'People',
    place: 'Places',
    thing: 'Things',
    event: 'Events',
    rule: 'Rules'
  };

  /** How tightly the engine holds canon: strict waits for the player, sandbox records nothing. */
  const control = $derived<CanonControl>(recording === 'ask' ? 'strict' : recording === 'sandbox' ? 'off' : 'hybrid');
  const sandbox = $derived(recording === 'sandbox');
  const waitHead = $derived(recording === 'ask' ? 'Waiting for you' : recording === 'keep' ? 'Kept for now' : 'Kept quietly');

  let view = $state<CanonView | null>(null);
  let error = $state('');
  let query = $state('');
  /** The fact with its actions showing: set by click or keyboard focus, never by hover. */
  let focusId = $state<string | null>(null);

  // Write a fact down.
  // A fact half written before a crash or a screen change opens the form again.
  const factKey = $derived(`canon:${sessionId}`);
  let formOpen = $state(untrack(() => !!(readDraft(`canon:${sessionId}:text`) || readDraft(`canon:${sessionId}:subject`))));
  let fSubject = $state('');
  let fKind = $state<CanonFact['kind']>('thing');
  let fText = $state('');
  /** The line a fact is written down from, or null for the player's own. */
  let fFrom = $state<string | null>(null);

  // Inline edit of one fact.
  let editId = $state<string | null>(null);
  let eSubject = $state('');
  let eKind = $state<CanonFact['kind']>('thing');
  let eText = $state('');
  /** The fact as saved, so an unsaved edit is kept apart from it. */
  let eBase = $state({ subject: '', text: '' });

  let loadSeq = 0;

  function apply(v: CanonView) {
    view = v;
    onwaiting?.(waitingOf(v));
  }

  async function load(sid: string) {
    const mine = ++loadSeq;
    try {
      const v = await canonGet(sid);
      if (mine === loadSeq) apply(v);
    } catch (e) {
      if (mine === loadSeq) error = message(e);
    }
  }

  /** Run a write; on success the reply replaces the view. */
  async function write(p: Promise<CanonView>): Promise<boolean> {
    error = '';
    try {
      apply(await p);
      return true;
    } catch (e) {
      error = message(e);
      return false;
    }
  }

  // A different session starts from nothing.
  $effect(() => {
    void sessionId;
    view = null;
    focusId = null;
  });

  // Read the canon for this session, and again when the log changes.
  $effect(() => {
    const sid = sessionId;
    void logKey;
    load(sid);
  });

  // The engine says when this session's canon moved, or a pass failed.
  $effect(() => {
    const sid = sessionId;
    let off: (() => void) | undefined;
    let gone = false;
    onCanonChanged((s, err) => {
      if (s !== sid) return;
      error = err ?? '';
      load(sid);
    }).then((f) => {
      if (gone) f();
      else off = f;
    });
    return () => {
      gone = true;
      off?.();
    };
  });

  // "As canon" from a highlight: open the form with its words.
  $effect(() => {
    if (!draft) return;
    fText = draft.text;
    fFrom = draft.messageId;
    fSubject = '';
    formOpen = true;
  });

  // ── derived lists ──────────────────────────────────────────────────────

  const q = $derived(query.trim().toLowerCase());
  const facts = $derived(view?.facts ?? []);
  const byId = $derived(new Map(facts.map((f) => [f.id, f])));

  function hit(f: CanonFact): boolean {
    return !q || f.subject.toLowerCase().includes(q) || f.text.toLowerCase().includes(q);
  }

  /** Each open two-versions pair as its two facts: the newer one, and the one it contradicts. */
  const pairs = $derived(
    (view?.contradictions ?? []).flatMap(([n, o]) => {
      const newer = byId.get(n);
      const older = byId.get(o);
      return newer && older ? [{ newer, older }] : [];
    })
  );
  const inContradiction = $derived(new Set(pairs.flatMap((p) => [p.newer.id, p.older.id])));

  /** Waiting facts, newest first. Facts set backstage are not in play yet, so they never wait here. */
  const waiting = $derived(facts.filter((f) => f.state === 'suggested' && !f.unsaid && !inContradiction.has(f.id)).reverse());
  const accepted = $derived(facts.filter((f) => f.state === 'accepted'));
  const shelved = $derived(facts.filter((f) => f.state === 'shelved').reverse());
  const denied = $derived(facts.filter((f) => f.state === 'denied').reverse());

  /** Waiting facts grouped by the line they came from, in the same newest-first order. */
  const turnGroups = $derived.by(() => {
    const m = new Map<string, CanonFact[]>();
    for (const f of waiting) {
      const key = f.source_message_id ?? f.id;
      const list = m.get(key);
      if (list) list.push(f);
      else m.set(key, [f]);
    }
    return [...m.values()];
  });

  /** Accepted facts by kind (People first), then by subject in alphabetical order. */
  const kindGroups = $derived(
    KINDS.flatMap((kind) => {
      const bySubject = new Map<string, CanonFact[]>();
      for (const f of accepted) {
        if (f.kind !== kind) continue;
        const list = bySubject.get(f.subject);
        if (list) list.push(f);
        else bySubject.set(f.subject, [f]);
      }
      if (bySubject.size === 0) return [];
      const subjects = [...bySubject].sort(([a], [b]) => a.localeCompare(b));
      return [{ kind, label: KIND_LABEL[kind], count: subjects.reduce((n, [, l]) => n + l.length, 0), subjects }];
    })
  );

  /** Search results: accepted and waiting facts whose subject or text match the query. */
  const results = $derived(q ? facts.filter((f) => (f.state === 'accepted' || f.state === 'suggested') && hit(f)) : []);

  const canSave = $derived(fSubject.trim() !== '' && fText.trim() !== '');

  /** "turn 12 was wrong", or by position when both quotes share a turn or one has none. */
  function wrongLabel(pair: { newer: CanonFact; older: CanonFact }, side: 'newer' | 'older'): string {
    const a = pair.older.source_turn;
    const b = pair.newer.source_turn;
    if (a == null || b == null || a === b) return side === 'older' ? 'the first was wrong' : 'the second was wrong';
    return `turn ${side === 'older' ? a : b} was wrong`;
  }

  // ── actions ────────────────────────────────────────────────────────────

  const setState = (f: CanonFact, state: CanonFact['state']) => {
    focusId = null;
    return write(canonSetState(sessionId, f.id, state));
  };
  const resolve = (newerId: string, how: 'wrong' | 'changed' | 'keep') => write(canonResolve(sessionId, newerId, how));
  const remove = (f: CanonFact) => write(canonRemove(sessionId, f.id));

  async function acceptAll(list: CanonFact[]) {
    error = '';
    try {
      for (const f of list) apply(await canonSetState(sessionId, f.id, 'accepted'));
    } catch (e) {
      error = message(e);
    }
  }

  let recordingNow = $state(false);
  async function recordNow() {
    recordingNow = true;
    await write(canonRecordNow(sessionId, control));
    recordingNow = false;
  }

  async function saveFact(e: SubmitEvent) {
    e.preventDefault();
    if (!canSave) return;
    const ok = await write(canonAdd(sessionId, fSubject.trim(), fKind, fText.trim(), fFrom));
    if (ok) {
      fSubject = '';
      fText = '';
      fFrom = null;
      formOpen = false;
      clearDraft(`${factKey}:subject`);
      clearDraft(`${factKey}:text`);
    }
  }

  function startEdit(f: CanonFact) {
    editId = f.id;
    eSubject = f.subject;
    eKind = f.kind;
    eText = f.text;
    eBase = { subject: f.subject, text: f.text };
  }

  async function saveEdit(e: SubmitEvent, id: string) {
    e.preventDefault();
    const s = eSubject.trim();
    const t = eText.trim();
    if (!s || !t) return;
    if (await write(canonEdit(sessionId, id, s, eKind, t))) {
      editId = null;
      clearDraft(`canon-edit:${id}:subject`);
      clearDraft(`canon-edit:${id}:text`);
    }
  }

  function jump(f: CanonFact) {
    if (f.source_message_id) onjump(f.source_message_id);
  }
</script>

<section class="rec" aria-label="Canon">
  <div class="top">
    <button aria-label="Record now" type="button" class="k-outline act" onclick={recordNow} disabled={recordingNow}>
      {recordingNow ? 'Recording…' : 'Record now'}
    </button>
  </div>

  <input type="search" class="search" bind:value={query} placeholder="what did I name him?" aria-label="Search canon" />

  <details class="form" open={formOpen} ontoggle={(e) => (formOpen = e.currentTarget.open)}>
    <summary aria-label={fFrom ? 'Write that down' : 'Write a fact'}>{fFrom ? 'Write that down' : 'Write a fact'}</summary>
    <form class="stack" onsubmit={saveFact}>
      {#if !fFrom}<p class="hint">Only the story knows this; it never appears in the chat.</p>{/if}
      <div class="fields">
        <input type="text" bind:value={fSubject} use:keep={{ key: `${factKey}:subject`, value: fSubject }} placeholder="Subject (a name, a place…)" aria-label="Subject" />
        <select bind:value={fKind} aria-label="Kind">
          {#each KINDS as k (k)}<option value={k}>{k}</option>{/each}
        </select>
      </div>
      <textarea bind:value={fText} use:keep={{ key: `${factKey}:text`, value: fText }} rows="2" placeholder="What is true" aria-label="Fact text"></textarea>
      <div class="btns">
        <button aria-label="Save the fact" type="submit" class="k-primary act" disabled={!canSave}>Save</button>
      </div>
    </form>
  </details>

  {#if error}<p class="err" role="alert">{error}</p>{/if}

  {#if !view}
    <p class="soft">Reading the canon…</p>
  {:else if sandbox}
    <p class="soft">Sandbox: nothing is recorded. Your journal still works.</p>
  {:else if q}
    <div class="block">
      <span class="k-label">{results.length} {results.length === 1 ? 'match' : 'matches'}</span>
      {#each results as f (f.id)}
        <div class="result">
          <div class="head">
            <b>{f.subject}</b>
            <span class="kind">{f.state === 'suggested' ? 'waiting · ' : ''}{f.unsaid ? 'not in play yet · ' : ''}{KIND_LABEL[f.kind]}</span>
          </div>
          <span class="text">{f.text}</span>
          <div class="meta">{@render chip(f)}</div>
        </div>
      {:else}
        <p class="soft">Nothing matches “{query.trim()}”.</p>
      {/each}
    </div>
  {:else}
    {#if facts.length === 0}
      <p class="soft">Nothing recorded yet. Kyma writes down what the story establishes every few lines.</p>
    {/if}

    {#each pairs as pair (pair.newer.id)}
      <div class="clash">
        <span class="k-label">Two versions · {pair.newer.subject}</span>
        <div class="sides">
          <div class="side">
            {@render chip(pair.older)}
            <i class="prose">“{pair.older.text}”</i>
          </div>
          <div class="side">
            {@render chip(pair.newer)}
            <i class="prose">“{pair.newer.text}”</i>
          </div>
        </div>
        <p class="q">Was that wrong, or did something change?</p>
        <div class="btns">
          <button aria-label="Older was wrong: {pair.newer.subject}: {pair.newer.text}" type="button" class="k-outline act" onclick={() => resolve(pair.newer.id, 'wrong')}>
            {wrongLabel(pair, 'older')}
          </button>
          <button aria-label="Keep both: {pair.newer.subject}: {pair.newer.text}" type="button" class="k-outline act" onclick={() => resolve(pair.newer.id, 'keep')}>
            {wrongLabel(pair, 'newer')}
          </button>
          <button aria-label="Something changed: {pair.newer.subject}: {pair.newer.text}" type="button" class="k-outline act" onclick={() => resolve(pair.newer.id, 'changed')}>something changed</button>
        </div>
      </div>
    {/each}

    <div class="block">
      <div class="block-head">
        <span class="k-label">{waitHead} · {waiting.length}</span>
        {#if waiting.length >= 2}
          <button aria-label="Accept all waiting facts" type="button" class="k-outline act" onclick={() => acceptAll(waiting)}>Accept all</button>
        {/if}
      </div>
      <span class="sub">{recording === 'ask' ? 'Newest first' : 'Settle any time'}</span>
      {#if waiting.length === 0}
        <span class="soft">All settled.</span>
      {/if}
      {#each turnGroups as group (group[0].id)}
        <div class="turn-group">
          <div class="block-head">
            {@render chip(group[0])}
            <button aria-label="Accept these {group.length} from turn {group[0].source_turn ?? '?'}" type="button" class="k-outline act" onclick={() => acceptAll(group)}>Accept these {group.length}</button>
          </div>
          {#each group as f (f.id)}
            {@render row(f, true, waitingActions)}
          {/each}
        </div>
      {/each}
    </div>

    <div class="block">
      <span class="k-label">Canon · this session · {accepted.length}</span>
      {#each kindGroups as g (g.kind)}
        <details class="kind-group" open>
          <summary aria-label="{g.label} facts"><span class="name">{g.label}</span> <span class="count">{g.count}</span></summary>
          {#each g.subjects as [subject, list] (subject)}
            <details class="subject">
              <summary aria-label="{g.label} facts about {subject}"><b>{subject}</b> <span class="count">{list.length}</span></summary>
              {#each list as f (f.id)}
                {@render row(f, false, canonActions)}
              {/each}
            </details>
          {/each}
        </details>
      {/each}
    </div>

    {#if shelved.length}
      <details class="shelf">
        <summary aria-label="Shelved facts" class="k-label">Shelved · {shelved.length}</summary>
        {#each shelved as f (f.id)}
          {@render row(f, true, putBackActions)}
        {/each}
      </details>
    {/if}

    {#if denied.length}
      <details class="shelf">
        <summary aria-label="Denied facts" class="k-label">Denied · {denied.length}</summary>
        {#each denied as f (f.id)}
          {@render row(f, true, putBackActions)}
        {/each}
      </details>
    {/if}
  {/if}
</section>

{#snippet chip(f: CanonFact)}
  {#if f.source_message_id}
    <button aria-label="Go to turn {f.source_turn ?? '?'} · {f.source_name ?? 'line'}" type="button" class="chip" onclick={() => jump(f)} title="Go to this line">
      turn {f.source_turn ?? '?'} · {f.source_name ?? 'line'} ↗
    </button>
  {:else}
    <span class="chip static">written by you</span>
  {/if}
{/snippet}

{#snippet editor()}
  <form class="stack edit" onsubmit={(e) => saveEdit(e, editId ?? '')}>
    <div class="fields">
      <input type="text" bind:value={eSubject} use:keep={{ key: `canon-edit:${editId}:subject`, value: eSubject, base: eBase.subject }} aria-label="Subject" />
      <select bind:value={eKind} aria-label="Kind">
        {#each KINDS as k (k)}<option value={k}>{k}</option>{/each}
      </select>
    </div>
    <textarea bind:value={eText} use:keep={{ key: `canon-edit:${editId}:text`, value: eText, base: eBase.text }} rows="2" aria-label="Fact text"></textarea>
    <div class="btns">
      <button aria-label="Save the edit" type="submit" class="k-primary act" disabled={!eSubject.trim() || !eText.trim()}>Save</button>
      <button aria-label="Cancel the edit" type="button" class="k-outline act" onclick={() => (editId = null)}>Cancel</button>
    </div>
  </form>
{/snippet}

{#snippet row(f: CanonFact, withSubject: boolean, actions: Snippet<[CanonFact]>)}
  {#if editId === f.id}
    {@render editor()}
  {:else}
    <div class="fact" class:on={focusId === f.id}>
      <button aria-label="{f.kind}: {f.subject}: {f.text}" type="button" class="fact-body" onclick={() => (focusId = f.id)} onfocus={() => (focusId = f.id)}>
        <span class="kind">{f.kind}</span>
        {#if withSubject}<b>{f.subject}</b>{/if}
        <span class="text">{f.text}</span>
        {#if f.unsaid}<span class="unsaid">· not in play yet</span>{/if}
      </button>
      {#if focusId === f.id}
        <div class="meta">
          {@render chip(f)}
          {@render actions(f)}
        </div>
      {/if}
    </div>
  {/if}
{/snippet}

{#snippet waitingActions(f: CanonFact)}
  <button aria-label="Accept fact" type="button" class="k-outline act" onclick={() => setState(f, 'accepted')}>Accept</button>
  <button aria-label="Deny fact" type="button" class="k-outline act" onclick={() => setState(f, 'denied')}>Deny</button>
  <button aria-label="Shelve fact" type="button" class="k-outline act" onclick={() => setState(f, 'shelved')}>Shelve</button>
  <button aria-label="Edit fact" type="button" class="k-outline act" onclick={() => startEdit(f)}>Edit</button>
{/snippet}

{#snippet canonActions(f: CanonFact)}
  <button aria-label="Edit fact" type="button" class="k-outline act" onclick={() => startEdit(f)}>Edit</button>
  <button aria-label="Shelve fact" type="button" class="k-outline act" onclick={() => setState(f, 'shelved')}>Shelve</button>
  <button aria-label="Deny fact" type="button" class="k-outline act" onclick={() => setState(f, 'denied')}>Deny</button>
  {#if f.source_message_id === null}
    <button aria-label="Remove fact" type="button" class="k-outline act" onclick={() => remove(f)}>Remove</button>
  {/if}
{/snippet}

{#snippet putBackActions(f: CanonFact)}
  <button aria-label="Put back: {f.subject}: {f.text}" type="button" class="k-outline act" onclick={() => setState(f, 'accepted')}>Put back</button>
{/snippet}

<style>
  .rec {
    display: flex;
    flex-direction: column;
    gap: 14px;
    font-size: 13.5px;
    line-height: 1.4;
    color: var(--ink2);
  }
  .rec p {
    margin: 0;
  }
  .top {
    display: flex;
    justify-content: flex-end;
  }
  .act {
    font-size: 12px;
    padding: 3px 9px;
    border-radius: 6px;
    white-space: nowrap;
  }
  .search,
  .stack input,
  .stack select,
  .stack textarea,
  .fields input,
  .fields select,
  .edit input,
  .edit select,
  .edit textarea {
    width: 100%;
    min-width: 0;
    font: inherit;
    color: var(--ink);
    background: var(--raise);
    border: 1.5px solid var(--edge);
    border-radius: 6px;
    padding: 5px 8px;
  }
  .search {
    height: 36px;
    border-radius: var(--r-input);
    padding: 0 12px;
    font-size: 13.5px;
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .fields {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 8px;
  }
  .form summary,
  .shelf summary,
  .kind-group summary,
  .subject summary {
    cursor: pointer;
    color: var(--ink);
  }
  .form {
    border-top: 1px solid var(--line);
    padding-top: 10px;
  }
  .hint,
  .soft,
  .sub {
    opacity: 0.85;
  }
  .sub {
    font-size: 12px;
  }
  .err {
    color: var(--ink);
    border-left: 2px solid var(--edge);
    padding-left: 8px;
  }
  .btns {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .block {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .block-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .turn-group {
    display: flex;
    flex-direction: column;
    gap: 2px;
    background: var(--raise);
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    padding: 8px 10px;
  }
  .kind-group,
  .subject {
    border-top: 1px solid var(--line);
    padding: 6px 0;
  }
  .kind-group > summary,
  .subject > summary {
    display: flex;
    align-items: baseline;
    gap: 6px;
  }
  .kind-group > summary .name {
    flex: 1;
    font-weight: 700;
  }
  .count {
    font: 500 10.5px var(--mono);
    color: var(--ink2);
  }
  .unsaid {
    font-weight: 700;
    color: var(--acc);
  }
  .fact {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 0;
    border-top: 1px solid var(--line);
  }
  .fact.on {
    border-left: 3px solid var(--pc);
    padding-left: 8px;
  }
  .fact-body {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    width: 100%;
    padding: 0;
    text-align: left;
    font: inherit;
    color: var(--ink);
    background: transparent;
    border: 0;
    cursor: pointer;
  }
  .fact-body b {
    color: var(--ink);
  }
  .kind {
    font: 500 9.5px var(--mono);
    letter-spacing: 0.1em;
    text-transform: uppercase;
    color: var(--muted);
    border: 1px solid var(--line);
    border-radius: 4px;
    padding: 1px 4px;
  }
  .text {
    color: var(--ink);
  }
  .result {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding-bottom: 8px;
    border-bottom: 1px solid var(--line);
  }
  .head {
    display: flex;
    gap: 8px;
    align-items: baseline;
  }
  .head b {
    flex: 1;
    color: var(--ink);
  }
  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .chip {
    font: 500 10.5px var(--mono);
    color: var(--pc);
    border: 1px solid var(--pc);
    border-radius: var(--r-chip);
    padding: 0 7px;
    text-align: left;
    white-space: nowrap;
  }
  .chip.static {
    color: var(--ink2);
    border-color: var(--edge);
  }
  .clash {
    display: flex;
    flex-direction: column;
    gap: 8px;
    border: 1.5px solid var(--edge);
    border-radius: var(--r-card);
    padding: 10px 12px;
  }
  .sides {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }
  .side {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 4px;
  }
  .prose {
    font-family: var(--prose);
    color: var(--ink2);
  }
  .q {
    color: var(--ink);
  }
  .shelf {
    border-top: 1px solid var(--line);
    padding-top: 8px;
  }
  .shelf .fact-body {
    cursor: default;
  }
</style>
