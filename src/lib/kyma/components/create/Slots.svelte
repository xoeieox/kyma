<script lang="ts">
  // Open slots on a world (D-276, D-274): the shapes it still wants, shown as
  // shelves. A shelf holds any number of things, never marks itself filled,
  // and Kyma never fills one. You drop a library thing in from a plain list
  // filtered by kind, or write a line. The frame comes from the seed's tiers.
  import type { MaterialOption } from '$lib/kyma/create/materials';
  import type { Entry, Slot, SlotPlace, SlotView } from '$lib/kyma/worlds/api';

  let {
    slots,
    entries,
    options,
    custom = $bindable(),
    onfill,
    onwrite
  }: {
    slots: SlotView[];
    entries: Entry[];
    options: MaterialOption[];
    /** The world's own record of slot changes; editing it and saving is how a rename, a dismissal or a new slot happens. */
    custom: Slot[];
    onfill: (slotId: string, kind: string, materialId: string) => void;
    onwrite: (slotId: string, title: string, text: string) => void;
  } = $props();

  const PLACE: Record<SlotPlace, string> = { above: 'Above', here: 'Here', below: 'Below', wheel: 'The wheel', center: 'The center' };
  const KINDS: Record<string, string> = { character: 'characters', setting: 'places', scene: 'scenes', item: 'items', monster: 'monsters', world: 'worlds', lorebook: 'lorebooks' };

  let open = $state<string | null>(null);
  let writing = $state<string | null>(null);
  let title = $state('');
  let text = $state('');
  let adding = $state(false);
  let newLabel = $state('');
  let newPlace = $state<SlotPlace>('here');
  let showDismissed = $state(false);

  const shown = $derived(slots.filter((s) => !s.dismissed));
  const dismissed = $derived(slots.filter((s) => s.dismissed));

  function choices(s: SlotView): MaterialOption[] {
    const fits = s.fits ?? [];
    return options.filter((o) => (fits.length ? fits.includes(o.kind) : o.kind !== 'world'));
  }
  const on = (s: SlotView) => s.entries.map((id) => entries.find((e) => e.id === id)).filter((e): e is Entry => !!e);

  /** Change the world's record of one slot, keeping the frame ones as light as possible. */
  function touch(s: SlotView, patch: Partial<Slot>) {
    const mine = custom.find((c) => c.id === s.id);
    if (mine) Object.assign(mine, patch);
    else custom.push({ id: s.id, label: s.label, place: s.place, ...patch });
    custom = [...custom];
  }
  function rename(s: SlotView, label: string) {
    if (label.trim() && label.trim() !== s.label) touch(s, { label: label.trim() });
  }
  function dismiss(s: SlotView) {
    if (s.custom) custom = custom.filter((c) => c.id !== s.id);
    else touch(s, { dismissed: true });
  }
  function restore(s: SlotView) {
    touch(s, { dismissed: false });
  }
  function add() {
    const label = newLabel.trim();
    if (!label) return;
    custom = [...custom, { id: crypto.randomUUID(), label, place: newPlace }];
    newLabel = '';
    adding = false;
  }
  function put(s: SlotView) {
    if (!title.trim() && !text.trim()) return;
    onwrite(s.id, title, text);
    title = '';
    text = '';
    writing = null;
  }
</script>

<section class="slots" aria-label="Open slots">
  <div class="head">
    <span class="k-label">Open slots</span>
    <span class="sub">shapes this world could hold. Put as many in each as you like.</span>
    <span class="spacer"></span>
    <button class="add" aria-label="Add a slot" onclick={() => (adding = !adding)}>+ slot</button>
  </div>

  {#if adding}
    <div class="new">
      <input aria-label="Name the slot" placeholder="What shape is missing? e.g. The ferryman's rival" bind:value={newLabel} onkeydown={(e) => e.key === 'Enter' && add()} />
      <select aria-label="Where it sits" bind:value={newPlace}>
        {#each Object.entries(PLACE) as [k, v] (k)}<option value={k}>{v}</option>{/each}
      </select>
      <button aria-label="Add the slot {newLabel.trim() || 'you named'}" class="k-primary small" onclick={add} disabled={!newLabel.trim()}>Add</button>
    </div>
  {/if}

  {#each shown as s (s.id)}
    <div class="slot">
      <div class="slot-head">
        <input class="name" aria-label="Slot {s.label} name" value={s.label} onchange={(e) => rename(s, (e.currentTarget as HTMLInputElement).value)} />
        <span class="where">{PLACE[s.place]}</span>
        <span class="spacer"></span>
        <button class="link" aria-label="Put something in {s.label} from your library" onclick={() => (open = open === s.id ? null : s.id)}>from library</button>
        <button class="link" aria-label="Write a line into {s.label}" onclick={() => (writing = writing === s.id ? null : s.id)}>write</button>
        <button class="x" aria-label="Dismiss the slot {s.label}" onclick={() => dismiss(s)}>✕</button>
      </div>
      {#each on(s) as e (e.id)}
        <span class="held">· {e.title || e.text.slice(0, 60)}{e.source ? ` (${e.source.kind})` : ''}</span>
      {/each}
      {#if open === s.id}
        <div class="pick" role="listbox" aria-label="Your library, {s.fits?.length ? s.fits.map((k) => KINDS[k] ?? k).join(' and ') : 'anything'}">
          {#each choices(s) as o (o.kind + o.id)}
            <button
              role="option"
              aria-selected="false"
              aria-label="Put {o.name} ({o.kind}) in {s.label}"
              class="opt"
              onclick={() => {
                onfill(s.id, o.kind, o.id);
                open = null;
              }}>{o.name} <span class="kind">{o.kind}</span></button
            >
          {:else}
            <p class="soft">Nothing in your library fits this yet. You can write a line instead.</p>
          {/each}
        </div>
      {/if}
      {#if writing === s.id}
        <div class="write">
          <input aria-label="A name for what goes in {s.label}" placeholder="A name for it" bind:value={title} />
          <textarea aria-label="What goes in {s.label} is" rows="2" placeholder="What it is, and how it bears on the center" bind:value={text}></textarea>
          <button aria-label="Put it in {s.label}" class="k-primary small" onclick={() => put(s)} disabled={!title.trim() && !text.trim()}>Put it here</button>
        </div>
      {/if}
    </div>
  {/each}

  {#if dismissed.length}
    <button aria-label="{showDismissed ? 'Hide' : 'Show'} the dismissed slots" class="link" onclick={() => (showDismissed = !showDismissed)}>{showDismissed ? 'hide' : 'show'} {dismissed.length} dismissed</button>
    {#if showDismissed}
      {#each dismissed as s (s.id)}
        <span class="held">· {s.label} <button class="link" aria-label="Bring back the slot {s.label}" onclick={() => restore(s)}>bring back</button></span>
      {/each}
    {/if}
  {/if}
</section>

<style>
  .slots {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .head,
  .slot-head,
  .new {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .sub,
  .where,
  .soft,
  .kind {
    color: var(--ink-3, #8a8478);
    font-size: 12px;
  }
  .spacer {
    flex: 1;
  }
  .slot {
    border-top: 1px solid var(--rule, #d9d3c6);
    padding-top: 6px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .name {
    border: none;
    background: transparent;
    font: inherit;
    font-weight: 500;
    min-width: 8ch;
  }
  .held {
    font-size: 13px;
    padding-left: 4px;
  }
  .pick {
    display: flex;
    flex-direction: column;
    max-height: 220px;
    overflow: auto;
    border: 1px solid var(--rule, #d9d3c6);
    border-radius: 6px;
  }
  .opt {
    text-align: left;
    padding: 6px 10px;
    background: transparent;
    border: none;
    cursor: pointer;
    font: inherit;
  }
  .opt:hover {
    background: var(--hover, rgba(0, 0, 0, 0.05));
  }
  .write {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .link,
  .add,
  .x {
    background: none;
    border: none;
    cursor: pointer;
    color: inherit;
    font: inherit;
    font-size: 12px;
    text-decoration: underline;
    padding: 0;
  }
  .x {
    text-decoration: none;
  }
</style>
