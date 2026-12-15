<script lang="ts">
  // Read-first character view (handoff screen 2, Reader). Opens in the left
  // column at two thirds of the window. Card text from other tools is restructured for reading
  // (cardText.ts); tags filter the roster; the portrait opens in focus.
  // Edit opens the Create Workbench on a new version (D-034, By hand until the
  // assistant exists). Export writes the card back out as a SillyTavern file.
  import type { Snippet } from 'svelte';
  import { plainText } from '$lib/kyma/prose';
  import { goto } from '$app/navigation';
  import * as create from '$lib/kyma/create/api';
  import Portrait from './Portrait.svelte';
  import LorebookPanel from './LorebookPanel.svelte';
  import LoreAbout from './LoreAbout.svelte';
  import CouldBe from './CouldBe.svelte';
  import GrowWorld from './GrowWorld.svelte';
  import LinkedAgent from './LinkedAgent.svelte';
  import SeamsLine from './SeamsLine.svelte';
  import ShareButton from './ShareButton.svelte';
  import AbilitiesPanel from './AbilitiesPanel.svelte';
  import { library } from '$lib/kyma/library-store.svelte';
  import { listVersions, setHead, type CardView, type VersionRef } from '$lib/kyma/library';
  import { cardBlocks, type Block } from '$lib/kyma/cardText';

  const { card, onplay, sessions }: { card: CardView; onplay?: () => void; sessions?: Snippet } = $props();

  let focused = $state(false);
  /** The lorebook panel is open (L2). */
  let loreOpen = $state(false);
  let note = $state('');
  let busy = $state(false);
  /** The Age box (D-295): open while the person edits it. */
  let ageOpen = $state(false);
  let ageText = $state('');
  // Version family dropdown (F2): the credit line becomes the head picker.
  let versionsOpen = $state(false);
  let versions = $state<VersionRef[]>([]);
  let versionsError = $state('');
  /** The head this Reader was on before the last pick, for the Undo toast. */
  let promoted = $state<{ prev: string; name: string } | null>(null);

  function openAge() {
    ageText = card.age === null ? '' : String(card.age);
    ageOpen = true;
  }

  async function saveAge(e: Event) {
    e.preventDefault();
    const years = Number.parseInt(ageText.trim(), 10);
    if (!Number.isFinite(years) || years < 1) {
      note = '✕ State the age in years.';
      return;
    }
    try {
      const edit = await library.setAge(card.id, years);
      note = edit.note ?? '';
      ageOpen = false;
    } catch (err) {
      note = `✕ ${err}`;
    }
  }

  async function edit() {
    if (busy) return;
    busy = true;
    try {
      const d = await create.editCharacter(card.id);
      goto(`/create/workbench?draft=${encodeURIComponent(d.id)}`);
    } catch (e) {
      note = `✕ ${e}`;
      busy = false;
    }
  }

  /** A lore edit saved the next version (D-266): show it in its place. */
  async function newVersion(id: string) {
    await library.load();
    await library.openReader(id);
  }

  function toggleVersions() {
    versionsOpen = !versionsOpen;
    if (versionsOpen) loadVersions();
  }
  async function loadVersions() {
    versionsError = '';
    try {
      versions = await listVersions(card.id);
    } catch (e) {
      versionsError = String(e);
      versions = [];
    }
  }
  /** Pick a version: it becomes the head (F2). Undo re-promotes the previous head. */
  async function pickVersion(v: VersionRef) {
    if (busy) return;
    busy = true;
    versionsError = '';
    versionsOpen = false;
    try {
      const prev = card.id;
      const prevName = card.name;
      const view = await setHead(v.id);
      await library.load();
      await library.openReader(view.id);
      promoted = { prev, name: prevName };
      note = `${view.name} is the head now.`;
    } catch (e) {
      versionsError = String(e);
    } finally {
      busy = false;
    }
  }
  async function undoPromote() {
    if (!promoted || busy) return;
    busy = true;
    const prev = promoted.prev;
    promoted = null;
    try {
      const view = await setHead(prev);
      await library.load();
      await library.openReader(view.id);
      note = `${view.name} is the head again.`;
    } catch (e) {
      note = `✕ ${e}`;
    } finally {
      busy = false;
    }
  }

  async function exportIt() {
    if (!create.isTauri()) return;
    try {
      const ext = await create.exportExt(card.id);
      const { save } = await import('@tauri-apps/plugin-dialog');
      const safe = card.name.replace(/[\\/:*?"<>|]+/g, ' ').trim() || 'character';
      const path = await save({ defaultPath: `${safe}.${ext}`, filters: [{ name: 'SillyTavern card', extensions: [ext] }] });
      if (!path) return;
      await create.exportCard(card.id, path);
      note = `Exported to ${path.split(/[\\/]/).pop()}`;
    } catch (e) {
      note = `✕ ${e}`;
    }
  }
  /** An agent's character: save what its compiler wrote, without Kyma's additions (R1.5). */
  async function exportSourceIt() {
    if (!create.isTauri() || !card.agent_source) return;
    try {
      const { save } = await import('@tauri-apps/plugin-dialog');
      const safe = card.name.replace(/[\\/:*?"<>|]+/g, ' ').trim() || 'character';
      const path = await save({ defaultPath: `${safe}.source.json`, filters: [{ name: 'Agent card', extensions: ['json', 'png'] }] });
      if (!path) return;
      await create.exportSource(card.id, path);
      note = `Exported the source to ${path.split(/[\\/]/).pop()}`;
    } catch (e) {
      note = `✕ ${e}`;
    }
  }
  const src = $derived(library.portraits[card.id] ?? null);

  const sections = $derived(
    (
      [
        ['Description', card.description],
        ['Personality', card.personality],
        ['Scenario', card.scenario]
      ] as const
    )
      .filter(([, t]) => t.trim())
      .map(([label, t]) => ({ label, blocks: cardBlocks(t, card.name) }))
  );
  const notes = $derived(card.creator_notes.trim() ? cardBlocks(card.creator_notes, card.name) : []);

  function pickTag(t: string) {
    library.tag = library.tag === t ? null : t;
  }

  const ROMAN = ['I', 'II', 'III', 'IV', 'V', 'VI', 'VII', 'VIII', 'IX', 'X', 'XI', 'XII'];

  /** Display-only macro fill; the stored card keeps its macros. */
  const fill = (t: string) => t.replaceAll('{{char}}', card.name).replaceAll('{{user}}', 'you').trim();

  const scenes = $derived(
    [card.first_mes, ...card.alternate_greetings].filter((g) => g.trim()).map((g, i) => ({
      num: ROMAN[i] ?? String(i + 1),
      text: fill(g)
    }))
  );
  const credit = $derived(
    [
      card.creator && `by ${card.creator}`,
      card.character_version && `v${card.character_version}`,
      card.agent_source && `linked agent ${card.agent_source.agent_id}, rev ${card.agent_source.rev}`
    ]
      .filter(Boolean)
      .join(' · ')
  );
</script>

<section class="reader" aria-label="{card.name}">
  <div class="bar">
    <button aria-label="Back to sessions" class="back" onclick={() => library.closeReader()}>← Sessions</button>
    <div class="actions">
      <button aria-label="Export the card" class="k-outline edit" onclick={exportIt} disabled={!create.isTauri()} title="Save as a SillyTavern card">Export</button>
      {#if card.agent_source}
        <button aria-label="Export the source card" class="k-outline edit" onclick={exportSourceIt} disabled={!create.isTauri()} title="Save the card as its agent's compiler wrote it, without changes made in Kyma">Export source</button>
      {/if}
      <button aria-label="Edit the card" class="k-outline edit" onclick={edit} disabled={busy}>Edit</button>
      <GrowWorld kind="character" id={card.id} name={card.name} />
      <button aria-label="Play with this character" class="k-primary play" onclick={onplay} disabled={!onplay}>Play with ▸</button>
    </div>
  </div>

  {#if note}<p class="reader-note" role="status">{note}</p>{/if}
  {#if promoted}
    <div class="promote-toast" role="status">
      <span>Promoted a new head - {promoted.name} was it before.</span>
      <button aria-label="Undo the version change" class="undo-btn" onclick={undoPromote}>Undo</button>
      <button aria-label="Dismiss the undo toast" class="undo-x" onclick={() => (promoted = null)}>✕</button>
    </div>
  {/if}

  <div class="scroll">
    <div class="head">
      <button class="portrait-btn" onclick={() => (focused = true)} aria-label="Look at {card.name}'s portrait">
        <Portrait {card} size={200} shape="box" ring="1.5px solid transparent" />
      </button>
      <div class="ident">
        <h2 class="name">{card.name}</h2>
        {#if card.tagline}<div class="tagline">{card.tagline}</div>{/if}
        <div class="credit-wrap">
          <button
            class="credit"
            aria-haspopup="listbox"
            aria-expanded={versionsOpen}
            aria-label="Version family - pick which version of {card.name} is the head"
            title="Pick which version is the head"
            onclick={toggleVersions}
          >
            {credit || 'versions'} <span class="credit-caret" aria-hidden="true">▾</span>
          </button>
          {#if versionsOpen}
            <div class="k-popover version-pop" role="listbox" aria-label="Versions of {card.name}">
              {#if versionsError}<p class="version-err" role="alert">✕ {versionsError}</p>{/if}
              {#each versions as v (v.id)}
                <button
                  role="option"
                  aria-selected={v.status === 'active'}
                  aria-label="v{v.version} · {v.created_at.slice(0, 10)} · {v.source_name} · {v.hash8}{v.status === 'active' ? ' · in use' : ''}"
                  class="version-opt"
                  class:current={v.status === 'active'}
                  disabled={v.id === card.id && v.status === 'active'}
                  onclick={() => pickVersion(v)}
                >
                  <span class="version-label">v{v.version} · {v.created_at.slice(0, 10)} · {v.source_name} · {v.hash8}</span>
                  {#if v.status === 'active'}<span class="version-now">in use</span>{/if}
                </button>
              {/each}
              {#if !versions.length && !versionsError}<p class="version-empty">No other versions of this character.</p>{/if}
            </div>
          {/if}
        </div>
        {#if card.met_in}<div class="met">Met in {card.met_in}</div>{/if}
        <SeamsLine kind="character" id={card.id} />
        <ShareButton kind="character" id={card.id} />
        <div class="age-line">
          {#if ageOpen}
            <form onsubmit={saveAge}>
              <label>Age <input aria-label="Age in years" type="number" min="1" bind:value={ageText} /></label>
              <button class="age-btn" type="submit" aria-label="Save the age">Save</button>
              <button class="age-btn" type="button" aria-label="Cancel the age edit" onclick={() => (ageOpen = false)}>Cancel</button>
            </form>
          {:else}
            <span class:none={card.age === null}>{card.age === null ? 'No age stated' : `Age ${card.age}`}</span>
            <button class="age-btn" aria-label="Edit {card.name}'s age" onclick={openAge}>{card.age === null ? 'Set' : 'Edit'}</button>
          {/if}
        </div>
        {#if card.tags.length}
          <div class="tags">
            {#each card.tags as t}
              <button aria-label="Tag {t}"
                class="tag"
                class:on={library.tag === t}
                aria-pressed={library.tag === t}
                onclick={() => pickTag(t)}
                title={library.tag === t ? 'Show everyone again' : `Show everyone tagged ${t}`}
              >{t}</button>
            {/each}
          </div>
        {/if}
        <div class="lore">
          {#if card.lorebook}
            ◇ Lore{card.lorebook.name ? `, "${card.lorebook.name}"` : ''}: {card.lorebook.entries}
            {card.lorebook.entries === 1 ? 'entry' : 'entries'}
          {:else}
            ◇ No lore yet
          {/if}
          <button aria-label="Open {card.name}'s lore" class="lore-open" onclick={() => (loreOpen = !loreOpen)} aria-expanded={loreOpen}>{loreOpen ? 'Close' : 'Open'}</button>
        </div>
      </div>
    </div>
    {#if loreOpen}<LorebookPanel owner={{ kind: 'character', id: card.id }} name={card.name} onversion={newVersion} />{/if}
    {#if loreOpen}<LoreAbout kind="character" id={card.id} name={card.name} />{/if}
    {#if loreOpen && card.lorebook}<CouldBe owner={{ kind: 'character', id: card.id }} name={card.name} />{/if}

    <LinkedAgent {card} />
    <AbilitiesPanel id={card.id} name={card.name} onversion={newVersion} />
    {@render sessions?.()}
    {#each sections as sec (sec.label)}
      <span class="k-label">{sec.label}</span>
      {@render blocks(sec.blocks)}
    {/each}
    {#if scenes.length}
      <span class="k-label">Scenes {card.name} comes with</span>
      <div class="scenes">
        {#each scenes as sc}
          <div class="scene">
            <span class="num">{sc.num}</span>
            <span class="excerpt">{plainText(sc.text)}</span>
          </div>
        {/each}
      </div>
    {/if}
    {#if notes.length}
      <span class="k-label">Creator's notes</span>
      <div class="notes">{@render blocks(notes)}</div>
    {/if}
  </div>
</section>

{#snippet blocks(list: Block[])}
  <div class="card-text voices">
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
        <dl class="kv">
          {#each b.rows as [k, v]}<dt>{k}</dt><dd>{@html v}</dd>{/each}
        </dl>
      {:else if b.t === 'list'}
        <ul>
          {#each b.items as it}<li>{@html it}</li>{/each}
        </ul>
      {:else}
        <hr />
      {/if}
    {/each}
  </div>
{/snippet}

{#if focused}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="focus" onclick={() => (focused = false)} role="dialog" aria-label="{card.name}'s portrait" aria-modal="true" tabindex="-1">
    {#if src}
      <img class="focus-img" {src} alt="{card.name}'s portrait" />
    {:else}
      <div class="focus-ph">{card.name.trim()[0] ?? '?'}</div>
    {/if}
    <span class="focus-name">{card.name}</span>
  </div>
{/if}

<svelte:window onkeydown={(e) => focused && e.key === 'Escape' && (focused = false)} />

<style>
  .reader {
    width: 100%;
    height: 100%;
    padding: 20px 28px 0;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .back {
    font-size: 13px;
    color: var(--ink2);
  }
  .reader-note {
    margin: 0;
    font: 12px var(--mono);
    color: var(--ink2);
  }
  .actions {
    display: flex;
    gap: 8px;
  }
  .edit {
    font-size: 13px;
    padding: 5px 12px;
  }
  .play {
    font-size: 13px;
    padding: 6px 12px;
  }
  .actions button:disabled {
    cursor: default;
  }
  .scroll {
    max-width: 920px;
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding-bottom: 24px;
    margin-right: -14px;
    padding-right: 14px;
  }
  .head {
    display: flex;
    gap: 22px;
  }
  .ident {
    display: flex;
    flex-direction: column;
    gap: 8px;
    flex: 1;
    min-width: 0;
  }
  .name {
    margin: 0;
    font-family: var(--prose);
    font-weight: 400;
    font-size: 36px;
    line-height: 1.05;
    overflow-wrap: anywhere;
  }
  .tagline {
    font-family: var(--prose);
    font-style: italic;
    font-size: 19px;
    color: var(--ink);
  }
  .credit-wrap {
    position: relative;
    align-self: flex-start;
  }
  .credit {
    font-family: var(--prose);
    font-style: italic;
    font-size: 16px;
    color: var(--ink2);
    background: none;
    border: 0;
    padding: 0;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    text-align: left;
  }
  .credit:hover {
    color: var(--ink);
  }
  .credit-caret {
    font-style: normal;
    font-size: 11px;
    color: var(--muted);
  }
  .version-pop {
    top: 26px;
    left: 0;
    width: 340px;
    max-height: 280px;
    overflow-y: auto;
    z-index: 8;
  }
  .version-opt {
    width: 100%;
    display: flex !important;
    align-items: center;
    gap: 8px;
    padding: 6px 8px !important;
    border-radius: 6px;
    text-align: left;
  }
  .version-opt:hover {
    background: var(--panel) !important;
  }
  .version-opt.current {
    background: color-mix(in srgb, var(--kyma) 12%, transparent);
  }
  .version-opt:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .version-label {
    flex: 1;
    min-width: 0;
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--ink2);
    overflow-wrap: anywhere;
  }
  .version-now {
    flex: none;
    font: 600 9.5px var(--mono);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--kyma);
    border: 1px solid var(--kyma);
    border-radius: 999px;
    padding: 0 5px;
  }
  .version-err {
    margin: 0;
    padding: 4px 8px;
    font-size: 12px;
    color: var(--hostile);
  }
  .version-empty {
    margin: 0;
    padding: 6px 8px;
    font-size: 12.5px;
    color: var(--muted);
  }
  .promote-toast {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    padding: 6px 10px;
    border-radius: 8px;
    border: 1.5px solid var(--kyma);
    background: color-mix(in srgb, var(--kyma) 10%, transparent);
    font-size: 12.5px;
    color: var(--ink2);
  }
  .promote-toast .undo-btn {
    padding: 2px 8px !important;
    border-radius: 6px;
    border: 1.5px solid var(--kyma) !important;
    font-size: 12px;
    font-weight: 700;
    color: var(--kyma) !important;
  }
  .promote-toast .undo-x {
    margin-left: auto;
    color: var(--muted);
    font-size: 11px;
    padding: 2px 6px !important;
  }
  .met,
  .age-line {
    font-size: 14px;
    color: var(--ink2);
  }
  .age-line {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .age-line .none {
    font-style: italic;
  }
  .age-line input {
    width: 72px;
  }
  .age-btn {
    background: none;
    border: 0;
    padding: 0;
    color: var(--kyma);
    text-decoration: underline;
    cursor: pointer;
    font: inherit;
  }
  .tags {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
    margin-top: 4px;
  }
  .tag {
    font-size: 12px;
    border: 1px solid var(--edge) !important;
    border-radius: 999px;
    padding: 1px 9px !important;
    color: var(--ink2);
  }
  .tag:hover {
    color: var(--ink);
  }
  .tag.on {
    background: var(--ink) !important;
    border-color: var(--ink) !important;
    color: var(--bg);
  }
  .portrait-btn {
    flex: none;
    border-radius: 8px;
    cursor: zoom-in !important;
    transition: transform var(--dur-quick) var(--ease-settle);
  }
  .portrait-btn:hover {
    transform: scale(1.015);
  }
  .card-text {
    font-family: var(--prose);
    font-size: 15.5px;
    line-height: var(--prose-lh);
    text-wrap: pretty;
    display: flex;
    flex-direction: column;
    gap: 0.6em;
  }
  .card-text p {
    margin: 0 !important;
  }
  .card-text :global(.runin) {
    font-weight: 600;
  }
  .sub-h {
    margin: 0.5em 0 0;
    font-family: var(--ui);
    font-size: 13.5px;
    font-weight: 700;
    color: var(--ink);
  }
  .note {
    font-family: var(--ui);
    font-size: 13px;
    line-height: 1.5;
    color: var(--ink2);
    border-left: 2px dashed var(--edge);
    padding-left: 10px;
  }
  .note-tag {
    font: 500 9.5px var(--mono);
    letter-spacing: 0.12em;
    text-transform: uppercase;
    color: var(--muted);
    margin-right: 4px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    align-items: baseline;
  }
  .chips-label {
    font-family: var(--ui);
    font-size: 13px;
    font-weight: 700;
    margin-right: 4px;
  }
  .card-text :global(.chip) {
    font-family: var(--ui);
    font-size: 12.5px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 1px 8px;
  }
  .kv {
    margin: 0;
    display: grid;
    grid-template-columns: minmax(90px, max-content) 1fr;
    gap: 4px 14px;
    font-size: 14.5px;
  }
  .kv dt {
    font-family: var(--ui);
    font-size: 12.5px;
    font-weight: 700;
    color: var(--ink2);
    padding-top: 2px;
  }
  .kv dd {
    margin: 0;
  }
  .kv dd :global(.chip) {
    display: inline-block;
    margin: 1px 0;
  }
  .kv dd :global(ul) {
    margin: 0;
    padding-left: 1.1em;
  }
  .kv :global(.blank) {
    color: var(--muted);
  }
  .card-text ul {
    margin: 0;
    padding-left: 1.2em;
  }
  .card-text hr {
    width: 100%;
    border: 0;
    border-top: 1px solid var(--line);
    margin: 0.4em 0;
  }
  .focus {
    position: fixed;
    inset: 0;
    z-index: 100;
    background: rgba(10, 10, 12, 0.72);
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 14px;
    cursor: zoom-out;
    animation: dim var(--dur-state) var(--ease-settle);
  }
  .focus-img,
  .focus-ph {
    max-height: 82vh;
    max-width: 86vw;
    border-radius: 12px;
    box-shadow: 0 30px 80px rgba(0, 0, 0, 0.45);
    animation: grow var(--dur-state) var(--ease-settle);
  }
  .focus-ph {
    width: min(55vh, 86vw);
    aspect-ratio: 2 / 3;
    background: var(--raise);
    display: flex;
    align-items: center;
    justify-content: center;
    font-family: var(--prose);
    font-size: 30vh;
    color: var(--muted);
  }
  .focus-name {
    font-family: var(--prose);
    font-size: 22px;
    color: #f0ece4;
  }
  @keyframes dim {
    from {
      background: rgba(10, 10, 12, 0);
    }
  }
  @keyframes grow {
    from {
      transform: scale(0.4);
      opacity: 0;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .focus,
    .focus-img,
    .focus-ph {
      animation: none;
    }
  }
  .lore {
    font-size: 13px;
    color: var(--ink2);
  }
  .lore-open {
    margin-left: 6px;
    background: none;
    border: 0;
    padding: 0;
    color: var(--kyma);
    text-decoration: underline;
    cursor: pointer;
    font: inherit;
  }
  .k-label {
    font-size: 10px;
  }
  .notes {
    color: var(--ink2);
  }
  .scenes {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
    gap: 10px;
  }
  .scene {
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--panel);
    border: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .num {
    font: 500 10px var(--mono);
    letter-spacing: 0.14em;
    color: var(--muted);
  }
  .excerpt {
    font-family: var(--prose);
    font-style: italic;
    font-size: 14.5px;
    line-height: 1.35;
    display: -webkit-box;
    -webkit-line-clamp: 4;
    line-clamp: 4;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
</style>
