<script lang="ts">
  // The draft in the Reader's layout (Create handoff screen 2, left column):
  // a 2:3 portrait, name, tagline, tags, then labelled sections with their
  // provenance. Shared by the Workbench and the import check. On a draft with
  // `onedit` every field is edited where it reads (D-193): click it to type,
  // click away to keep; Details, Limits and the card's other fields open their
  // editor (`editor`) in place.
  import type { Snippet } from 'svelte';
  import { plainText } from '$lib/kyma/prose';
  import InPlace from './InPlace.svelte';
  import { cardBlocks } from '$lib/kyma/cardText';
  import type { CharacterFields, Draft, Limits, LimitAnswer, Provenance } from '$lib/kyma/create/contracts';
  import { PROVENANCE_MARK } from '$lib/kyma/create/contracts';
  import type { LorebookSummary } from '$lib/kyma/library';

  const {
    fields,
    provenance,
    portraitSrc = null,
    editable = false,
    imported = false,
    lorebook = null,
    authorLimits = null,
    portraitHot = false,
    onportrait,
    onwrite,
    onask,
    onedit,
    editor
  }: {
    fields: CharacterFields;
    provenance: Draft['provenance'];
    portraitSrc?: string | null;
    /** A draft (portrait drop, "Write it", "not answered yet"). */
    editable?: boolean;
    /** An import being checked: missing limits read "No consent declared". */
    imported?: boolean;
    lorebook?: LorebookSummary | null;
    authorLimits?: Limits | null;
    portraitHot?: boolean;
    onportrait?: () => void;
    onwrite?: (field: 'first_mes') => void;
    /** With Kyma: ask about these fields (shown beside each section of a draft). */
    onask?: (keys: string[]) => void;
    /** Edit in place: a text field's new value (tags and openings as lists). */
    onedit?: (key: keyof CharacterFields, value: unknown) => void;
    /** The editor for a group that isn't one text: Details, Limits, More. */
    editor?: Snippet<[string]>;
  } = $props();

  type TextKey = 'name' | 'tagline' | 'description' | 'personality' | 'scenario' | 'history' | 'mes_example' | 'system_prompt' | 'post_history_instructions' | 'creator_notes';
  const inPlace = $derived(!!onedit);
  let refs = $state<Record<string, ReturnType<typeof InPlace>>>({});
  /** The group whose editor is open here. */
  let group = $state('');

  /** Open a field or group for editing ("write" in To finish). */
  export function edit(key: string) {
    if (key === 'Details' || key === 'Limits' || key === 'More') group = key;
    else refs[key]?.open();
  }
  const greetings = $derived(fields.alternate_greetings);
  function setGreeting(i: number, v: string) {
    onedit?.('alternate_greetings', greetings.map((g, j) => (j === i ? v : g)));
  }
  const detailRows = $derived((fields.details ?? []).filter((d) => d.value.trim() && !d.gated));

  const name = $derived(fields.name.trim() || 'Untitled');
  const mark = (k: keyof CharacterFields) => {
    const p = provenance[k] as Provenance | undefined;
    return p ? PROVENANCE_MARK[p] : '';
  };
  const text = (t: string) => cardBlocks(t, name);
  const shown = (v: string, always: boolean) => !!v.trim() || always;

  const ROMAN = ['I', 'II', 'III', 'IV', 'V', 'VI', 'VII', 'VIII', 'IX', 'X', 'XI', 'XII'];
  const fill = (t: string) => t.replaceAll('{{char}}', name).replaceAll('{{user}}', 'you').trim();
  const scenes = $derived(
    [fields.first_mes, ...fields.alternate_greetings]
      .map((g, i) => ({ i, g }))
      .filter((x) => x.g.trim())
      .map((x, n) => ({ num: ROMAN[n] ?? String(n + 1), text: fill(x.g), first: x.i === 0 }))
  );
  const noFirst = $derived(!fields.first_mes.trim());

  const NCD = 'No consent declared';
  type Half = { h: string; items: string[]; state: 'list' | 'nothing' | 'none' | 'open' };
  function half(h: string, a: LimitAnswer | undefined, nothingLine: string): Half {
    if (a === 'nothing') return { h, items: [nothingLine], state: 'nothing' };
    if (Array.isArray(a) && a.length) return { h, items: a, state: 'list' };
    const l = fields.limits;
    if (l && !l.declared) return { h, items: [NCD], state: 'none' };
    if (editable && !imported) return { h, items: ['Not answered yet'], state: 'open' };
    return { h, items: [NCD], state: 'none' };
  }
  const halves = $derived([
    half('Won’t do · in the story', fields.limits?.wontDo, `Nothing. ${name} will go anywhere the story goes.`),
    half('Never goes · at the table', fields.limits?.neverGoes, `Nothing. Scenes with ${name} can go anywhere.`)
  ]);
  const limitsNote = $derived(
    authorLimits
      ? 'the author’s · locked'
      : fields.limits?.by === 'suggested'
        ? 'suggested by a player, not the author'
        : fields.limits?.declared
          ? 'written, not yet tagged'
          : imported
            ? 'not in card'
            : ''
  );
</script>

<div class="profile">
  <div class="head">
    {#if editable}
      <button
        class="portrait"
        class:empty={!portraitSrc}
        class:hot={portraitHot}
        onclick={onportrait}
        aria-label={portraitSrc ? `Change ${name}'s portrait` : 'Add a portrait'}
      >
        {#if portraitSrc}
          <img src={portraitSrc} alt="" />
        {:else}
          <span class="drop">Drop a portrait</span>
          <span class="drop-sub">2:3 · png, jpg, webp</span>
        {/if}
      </button>
    {:else}
      <div class="portrait" class:empty={!portraitSrc} aria-hidden="true">
        {#if portraitSrc}<img src={portraitSrc} alt="" />{:else}<span class="initial">{name[0]}</span>{/if}
      </div>
    {/if}
    <div class="ident">
      {#if inPlace}
        <InPlace bind:this={refs.name} id="field-name" label="Name" big multiline={false} placeholder="Untitled" value={fields.name} onchange={(v) => onedit?.('name', v)} />
        <div class="tagline"><InPlace bind:this={refs.tagline} id="field-tagline" label="Tagline" font="ui" multiline={false} placeholder="A few words under the name" value={fields.tagline} onchange={(v) => onedit?.('tagline', v)} /></div>
        <InPlace
          bind:this={refs.tags}
          id="field-tags"
          label="Tags"
          font="ui"
          multiline={false}
          placeholder="Tags, comma separated"
          value={fields.tags.join(', ')}
          onchange={(v) => onedit?.('tags', [...new Set(v.split(',').map((t) => t.trim()).filter(Boolean))])}
        >
          {#snippet view()}<div class="tags">{#each fields.tags as t}<span class="tag">{t}</span>{/each}</div>{/snippet}
        </InPlace>
        <div class="sec-head"><span class="k-label">Description</span><span class="prov">{fields.description.trim() ? mark('description') : 'required'}</span>{@render ask(['description'])}</div>
        {@render textField('description', 'Description', 'Who they are, in a few lines')}
      {:else}
      <h2 class="name" class:untitled={!fields.name.trim()}>{name}</h2>
      {#if fields.tagline.trim()}<div class="tagline">{fields.tagline}</div>{/if}
      {#if fields.tags.length}
        <div class="tags">{#each fields.tags as t}<span class="tag">{t}</span>{/each}</div>
      {/if}
      {#if fields.description.trim()}
        <div class="sec-head"><span class="k-label">Description</span><span class="prov">{mark('description')}</span>{@render ask(['description'])}</div>
        {@render blocks(text(fields.description))}
      {:else}
        <div class="sec-head"><span class="k-label">Description</span><span class="prov">required</span>{@render ask(['description'])}</div>
        <p class="missing">Not written yet.</p>
      {/if}
      {/if}
      {#if onask && editable}
        <div class="sec-head"><span class="k-label">Tagline &amp; tags</span>{@render ask(['tagline', 'tags'])}</div>
      {/if}
    </div>
  </div>

  {#if inPlace}
    <section>
      <div class="sec-head"><span class="k-label">Details</span><span class="prov">{fields.details?.some((d) => d.id === 'age' && d.value.trim()) ? '' : 'age required'}</span>{@render ask(['details'])}</div>
      {#if group === 'Details' && editor}
        {@render groupEditor('Details')}
      {:else}
        {@render opener('Details', 'Edit details', detailRows.length ? detailsView : undefined, 'Age, build and the fields your packs add.')}
      {/if}
    </section>
  {/if}

  {#each [['Personality', 'personality'], ['Scenario', 'scenario'], ['History', 'history'], ['Example dialogue', 'mes_example']] as const as [label, key]}
    {#if shown(fields[key], (!!onask && editable) || inPlace)}
      <section>
        <div class="sec-head"><span class="k-label">{label}</span><span class="prov">{mark(key)}</span>{@render ask([key])}</div>
        {#if inPlace}
          {@render textField(key, label, '', key === 'mes_example' ? 'mono' : 'prose')}
        {:else if fields[key].trim()}
          {@render blocks(text(fields[key]))}
        {:else}
          <p class="missing">Not written yet.</p>
        {/if}
      </section>
    {/if}
  {/each}

  <section>
    <div class="sec-head"><span class="k-label">Opening scenes</span><span class="prov">{mark('first_mes')}</span>{@render ask(['first_mes', 'alternate_greetings'])}</div>
    {#if inPlace}
      <div class="scenes">
        <div class="scene edit">
          <span class="num">I</span>
          <div class="excerpt"><InPlace bind:this={refs.first_mes} id="field-first_mes" label="First message" placeholder="How every session with them begins" value={fields.first_mes} onchange={(v) => onedit?.('first_mes', v)} /></div>
        </div>
        {#each greetings as g, i (i)}
          <div class="scene edit">
            <span class="num">{ROMAN[i + 1] ?? i + 2}</span>
            <div class="excerpt"><InPlace label="Opening {i + 2}" placeholder="Another way a session can open" value={g} onchange={(v) => setGreeting(i, v)} /></div>
            <button class="drop-x" aria-label="Remove opening {i + 2}" onclick={() => onedit?.('alternate_greetings', greetings.filter((_, j) => j !== i))}>✕</button>
          </div>
        {/each}
        <button aria-label="Add another opening" class="add" onclick={() => onedit?.('alternate_greetings', [...greetings, ''])}>+ another opening</button>
      </div>
    {:else if noFirst}
      <div class="empty-box">
        {#if fields.alternate_greetings.some((g) => g.trim())}
          <p>The card’s first message is empty. {fields.alternate_greetings.length === 1 ? 'One alternate greeting came' : `${fields.alternate_greetings.length} alternate greetings came`} with it.</p>
        {:else}
          <p>No first message yet. This is how every session with {name} will begin.</p>
        {/if}
        {#if editable && onwrite}
          <button aria-label="Write the first message" class="box-btn" onclick={() => onwrite('first_mes')}>✎ Write it</button>
        {/if}
      </div>
    {/if}
    {#if scenes.length && !inPlace}
      <div class="scenes">
        {#each scenes as sc}
          <div class="scene">
            <span class="num">{sc.num}</span>
            <span class="excerpt">{plainText(sc.text)}</span>
          </div>
        {/each}
      </div>
    {/if}
  </section>

  <section>
    <div class="sec-head"><span class="k-label">Limits</span><span class="prov">{limitsNote}</span>{@render ask(['limits'])}</div>
    {#if inPlace && group === 'Limits' && editor}
      {@render groupEditor('Limits')}
    {:else if inPlace}
      {@render opener('Limits', 'Edit limits', limitsView)}
    {:else}
    {@render limitsView()}
    {/if}
  </section>

  {#snippet limitsView()}
    {#each halves as hf}
      <div class="half">
        <span class="half-h">{hf.h}</span>
        {#if hf.state === 'list'}
          <ul>{#each hf.items as it}<li>{it}</li>{/each}</ul>
        {:else}
          <p class:muted={hf.state !== 'nothing'}>{hf.items[0]}</p>
        {/if}
      </div>
    {/each}
  {/snippet}

  {#each [['System prompt', 'system_prompt'], ['After the chat (post-history instructions)', 'post_history_instructions'], ['Creator’s notes', 'creator_notes']] as const as [label, key]}
    {#if shown(fields[key], (!!onask && editable) || inPlace)}
      <section>
        <div class="sec-head"><span class="k-label">{label}</span><span class="prov">{mark(key)}</span>{@render ask([key])}</div>
        {#if inPlace}
          {@render textField(key, label, '', 'mono')}
        {:else if fields[key].trim()}
          {@render blocks(text(fields[key]))}
        {:else}
          <p class="missing">Not written yet.</p>
        {/if}
      </section>
    {/if}
  {/each}

  {#if inPlace && editor}
    <section>
      {#if group === 'More'}
        <div class="sec-head"><span class="k-label">More card fields</span></div>
        {@render groupEditor('More')}
      {:else}
        <button aria-label="Edit creator, version and the card's other fields" class="more" onclick={() => (group = 'More')}>✎ Creator, version and the card’s other fields</button>
      {/if}
    </section>
  {/if}

  {#if fields.uses.length && !inPlace}
    <section>
      <div class="sec-head"><span class="k-label">Pulled in</span><span class="prov">◇ inspire</span></div>
      <p class="uses">
        {#each fields.uses as u, i}<span class="use">◉ {u.name}</span>{i < fields.uses.length - 1 ? ' ' : ''}{/each}
      </p>
      <p class="hint">Mood and style only. Nothing is linked.</p>
    </section>
  {/if}

  {#if lorebook}
    <section>
      <div class="sec-head"><span class="k-label">Lore</span><span class="prov">↧ verbatim</span></div>
      <p class="lore">
        ◇ {lorebook.entries} lorebook {lorebook.entries === 1 ? 'entry' : 'entries'}{lorebook.name ? `, “${lorebook.name}”` : ''}, kept
        exactly as written.
      </p>
    </section>
  {/if}
</div>

{#snippet textField(key: TextKey, label: string, ph: string, font: 'prose' | 'mono' = 'prose')}
  <InPlace bind:this={refs[key]} id="field-{key}" {label} {font} placeholder={ph} value={fields[key]} onchange={(v) => onedit?.(key, v)}>
    {#snippet view()}{@render blocks(text(fields[key]))}{/snippet}
  </InPlace>
{/snippet}

{#snippet opener(g: string, label: string, view: Snippet | undefined, emptyLine = 'Not answered yet.')}
  <div
    class="opener"
    role="button"
    tabindex="0"
    aria-label={label}
    title="Click to edit"
    onclick={() => (group = g)}
    onkeydown={(e) => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        group = g;
      }
    }}
  >
    {#if view}{@render view()}{:else}<p class="missing">{emptyLine}</p>{/if}
  </div>
{/snippet}

{#snippet groupEditor(g: string)}
  <div class="group-edit">
    {@render editor?.(g)}
    <button aria-label="Done with the other fields" class="done" onclick={() => (group = '')}>Done</button>
  </div>
{/snippet}

{#snippet detailsView()}
  <dl class="kv">{#each detailRows as d (d.id)}<dt>{d.label}</dt><dd>{d.value}</dd>{/each}</dl>
{/snippet}

{#snippet ask(keys: string[])}
  {#if onask && editable}
    <button class="ask" onclick={() => onask(keys)} aria-label="Ask Kyma about {keys.join(', ')}">◇ Ask Kyma</button>
  {/if}
{/snippet}

{#snippet blocks(list: ReturnType<typeof cardBlocks>)}
  <div class="card-text">
    {#each list as b, i (i)}
      {#if b.t === 'h'}
        <h3 class="sub-h">{b.text}</h3>
      {:else if b.t === 'p'}
        <p>{@html b.html}</p>
      {:else if b.t === 'note'}
        <p class="note"><span class="note-tag">For the model</span> {@html b.html}</p>
      {:else if b.t === 'chips'}
        <div class="chips">
          {#if b.label}<span class="chips-label">{b.label}</span>{/if}
          {#each b.items as it}<span class="chip">{it}</span>{/each}
        </div>
      {:else if b.t === 'kv'}
        <dl class="kv">{#each b.rows as [k, v]}<dt>{k}</dt><dd>{@html v}</dd>{/each}</dl>
      {:else if b.t === 'list'}
        <ul>{#each b.items as it}<li>{@html it}</li>{/each}</ul>
      {:else}
        <hr />
      {/if}
    {/each}
  </div>
{/snippet}

<style>
  .opener {
    cursor: text;
    border-radius: 6px;
    margin: -4px -8px;
    padding: 4px 8px;
  }
  .opener:hover,
  .opener:focus-visible {
    background: var(--raise);
    outline: none;
    box-shadow: inset 0 0 0 1px var(--edge);
  }
  .group-edit {
    display: flex;
    flex-direction: column;
    gap: 10px;
    border: 1px solid var(--kyma);
    border-radius: 8px;
    padding: 10px 12px;
  }
  .done {
    align-self: flex-end;
    font-size: 13px;
    font-weight: 600;
    padding: 4px 12px;
    border-radius: 9px;
    border: 1px solid var(--edge);
    color: var(--ink2);
  }
  .more,
  .add {
    align-self: flex-start;
    font-size: 13px;
    color: var(--ink2);
    text-decoration: underline dotted;
  }
  .scene.edit {
    align-items: flex-start;
  }
  .scene.edit .excerpt {
    flex: 1;
    min-width: 0;
  }
  .drop-x {
    color: var(--muted);
    font-size: 13px;
    padding: 2px 6px;
  }
  .profile {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  .head {
    display: flex;
    gap: 20px;
    align-items: flex-start;
  }
  .portrait {
    width: 150px;
    height: 225px;
    flex: none;
    border-radius: 8px;
    border: 1.5px solid var(--edge) !important;
    background: var(--raise) !important;
    display: flex !important;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    overflow: hidden;
    text-align: center !important;
  }
  .portrait.empty {
    border-style: dashed !important;
  }
  .portrait.hot {
    border-color: var(--pc) !important;
    background: var(--panel) !important;
  }
  .portrait img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    object-position: center top;
  }
  .drop {
    font: 15px var(--prose);
    color: var(--ink2);
  }
  .drop-sub {
    font: 10.5px var(--mono);
    color: var(--muted);
  }
  .initial {
    font: 64px var(--prose);
    color: var(--muted);
  }
  .ident {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .name {
    margin: 0;
    font: 400 36px/1.1 var(--prose);
    overflow-wrap: anywhere;
  }
  .name.untitled {
    color: var(--muted);
    font-style: italic;
  }
  .tagline {
    font: italic 16px var(--prose);
    color: var(--ink2);
  }
  .tags {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .tag {
    font-size: 12px;
    border: 1px solid var(--edge);
    border-radius: 999px;
    padding: 1px 9px;
    color: var(--ink2);
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .sec-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 10px;
    margin-top: 4px;
  }
  .prov {
    font: 10.5px var(--mono);
    color: var(--muted);
  }
  .card-text {
    font: 15.5px/1.55 var(--prose);
  }
  .card-text :global(p) {
    margin: 0;
  }
  .card-text :global(p + p) {
    margin-top: 0.6em;
  }
  .card-text :global(.sub-h) {
    font: 700 14px var(--ui);
    margin: 0.6em 0 0.2em;
  }
  .card-text :global(.note) {
    color: var(--ink2);
    font-size: 14px;
  }
  .card-text :global(.note-tag) {
    font: 10px var(--mono);
    letter-spacing: 0.1em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .card-text :global(.chips) {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin: 4px 0;
  }
  .card-text :global(.chip) {
    font: 12.5px var(--ui);
    border: 1px solid var(--edge);
    border-radius: 999px;
    padding: 1px 8px;
  }
  .card-text :global(.kv) {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: 2px 12px;
    margin: 4px 0;
  }
  .card-text :global(dt) {
    font: 700 13px var(--ui);
  }
  .card-text :global(dd) {
    margin: 0;
  }
  .missing,
  .muted {
    margin: 0;
    font: italic 15px var(--prose);
    color: var(--muted);
  }
  .empty-box {
    border: 1.5px dashed var(--edge);
    border-radius: 10px;
    padding: 18px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    text-align: center;
  }
  .empty-box p {
    margin: 0;
    font: italic 15px/1.5 var(--prose);
    color: var(--ink2);
  }
  .box-btn {
    padding: 5px 12px !important;
    border-radius: 7px;
    border: 1.5px solid var(--edge) !important;
    font-size: 13px;
    font-weight: 700;
  }
  .scenes {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .scene {
    display: flex;
    gap: 10px;
    font: 14.5px/1.5 var(--prose);
  }
  .num {
    flex: none;
    width: 26px;
    font: 11px var(--mono);
    color: var(--muted);
    padding-top: 3px;
  }
  .excerpt {
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .half {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .half-h {
    font-size: 12.5px;
    font-weight: 700;
    color: var(--ink2);
  }
  .half ul {
    margin: 0;
    padding-left: 18px;
    font: 15px/1.5 var(--prose);
  }
  .half p {
    margin: 0;
    font: 15px/1.5 var(--prose);
  }
  .half p.muted {
    font-style: italic;
  }
  .uses {
    margin: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .use {
    font-size: 13px;
    border: 1.5px solid var(--kyma);
    border-radius: 999px;
    padding: 1px 9px;
  }
  .hint {
    margin: 0;
    font-size: 12px;
    color: var(--muted);
  }
  .lore {
    margin: 0;
    font-size: 13.5px;
    color: var(--ink2);
  }
  .sec-head .prov {
    margin-left: auto;
  }
  .ask {
    margin-left: 6px;
    font-size: 12px;
    font-weight: 600;
    color: var(--kyma);
    white-space: nowrap;
  }
  .ask:hover {
    text-decoration: underline;
  }
</style>
