<script lang="ts">
  // With Kyma (Create handoff screen 2, build plan r5 C4, first slice): talk
  // about the draft; Kyma's suggestions arrive as pending changes on fields.
  // Nothing changes until you accept one, and an accepted field is marked
  // `assisted`. Edit a suggestion before accepting it to make it yours.
  import { onMount, tick } from 'svelte';
  import KymaMark from './KymaMark.svelte';
  import { clearDraft, draft } from '$lib/kyma/drafts';
  import type { AssistOps, AssistProposal, DraftTurn } from '$lib/kyma/create/contracts';

  const {
    ops,
    labels: LABELS,
    initial = '',
    beforeChange,
    onchange,
    changesOnSend = false,
    acceptAllOk = true,
    draftKey = null,
    placeholder = 'Tell Kyma what you’re making, or paste material to build from…'
  }: {
    /** Where the conversation lives: a character draft or a scene. */
    ops: AssistOps;
    /** Field key → the words shown for it; also the fields "About" offers. */
    labels: Record<string, string>;
    /** What you typed on the Create front page: Kyma answers it instead of a stock opener. */
    initial?: string;
    /** Keep any typing in the form before Kyma reads or changes the thing. */
    beforeChange: () => Promise<void>;
    /** What came back after a suggestion was accepted (the draft or the scene view). */
    onchange: (v: any) => void;
    /** Kyma's replies change the thing itself (a world's pending entries), so pass them on too. */
    changesOnSend?: boolean;
    /** Off where suggestions exclude each other (a world's candidate centers). */
    acceptAllOk?: boolean;
    /** Where your unsent line is kept (drafts.ts), per thing being made. */
    draftKey?: string | null;
    placeholder?: string;
  } = $props();

  let turns = $state<DraftTurn[]>([]);
  let line = $state('');
  let busy = $state(false);
  let error = $state('');
  let noModel = $state(false);
  /** Your edits to a suggestion before accepting it, by proposal id. */
  let edits = $state<Record<string, string[]>>({});
  let log: HTMLDivElement;

  /** Fields your next line is about (Ask Kyma on a field, or picked here). */
  let focus = $state<string[]>([]);

  onMount(async () => {
    try {
      const v = await ops.load(!initial.trim());
      apply(v, false);
      if (!v.turns.length && initial.trim()) {
        line = initial.trim();
        await send();
      }
    } catch (e) {
      error = String(e);
    }
  });

  /** From the workbench: Ask Kyma about some fields, with an optional line. */
  export async function ask(text: string, fields: string[]) {
    focus = [...new Set([...focus, ...fields])];
    if (text) {
      line = text;
      await send();
    }
  }

  async function apply(v: { turns: DraftTurn[] }, changed = true) {
    turns = v.turns;
    if (changed) onchange(v);
    await tick();
    log?.scrollTo({ top: log.scrollHeight });
  }

  async function send() {
    const text = line.trim();
    if (busy || (!text && !focus.length)) return;
    const about = focus;
    busy = true;
    error = '';
    noModel = false;
    const shown = about.length ? `${text}\n\n(About: ${about.map((k) => LABELS[k] ?? k).join(', ')})`.trim() : text;
    turns = [...turns, { id: 'pending', role: 'you', content: shown, proposals: [], next: [], created_at: '', voice: null }];
    line = '';
    focus = [];
    await tick();
    log?.scrollTo({ top: log.scrollHeight });
    try {
      await beforeChange();
      apply(await ops.send(text, about), changesOnSend);
    } catch (e) {
      const msg = String(e);
      noModel = /No model connected|not configured|lane/i.test(msg);
      error = noModel ? 'Kyma needs a model to answer. Connect one in Settings, then send again.' : msg;
      // Your line was kept; show the log as it is.
      try {
        apply(await ops.load(true), false);
      } catch {}
    } finally {
      busy = false;
    }
  }

  /** Ask the model again with the log as it is (your line is already kept). */
  async function retry() {
    if (busy) return;
    busy = true;
    error = '';
    noModel = false;
    try {
      await beforeChange();
      apply(await ops.send('', []), changesOnSend);
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function resolve(p: AssistProposal, accept: boolean): Promise<boolean> {
    error = '';
    try {
      await beforeChange();
      const value = accept && isEdited(p) ? fromParts(p, edits[p.id]) : null;
      apply(await ops.resolve(p.id, accept, value));
      parts(p).forEach((_, i) => clearDraft(`proposal:${p.id}:${i}`));
      return true;
    } catch (e) {
      // A narrow edit whose passage is gone is refused with its reason; the suggestion stays waiting.
      error = String(e);
      return false;
    }
  }

  async function acceptAll() {
    for (const p of waiting) if (!(await resolve(p, true))) break;
  }

  // A suggestion as the boxes you can edit: one per opening, tags on one line, text as is.
  const limitText = (a: unknown) => (a === 'nothing' ? 'nothing' : Array.isArray(a) ? a.join('\n') : '');
  const limitList = (x: string): string[] | 'nothing' | null => {
    const t = x.trim();
    if (!t) return null;
    if (t.toLowerCase() === 'nothing') return 'nothing';
    return t.split('\n').map((y) => y.replace(/^-\s*/, '').trim()).filter(Boolean);
  };
  const isThing = (p: AssistProposal) => !!p.after && typeof p.after === 'object' && !Array.isArray(p.after) && p.field !== 'limits';
  /** A role, beat or track Kyma wants to add, in words. */
  const thing = (a: any) =>
    [a.name, a.kind && a.kind !== 'npc' ? `(${a.kind})` : '', a.trigger?.turn ? `· turn ${a.trigger.turn}` : '', a.max !== undefined ? `· ${a.min}–${a.max}, starts ${a.start}${a.drift ? `, drifts ${a.drift}/turn` : ''}` : '']
      .filter(Boolean)
      .join(' ') + (a.note || a.text ? `\n${a.note || a.text}` : '');
  const parts = (p: AssistProposal): string[] =>
    isThing(p)
      ? []
      : p.field === 'limits'
      ? [limitText((p.after as any)?.wontDo), limitText((p.after as any)?.neverGoes)]
      : Array.isArray(p.after) ? (p.field === 'tags' ? [p.after.join(', ')] : p.after.map(String)) : [String(p.after ?? '')];
  const fromParts = (p: AssistProposal, xs: string[]): unknown =>
    p.field === 'limits'
      ? { wontDo: limitList(xs[0]), neverGoes: limitList(xs[1]), declared: true, by: 'author' }
      : p.field === 'tags'
      ? xs[0].split(',').map((x) => x.trim()).filter(Boolean)
      : Array.isArray(p.after)
        ? xs.map((x) => x.trim()).filter(Boolean)
        : xs[0];
  const isEdited = (p: AssistProposal) => !!edits[p.id] && edits[p.id].some((x, i) => x !== parts(p)[i]);
  function edit(p: AssistProposal, i: number, v: string) {
    const xs = [...(edits[p.id] ?? parts(p))];
    xs[i] = v;
    edits[p.id] = xs;
  }
  /** What a suggestion is for: a detail shows its own label (D-189). */
  const fieldName = (p: AssistProposal) =>
    p.field.startsWith('details.') ? `Details · ${p.label ?? p.field.slice(8)}` : `${LABELS[p.field] ?? p.field}${p.label ? ` · ${p.label}` : ''}`;
  /** What a narrow edit does to its field, beside the field's name. */
  const OP_WORDS: Record<string, string> = {
    add: ' · add',
    update: ' · change',
    append: ' · add at the end',
    prepend: ' · add at the start',
    edit: ' · change a passage',
    insert_after: ' · insert',
    insert_before: ' · insert'
  };
  const text = (v: unknown) => (Array.isArray(v) ? v.join(v.length && String(v[0]).length < 30 ? ', ' : '\n\n') : String(v ?? ''));
  const LIMIT_LABELS = ['Won’t do · in the story (one per line, or “nothing”)', 'Never goes · at the table (one per line, or “nothing”)'];
  const next = $derived([...turns].reverse().find((t) => t.role === 'kyma')?.next ?? []);
  const unfocused = $derived(Object.keys(LABELS).filter((k) => !focus.includes(k)));
  const waiting = $derived(turns.flatMap((t) => t.proposals.filter((p) => p.state === 'waiting')));

  function keydown(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      send();
    }
  }
</script>

<div class="assist">
  {#if waiting.length}
    <div class="review">
      <span>{waiting.length} suggestion{waiting.length === 1 ? '' : 's'} waiting · nothing changes until you accept</span>
      {#if acceptAllOk}<button aria-label="Accept all suggestions" class="k-primary small" onclick={acceptAll}>Accept all</button>{/if}
    </div>
  {/if}

  <div class="log" bind:this={log} aria-live="polite">
    {#each turns as t (t.id)}
      {#if t.role === 'kyma'}
        <div class="turn kyma">
          <KymaMark />
          {#if t.content}<p class="prose">{t.content}</p>{/if}
          {#if t.voice?.model}
            <p class="voiced">{t.voice.model}{#if t.voice.setup_name} · {t.voice.setup_name}{/if}{#if t.voice.ms != null} · {(t.voice.ms / 1000).toFixed(1)} s{/if}{#if t.voice.asked_for} · asked for {t.voice.asked_for}{/if}</p>
          {/if}
          {#each t.proposals as p (p.id)}
            <div class="prop" class:done={p.state !== 'waiting'}>
              <div class="prop-head">
                <span class="field">{fieldName(p)}{OP_WORDS[p.op] ?? ''}</span>
                <span class="state">
                  {p.state === 'waiting' ? '' : p.state === 'rejected' ? 'set aside' : p.state === 'edited' ? 'accepted, with your edit' : 'accepted'}
                </span>
              </div>
              {#if p.state === 'waiting'}
                {#if (p.op === 'replace' || p.op === 'edit') && text(p.before).trim()}
                  <p class="before" title={p.op === 'edit' ? 'The passage this changes' : 'What it says now'}>{text(p.before)}</p>
                {:else if (p.op === 'insert_after' || p.op === 'insert_before') && text(p.before).trim()}
                  <p class="before anchor" title="The passage this goes next to">{p.op === 'insert_after' ? 'after' : 'before'}: {text(p.before)}</p>
                {:else if p.op === 'update' && isThing(p)}
                  <p class="before" title="What it says now">{thing(p.before)}</p>
                {/if}
                {#if isThing(p)}<p class="thing">{thing(p.after)}</p>{/if}
                {#each parts(p) as part, i}
                  {#if p.field === 'limits'}<span class="part-label">{LIMIT_LABELS[i]}</span>{/if}
                  <textarea
                    class="after"
                    rows={Math.min(10, Math.max(2, Math.ceil(part.length / 70)))}
                    value={edits[p.id]?.[i] ?? part}
                    use:draft={{ key: `proposal:${p.id}:${i}`, value: edits[p.id]?.[i] ?? part, base: part }}
                    oninput={(e) => edit(p, i, (e.currentTarget as HTMLTextAreaElement).value)}
                    aria-label="Kyma's suggestion for {fieldName(p)}; edit before accepting"
                  ></textarea>
                {/each}
                <div class="prop-acts">
                  <button aria-label="Set aside the suggestion for {fieldName(p)}" class="k-outline small" onclick={() => resolve(p, false)}>Set aside</button>
                  <button aria-label="Accept the suggestion for {fieldName(p)}" class="k-primary small" onclick={() => resolve(p, true)}>
                    {isEdited(p) ? 'Accept my edit' : 'Accept'}
                  </button>
                </div>
              {:else if p.state !== 'rejected'}
                <p class="after-done">{isThing(p) ? thing(p.after) : p.field === 'limits' ? parts(p).map((x, i) => `${i ? 'Never goes' : 'Won’t do'}: ${x || '—'}`).join('\n') : text(p.after)}</p>
              {/if}
            </div>
          {/each}
        </div>
      {:else}
        <div class="turn you"><p>{t.content}</p></div>
      {/if}
    {/each}
    {#if busy}<p class="thinking">Kyma is thinking…</p>{/if}
  </div>

  {#if error}
    <p class="error" role="alert">
      ✕ {error}
      {#if noModel}<a aria-label="Open Settings" href="/settings">Settings</a>{:else if turns.at(-1)?.role === 'you'}<button aria-label="Send again" class="retry" onclick={retry} disabled={busy}>Send again</button>{/if}
    </p>
  {/if}

  {#if next.length && !busy}
    <div class="next" aria-label="Kyma's ideas for what to say next">
      {#each next as n}<button aria-label="Say next: {n}" class="chip" onclick={() => (line = n)}>{n}</button>{/each}
    </div>
  {/if}

  <div class="about">
    <span class="about-l">About</span>
    {#each focus as k}
      <span class="chip on">{LABELS[k] ?? k}<button aria-label="Not about {LABELS[k] ?? k}" onclick={() => (focus = focus.filter((x) => x !== k))}>✕</button></span>
    {:else}
      <span class="about-any">anything</span>
    {/each}
    <select
      aria-label="Ask about a field"
      value=""
      onchange={(e) => {
        const v = (e.currentTarget as HTMLSelectElement).value;
        if (v) focus = [...focus, v];
        (e.currentTarget as HTMLSelectElement).value = '';
      }}
    >
      <option value="">+ field</option>
      {#each unfocused as k}<option value={k}>{LABELS[k]}</option>{/each}
    </select>
  </div>

  <div class="composer">
    <textarea aria-label="Message to Kyma"
      bind:value={line}
      use:draft={{ key: draftKey, value: line }}
      onkeydown={keydown}
      rows="2"
      placeholder={next[0] ? `e.g. ${next[0]}` : placeholder}
      disabled={busy}
    ></textarea>
    <button aria-label="Send to Kyma" class="k-primary" onclick={send} disabled={busy || (!line.trim() && !focus.length)}>Send</button>
  </div>
</div>

<style>
  .assist {
    display: flex;
    flex-direction: column;
    gap: 10px;
    height: 100%;
    min-height: 0;
  }
  .review {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    background: var(--raise);
    border: 1px solid var(--edge);
    border-radius: 10px;
    padding: 8px 12px;
    font-size: 13px;
  }
  .log {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 6px 2px;
  }
  .turn p {
    margin: 0;
    white-space: pre-wrap;
    line-height: 1.5;
  }
  .turn.you {
    align-self: flex-end;
    max-width: 80%;
    background: var(--raise);
    border-radius: 12px;
    padding: 8px 12px;
    font-size: 14.5px;
  }
  .turn.kyma {
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-width: 92%;
  }
  .turn p.voiced {
    margin: 0;
    font-size: 11px;
    color: var(--muted);
  }
  .prose {
    font-size: 15px;
  }
  .prop {
    border: 1.5px dashed var(--kyma);
    border-radius: 10px;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .prop.done {
    border-style: solid;
    border-color: var(--edge);
    opacity: 0.8;
  }
  .prop-head {
    display: flex;
    justify-content: space-between;
    font: 11px var(--mono);
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--kyma);
  }
  .state {
    color: var(--muted);
    text-transform: none;
    letter-spacing: 0;
  }
  .before {
    font-size: 13px;
    color: var(--muted);
    text-decoration: line-through;
    max-height: 5.5em;
    overflow: hidden;
  }
  .after,
  .composer textarea {
    width: 100%;
    font: inherit;
    font-size: 14px;
    line-height: 1.5;
    background: var(--bg);
    color: var(--ink);
    border: 1px solid var(--edge);
    border-radius: 8px;
    padding: 8px 10px;
    resize: vertical;
    box-sizing: border-box;
  }
  .after-done {
    font-size: 13.5px;
    color: var(--ink2);
    max-height: 7.5em;
    overflow: hidden;
  }
  .prop-acts {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .small {
    font-size: 13px;
    padding: 5px 12px;
  }
  .thinking {
    font: 12px var(--mono);
    color: var(--muted);
  }
  .error {
    margin: 0;
    color: var(--hostile);
    font-size: 13.5px;
  }
  .retry {
    margin-left: 6px;
    text-decoration: underline;
    color: inherit;
    font: inherit;
  }
  .error a {
    margin-left: 8px;
    color: var(--pc);
  }
  .composer {
    display: flex;
    gap: 8px;
    align-items: flex-end;
  }
  .composer textarea {
    flex: 1;
    resize: none;
  }
  .composer button {
    flex: none;
    font-size: 14px;
    padding: 8px 18px;
  }
  .next,
  .about {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .chip {
    font-size: 12.5px;
    border: 1px solid var(--edge);
    border-radius: 14px;
    padding: 3px 10px;
    color: var(--ink2);
    background: var(--bg);
    text-align: left;
  }
  .next .chip:hover {
    border-color: var(--kyma);
    color: var(--ink);
  }
  .chip.on {
    border-color: var(--kyma);
    color: var(--kyma);
    display: inline-flex;
    gap: 6px;
  }
  .about-l,
  .about-any {
    font: 11px var(--mono);
    color: var(--muted);
  }
  .about select {
    font: 11px var(--mono);
    color: var(--ink2);
    background: none;
    border: 1px dashed var(--edge);
    border-radius: 12px;
    padding: 2px 6px;
  }
  .part-label {
    font: 10.5px var(--mono);
    color: var(--muted);
  }
  .thing {
    margin: 0;
    white-space: pre-wrap;
    font-size: 14px;
    line-height: 1.5;
  }
</style>
