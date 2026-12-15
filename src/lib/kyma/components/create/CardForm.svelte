<script lang="ts">
  // By hand (Create handoff screen 2, frame 1h): every card field in
  // collapsible groups, with provenance under each one. Any edit marks the
  // field ✎ authored. "◇ Ask Kyma" on a field opens With Kyma about it.
  // Name, description and age are required.
  import type { Snippet } from 'svelte';
  import { draft as keep, getDraftScope } from '$lib/kyma/drafts';
  import type { CharacterFields, Detail, Draft, FieldDef, FieldDefs, LimitAnswer, Limits, FieldKey, Provenance } from '$lib/kyma/create/contracts';
  import { PROVENANCE_MARK, ageYears, applies, partsPresent } from '$lib/kyma/create/contracts';

  let {
    fields = $bindable(),
    provenance = $bindable(),
    lorebook = null,
    authorLimits = null,
    keptKeys = [],
    portraitLabel = '',
    defs = null,
    only = '',
    onportrait,
    onchange,
    onask
  }: {
    fields: CharacterFields;
    provenance: Draft['provenance'];
    lorebook?: Draft['lorebook'];
    authorLimits?: Limits | null;
    keptKeys?: string[];
    portraitLabel?: string;
    /** The fields on offer: Kyma's canonical ones and each loaded pack's (D-189). */
    defs?: FieldDefs | null;
    /** One group's rows alone, opened in place on the profile (D-193): Details, Limits or More (Advanced). */
    only?: '' | 'Details' | 'Limits' | 'More';
    onportrait?: () => void;
    onchange: () => void;
    /** Ask Kyma about this field (opens With Kyma). */
    onask?: (key: FieldKey) => void;
  } = $props();

  /** Fields Kyma can suggest (src-tauri/src/assist.rs FIELDS, plus limits). */
  const ASKABLE = new Set<string>(['name', 'tagline', 'description', 'personality', 'scenario', 'first_mes', 'alternate_greetings', 'mes_example', 'history', 'tags', 'creator_notes', 'system_prompt', 'post_history_instructions', 'limits']);

  let open = $state<Record<string, boolean>>({ Essentials: true, Details: true, Voice: true, Limits: true, Lore: true, Advanced: false });

  // ── details (D-189) ──
  // Canonical fields every character has (Age required), the fields loaded
  // packs declare, and your own. Answers are kept as you write them. A gated
  // pack's fields show only with gated content on and an age of 18 or over.
  const details = $derived(fields.details ?? []);
  const valueOf = (id: string) => details.find((d) => d.id === id)?.value ?? '';
  function setDetail(def: Pick<FieldDef, 'id' | 'label'> & Partial<FieldDef>, value: string) {
    const next: Detail = {
      id: def.id,
      label: def.label,
      value,
      family: def.family ?? null,
      gated: !!def.gated,
      part: def.part ?? null,
      attr: def.attr ?? null
    };
    const list = [...details];
    const i = list.findIndex((d) => d.id === def.id);
    if (i >= 0) list[i] = { ...list[i], ...next, label: list[i].id.startsWith('own.') ? list[i].label : next.label };
    else list.push(next);
    fields.details = list;
    touch('details');
  }
  function dropDetail(id: string) {
    fields.details = details.filter((d) => d.id !== id);
    touch('details');
  }
  const years = $derived(ageYears(details));
  const adult = $derived(years !== null && years >= 18);
  const canonicalDefs = $derived(defs?.canonical ?? []);
  // A field about anatomy shows only where the card's answers give that part (Lab item 7).
  const present = $derived(partsPresent(defs?.packs ?? [], details));
  const packDefs = $derived((defs?.packs ?? []).filter((f) => (!f.gated || (defs?.adult_ok && adult)) && applies(f, present)));
  const heldGated = $derived(!!defs?.adult_ok && !adult && (defs?.packs ?? []).some((f) => f.gated));
  const packSources = $derived([...new Set(packDefs.map((f) => f.source))]);
  const known = $derived(new Set([...canonicalDefs, ...(defs?.packs ?? [])].map((f) => f.id)));
  /** Your own fields, and answers from packs not loaded now (kept as they are; gated ones stay out of sight). */
  const own = $derived(details.filter((d) => d.id.startsWith('own.')));
  const elsewhere = $derived(details.filter((d) => !d.id.startsWith('own.') && !known.has(d.id) && !(d.gated && !(defs?.adult_ok && adult))));
  let ownLabel = $state('');
  function addOwn() {
    const label = ownLabel.trim();
    if (!label) return;
    const slug = label.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '_').replace(/^_+|_+$/g, '');
    const id = `own.${slug}`;
    if (!details.some((d) => d.id === id)) setDetail({ id, label }, '');
    ownLabel = '';
  }
  const ageNote = $derived(
    !valueOf('age').trim() ? 'Required. Adult means 18 or over.' : years === null ? 'No single number here, so Kyma treats them as not adult.' : adult ? 'Adult (18 or over).' : 'Under 18.'
  );

  function touch(k: FieldKey) {
    provenance[k] = 'authored';
    onchange();
  }
  const mark = (k: FieldKey) => {
    const p = provenance[k] as Provenance | undefined;
    return p ? PROVENANCE_MARK[p] : '';
  };

  /** Grow a textarea with its text. */
  function autosize(el: HTMLTextAreaElement) {
    const fit = () => {
      el.style.height = 'auto';
      el.style.height = `${el.scrollHeight + 3}px`;
    };
    fit();
    el.addEventListener('input', fit);
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    return { destroy: () => ro.disconnect() };
  }

  // ── tags ──
  let tagDraft = $state('');
  function addTags() {
    const parts = tagDraft.split(',').map((t) => t.trim()).filter(Boolean);
    if (!parts.length) return;
    fields.tags = [...fields.tags, ...parts.filter((p) => !fields.tags.includes(p))];
    tagDraft = '';
    touch('tags');
  }
  function dropTag(t: string) {
    fields.tags = fields.tags.filter((x) => x !== t);
    touch('tags');
  }

  // ── greetings ──
  function addGreeting() {
    fields.alternate_greetings = [...fields.alternate_greetings, ''];
    touch('alternate_greetings');
  }
  function dropGreeting(i: number) {
    fields.alternate_greetings = fields.alternate_greetings.filter((_, j) => j !== i);
    touch('alternate_greetings');
  }

  // ── limits ──
  type Half = 'wontDo' | 'neverGoes';
  let limitDraft = $state<Record<Half, string>>({ wontDo: '', neverGoes: '' });
  const scope = getDraftScope();
  const limitKey = (h: Half) => {
    const s = scope?.();
    return s ? `${s}:limit:${h}` : null;
  };
  const ensure = (): Limits => (fields.limits ??= { wontDo: null, neverGoes: null, declared: true, by: 'author' });
  const items = (a: LimitAnswer | undefined) => (Array.isArray(a) ? a : []);
  const locked = (h: Half, item: string) => items(authorLimits?.[h]).includes(item);

  /** Free text splits into separate phrases on commas, semicolons and " and ". */
  function addLimit(h: Half) {
    const parts = limitDraft[h].split(/,|;|\band\b/i).map((x) => x.trim().replace(/\.$/, '')).filter(Boolean);
    if (!parts.length) return;
    const l = ensure();
    const have = items(l[h]);
    l[h] = [...have, ...parts.filter((p) => !have.includes(p))];
    l.declared = true;
    limitDraft[h] = '';
    touch('limits');
  }
  function dropLimit(h: Half, item: string) {
    const l = ensure();
    const left = items(l[h]).filter((x) => x !== item);
    l[h] = left.length ? left : null;
    touch('limits');
  }
  function setNothing(h: Half, on: boolean) {
    const l = ensure();
    l[h] = on ? 'nothing' : null;
    l.declared = true;
    touch('limits');
  }
  function skipBoth() {
    fields.limits = { wontDo: null, neverGoes: null, declared: false, by: 'author' };
    touch('limits');
  }
  const answered = $derived(!!fields.limits && (fields.limits.wontDo !== null || fields.limits.neverGoes !== null));
  const limitsCount = $derived(answered ? 'answered' : fields.limits && !fields.limits.declared ? 'skipped' : 'not answered');

  type Text = 'name' | 'description' | 'personality' | 'scenario' | 'first_mes' | 'mes_example' | 'system_prompt'
    | 'post_history_instructions' | 'creator' | 'creator_notes' | 'character_version' | 'tagline' | 'history';
</script>

{#snippet group(h: string, d: string, count: string, body: Snippet)}
  {#if only}
    {#if only === h || (only === 'More' && h === 'Advanced')}<div class="rows">{@render body()}</div>{/if}
  {:else}
  <section class="group">
    <button aria-label="{h} section" class="group-h" aria-expanded={open[h]} onclick={() => (open[h] = !open[h])}>
      <span class="arrow" aria-hidden="true">{open[h] ? '▾' : '▸'}</span>
      <b>{h}</b>
      <span class="group-d">{d}</span>
      <span class="group-count">{count}</span>
    </button>
    {#if open[h]}<div class="rows">{@render body()}</div>{/if}
  </section>
  {/if}
{/snippet}

{#snippet row(label: string, req: string, key: FieldKey | null, under: string, control: Snippet)}
  <div class="row">
    <div class="label">
      <span>{label}</span>
      {#if req}<span class="req">{req}</span>{/if}
      {#if key && onask && ASKABLE.has(key)}<button aria-label="Ask Kyma about {label.toLowerCase()}" class="ask" title="Ask Kyma about {label.toLowerCase()}" onclick={() => onask(key)}>◇ Ask Kyma</button>{/if}
    </div>
    <div class="control">
      {@render control()}
      <div class="under">{key ? mark(key) : ''}{under ? (key && mark(key) ? ' · ' : '') + under : ''}</div>
    </div>
  </div>
{/snippet}

{#snippet line(key: Text, ph: string, font = 'prose')}
  <input
    id="field-{key}"
    class="field {font}"
    class:empty={!fields[key].trim()}
    bind:value={fields[key]}
    oninput={() => touch(key)}
    placeholder={ph}
    aria-label={key}
  />
{/snippet}

{#snippet area(key: Text, ph: string, font = 'prose')}
  <textarea aria-label={key.replaceAll('_', ' ')}
    id="field-{key}"
    class="field {font}"
    class:empty={!fields[key].trim()}
    rows={key === 'description' ? 3 : 1}
    bind:value={fields[key]}
    oninput={() => touch(key)}
    placeholder={ph}
    use:autosize
  ></textarea>
{/snippet}

{#snippet limitHalf(h: Half, ask: string, nothingLabel: string)}
  {@const a = fields.limits?.[h] ?? null}
  <div class="limit">
    <div class="limit-chips">
      {#if a === 'nothing'}
        <span class="lchip solid">{nothingLabel}<button aria-label="Clear" onclick={() => setNothing(h, false)}>✕</button></span>
      {:else}
        {#each items(a) as it (it)}
          <span class="lchip solid">
            {it}
            {#if locked(h, it)}<span class="lock" title="The author’s; it can be added to, not removed">locked</span>
            {:else}<button aria-label="Remove {it}" onclick={() => dropLimit(h, it)}>✕</button>{/if}
          </span>
        {/each}
        {#if !items(a).length}
          <button aria-label="{h}: {nothingLabel}" class="lchip" onclick={() => setNothing(h, true)}>{nothingLabel}</button>
        {/if}
      {/if}
    </div>
    {#if a !== 'nothing'}
      <input
        class="field ui"
        class:empty={!limitDraft[h]}
        bind:value={limitDraft[h]}
        use:keep={{ key: limitKey(h), value: limitDraft[h] }}
        placeholder={ask}
        aria-label={ask}
        onkeydown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            addLimit(h);
          }
        }}
        onblur={() => addLimit(h)}
      />
    {/if}
  </div>
{/snippet}

{#snippet detailInput(f: FieldDef)}
  {@const v = valueOf(f.id)}
  <input
    id="field-detail-{f.id}"
    class="field prose"
    class:empty={!v.trim()}
    value={v}
    inputmode={f.kind === 'number' ? 'decimal' : undefined}
    list={f.values.length ? `vals-${f.id}` : undefined}
    placeholder={f.unit ? f.unit : f.values.length ? f.values.join(', ') : ''}
    aria-label={f.label}
    oninput={(e) => setDetail(f, e.currentTarget.value)}
  />
  {#if f.values.length}
    <datalist id="vals-{f.id}">{#each f.values as x (x)}<option value={x}></option>{/each}</datalist>
  {/if}
{/snippet}

<div class="form">
  {#snippet essentials()}
    {#snippet nameC()}{@render line('name', 'What are they called?')}{/snippet}
    {@render row('Name', 'required', 'name', '', nameC)}
    {#snippet descC()}{@render area('description', 'Who they are, in a few lines')}{/snippet}
    {@render row('Description', 'required', 'description', '', descC)}
    {#snippet portraitC()}
      <button aria-label="Portrait" class="field ui pick" class:empty={!portraitLabel} onclick={onportrait}>{portraitLabel || 'Drop an image, or choose one'}</button>
    {/snippet}
    {@render row('Portrait', '', null, '2:3 · png, jpg, webp', portraitC)}
    {#snippet tagC()}{@render line('tagline', 'A few words under the name')}{/snippet}
    {@render row('Tagline', '', 'tagline', 'Kyma only · exported under extensions.kyma', tagC)}
    {#snippet tagsC()}
      <div class="field ui tags-field" class:empty={!fields.tags.length && !tagDraft}>
        {#each fields.tags as t (t)}
          <span class="tchip">{t}<button aria-label="Remove tag {t}" onclick={() => dropTag(t)}>✕</button></span>
        {/each}
        <input
          bind:value={tagDraft}
          placeholder={fields.tags.length ? 'add' : 'coastal, wry… (Enter or comma adds)'}
          aria-label="Add tags"
          onkeydown={(e) => {
            if (e.key === 'Enter' || e.key === ',') {
              e.preventDefault();
              addTags();
            } else if (e.key === 'Backspace' && !tagDraft && fields.tags.length) dropTag(fields.tags[fields.tags.length - 1]);
          }}
          onblur={addTags}
        />
      </div>
    {/snippet}
    {@render row('Tags', '', 'tags', '', tagsC)}
  {/snippet}
  {@render group('Essentials', 'all a character needs to exist', '2 required', essentials)}

  {#snippet detailsBody()}
    {#if onask}<button aria-label="Ask Kyma to fill in the details from the card" class="ask limits-ask" onclick={() => onask('details')}>◇ Ask Kyma to fill these in from the card</button>{/if}
    {#each canonicalDefs as f (f.id)}
      {#snippet c()}{@render detailInput(f)}{/snippet}
      {@render row(f.label, f.required ? 'required' : '', null, f.id === 'age' ? ageNote : (f.help ?? ''), c)}
    {/each}
    {#each packSources as src (src)}
      <div class="sub-h">From {src}</div>
      {#each packDefs.filter((f) => f.source === src) as f (f.id)}
        {#snippet c()}{@render detailInput(f)}{/snippet}
        {@render row(f.label, '', null, [f.help ?? '', f.gated ? 'gated' : ''].filter(Boolean).join(' · '), c)}
      {/each}
    {/each}
    {#if heldGated}
      <p class="sub-note">Fields from gated packs appear here once Age is 18 or over.</p>
    {/if}
    {#each elsewhere as d (d.id)}
      {#snippet c()}
        <input class="field prose" value={d.value} aria-label={d.label} oninput={(e) => setDetail(d, e.currentTarget.value)} />
      {/snippet}
      {@render row(d.label, '', null, 'from a pack not loaded now · kept as is', c)}
    {/each}
    {#each own as d (d.id)}
      {#snippet c()}
        <div class="own">
          <input class="field prose" class:empty={!d.value.trim()} value={d.value} placeholder="Your answer" aria-label={d.label} oninput={(e) => setDetail(d, e.currentTarget.value)} />
          <button class="mini-x" aria-label="Remove {d.label}" onclick={() => dropDetail(d.id)}>✕</button>
        </div>
      {/snippet}
      {@render row(d.label, '', null, 'your own field', c)}
    {/each}
    {#snippet addC()}
      <input
        class="field ui"
        class:empty={!ownLabel}
        bind:value={ownLabel}
        placeholder="Name a field of your own (Enter adds)"
        aria-label="Add a field of your own"
        onkeydown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            addOwn();
          }
        }}
      />
    {/snippet}
    {@render row('Add a field', '', null, 'any label; Kyma keeps your words and reads them like the description', addC)}
  {/snippet}
  {@render group('Details', 'age, build and the fields your packs add', '1 required', detailsBody)}

  {#snippet voice()}
    {#snippet persC()}{@render area('personality', 'How they think and act')}{/snippet}
    {@render row('Personality', '', 'personality', '', persC)}
    {#snippet histC()}{@render area('history', 'What happened to them before the story starts')}{/snippet}
    {@render row('History', '', 'history', 'Kyma only · exported under extensions.kyma', histC)}
    {#snippet scenC()}{@render area('scenario', 'Where and when sessions with them usually start')}{/snippet}
    {@render row('Scenario', '', 'scenario', '', scenC)}
    {#snippet firstC()}
      <textarea aria-label="First message"
        id="field-first_mes"
        class="field prose"
        class:empty={!fields.first_mes.trim()}
        rows="3"
        bind:value={fields.first_mes}
        oninput={() => touch('first_mes')}
        placeholder="How every session with them begins"
        use:autosize
      ></textarea>
      {#each fields.alternate_greetings as _, i}
        <div class="alt">
          <span class="alt-n">alt {i + 1}</span>
          <textarea aria-label="Alternate greeting {i + 1}"
            class="field prose"
            class:empty={!fields.alternate_greetings[i].trim()}
            rows="2"
            bind:value={fields.alternate_greetings[i]}
            oninput={() => touch('alternate_greetings')}
            placeholder="Another way a session can open"
            use:autosize
          ></textarea>
          <button class="alt-x" aria-label="Remove alternate greeting {i + 1}" onclick={() => dropGreeting(i)}>✕</button>
        </div>
      {/each}
      <button aria-label="Add an alternate greeting" class="add" onclick={addGreeting}>+ alternate greeting</button>
    {/snippet}
    {@render row('First message', '', 'first_mes', '', firstC)}
    {#snippet exC()}{@render area('mes_example', 'A few lines in their voice', 'mono')}{/snippet}
    {@render row('Example dialogue', '', 'mes_example', '', exC)}
  {/snippet}
  {@render group('Voice', 'how they talk and how scenes open', 'personality · scenario · greetings · examples', voice)}

  {#snippet limits()}
    <span id="limits-anchor" tabindex="-1" class="anchor"></span>
    {#if onask}<button aria-label="Ask Kyma to help with limits" class="ask limits-ask" onclick={() => onask('limits')}>◇ Ask Kyma to help with limits</button>{/if}
    {#snippet wontC()}{@render limitHalf('wontDo', 'In the story: what would they never do?', 'Nothing, they’d do anything')}{/snippet}
    {@render row('Won’t do', '', null, 'in the story', wontC)}
    {#snippet neverC()}{@render limitHalf('neverGoes', 'At the table: where should scenes with them never go?', 'Nothing, anywhere’s fine')}{/snippet}
    {@render row('Never goes', '', null, 'at the table', neverC)}
    <p class="limits-foot">
      Either can be “nothing”. Both can be skipped. Phrases are kept as you wrote them; Kyma reads them into consent tags once
      its assistant is built.
      {#if authorLimits}The author’s limits are locked: you can add to them, not remove them.{/if}
      {#if !(fields.limits && !fields.limits.declared) && !authorLimits}
        <button aria-label="Skip both limits for now" class="skip" onclick={skipBoth}>Skip both for now</button>
      {/if}
    </p>
  {/snippet}
  {@render group('Limits', 'what they won’t do, and where scenes never go · optional', limitsCount, limits)}

  {#snippet lore()}
    {#snippet loreC()}
      <div class="field ui static" class:empty={!lorebook}>
        {#if lorebook}
          {lorebook.entries} {lorebook.entries === 1 ? 'entry' : 'entries'}{lorebook.name ? ` · “${lorebook.name}”` : ''} · kept exactly as written
        {:else}
          No lorebook. Writing entries by hand comes with compile.
        {/if}
      </div>
    {/snippet}
    {@render row('Lorebook', '', null, lorebook ? 'Compile comes later' : '', loreC)}
  {/snippet}
  {@render group('Lore', 'lorebook entries that travel with them', lorebook ? `${lorebook.entries} entries · verbatim` : '0 entries', lore)}

  {#snippet advanced()}
    {#snippet sysC()}{@render area('system_prompt', 'Leave empty to use Kyma’s default', 'mono')}{/snippet}
    {@render row('System prompt', '', 'system_prompt', '', sysC)}
    {#snippet phiC()}{@render area('post_history_instructions', 'Sent after the chat history. Off unless filled in', 'mono')}{/snippet}
    {@render row('Post-history', '', 'post_history_instructions', '', phiC)}
    {#snippet creatorC()}{@render line('creator', 'Who made this card', 'ui')}{/snippet}
    {@render row('Creator', '', 'creator', 'a claim, not a verified identity', creatorC)}
    {#snippet notesC()}{@render area('creator_notes', 'Notes for other people using this card')}{/snippet}
    {@render row('Creator notes', '', 'creator_notes', '', notesC)}
    {#snippet verC()}{@render line('character_version', '1.0', 'ui')}{/snippet}
    {@render row('Card version', '', 'character_version', '', verC)}
    {#if keptKeys.length}
      {#snippet keptC()}
        <div class="field ui static">{keptKeys.join(' · ')}</div>
      {/snippet}
      {@render row('Kept as written', '', null, 'fields this form doesn’t show travel unchanged', keptC)}
    {/if}
  {/snippet}
  {@render group('Advanced', 'system prompt · post-history · creator · creator notes', '', advanced)}
</div>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .group {
    border-bottom: 1px solid var(--line);
    padding-bottom: 8px;
  }
  .group-h {
    width: 100%;
    display: flex !important;
    align-items: baseline;
    gap: 10px;
    padding: 12px 0 8px !important;
  }
  .group-h b {
    font-size: 16px;
  }
  .arrow {
    width: 12px;
    color: var(--muted);
  }
  .group-d {
    font-size: 12.5px;
    color: var(--ink2);
  }
  .group-count {
    margin-left: auto;
    font: 10.5px var(--mono);
    color: var(--muted);
  }
  .rows {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 4px 0 8px;
  }
  .row {
    display: grid;
    grid-template-columns: 150px minmax(0, 1fr);
    gap: 18px;
  }
  .label {
    display: flex;
    flex-direction: column;
    padding-top: 9px;
    font-size: 13.5px;
    font-weight: 700;
  }
  .req {
    font: 400 10.5px var(--mono);
    color: var(--muted);
  }
  .control {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .under {
    font: 10.5px var(--mono);
    color: var(--muted);
    min-height: 13px;
  }
  .sub-h {
    font: 600 11px var(--mono);
    color: var(--ink2);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    margin-top: 6px;
  }
  .sub-note {
    margin: 0;
    font: 12px var(--mono);
    color: var(--muted);
  }
  .own {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .mini-x {
    border: none;
    background: none;
    color: var(--muted);
    cursor: pointer;
    padding: 4px 6px;
  }
  .field {
    width: 100%;
    min-height: 40px;
    padding: 8px 12px;
    border-radius: 8px;
    border: 1.5px solid var(--edge) !important;
    background: var(--raise) !important;
    color: var(--ink);
    font: 15px/1.5 var(--prose);
    resize: none;
    overflow: hidden;
  }
  .field.empty {
    border-style: dashed !important;
  }
  .field::placeholder {
    font-style: italic;
    color: var(--muted);
  }
  .field:focus,
  .tags-field:focus-within {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .field.ui {
    font-family: var(--ui);
    font-size: 14px;
  }
  .field.mono {
    font: 13px/1.55 var(--mono);
  }
  .pick {
    text-align: left !important;
    color: var(--muted) !important;
    font-style: italic;
  }
  .pick:not(.empty) {
    color: var(--ink) !important;
    font-style: normal;
  }
  .static {
    color: var(--ink2);
    display: flex;
    align-items: center;
  }
  .static.empty {
    color: var(--muted);
    font-style: italic;
  }
  .tags-field {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .tags-field input {
    flex: 1;
    min-width: 120px;
    border: 0;
    outline: 0;
    background: none;
    font: 14px var(--ui);
    color: var(--ink);
  }
  .tags-field input::placeholder {
    font-style: italic;
    color: var(--muted);
  }
  .tchip,
  .lchip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    border: 1.5px dashed var(--edge);
    border-radius: 999px;
    padding: 2px 10px;
    color: var(--ink2);
  }
  .tchip,
  .lchip.solid {
    border-style: solid;
    color: var(--ink);
    background: var(--raise);
  }
  .tchip button,
  .lchip button {
    color: var(--muted);
    font-size: 11px;
  }
  .lock {
    font: 10px var(--mono);
    color: var(--muted);
  }
  .limit {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .limit-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .limits-foot {
    margin: 0;
    font-size: 12.5px;
    line-height: 1.5;
    color: var(--muted);
  }
  .skip {
    margin-left: 6px;
    padding: 2px 10px !important;
    border-radius: 999px;
    border: 1.5px dashed var(--edge) !important;
    color: var(--ink2);
    font-size: 12.5px;
  }
  .alt {
    display: flex;
    gap: 8px;
    align-items: flex-start;
  }
  .alt-n {
    flex: none;
    width: 34px;
    padding-top: 11px;
    font: 10.5px var(--mono);
    color: var(--muted);
  }
  .alt-x {
    flex: none;
    padding: 10px 4px 0 !important;
    color: var(--muted);
    font-size: 12px;
  }
  .anchor {
    display: block;
    height: 0;
  }
  .add {
    align-self: flex-start;
    font-size: 12.5px;
    color: var(--pc) !important;
  }
  .ask {
    display: block;
    margin-top: 4px;
    font: 10.5px var(--mono);
    color: var(--kyma);
    opacity: 0.75;
  }
  .ask:hover {
    opacity: 1;
  }
</style>
