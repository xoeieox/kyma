<script lang="ts">
  // The Materials column of every Create screen (D-060, D-191). Lists what
  // Kyma may draw on for the thing being made (Inspire = mood and style; Link =
  // this exact one; Re-root, in a world only, = a new version of it that
  // belongs there) and lets the author pull in anything from the library:
  // characters, items, settings, scenes, monsters, worlds. Never mutates
  // `uses`; every change calls `onchange` with a new array. Once the thing
  // is saved, Lore about this shows the book entries linked to it (B1d).
  import LoreAbout from '../LoreAbout.svelte';
  import GrowWorld from '../GrowWorld.svelte';
  type Verb = 'inspire' | 'link' | 're-root';
  type Use = { materialId: string; verb: Verb; name: string; kind?: string };
  type Option = { id: string; kind: string; name: string };

  let {
    uses,
    options,
    selfId = '',
    selfKind = '',
    selfName,
    reroot = false,
    onchange
  }: {
    uses: Use[];
    options: Option[];
    /** The thing being made, never offered as its own material. */
    selfId?: string;
    /** Its kind (item, setting, scene, monster, world): shows Lore about this. */
    selfKind?: string;
    selfName: string;
    /** Offer Re-root (worlds only, D-060). */
    reroot?: boolean;
    onchange: (uses: Use[]) => void;
  } = $props();

  const GROUPS: [string, string][] = [
    ['character', 'Characters'],
    ['item', 'Items'],
    ['setting', 'Settings'],
    ['scene', 'Scenes'],
    ['monster', 'Monsters'],
    ['world', 'Worlds']
  ];

  // What the author has not pulled in yet, by kind.
  const available = $derived(options.filter((o) => o.id !== selfId && !uses.some((u) => u.materialId === o.id)));
  const groups = $derived(GROUPS.map(([k, label]) => ({ label, list: available.filter((o) => o.kind === k) })).filter((g) => g.list.length));

  /** Outside a world, show a legacy 're-root' material as 'link'. */
  function shownVerb(v: Verb): Verb {
    return v === 're-root' && !reroot ? 'link' : v;
  }

  /** A world can't be re-rooted into a world yet. */
  const canReroot = (u: Use) => reroot && u.kind !== 'world';

  function setVerb(materialId: string, verb: Verb) {
    onchange(uses.map((u) => (u.materialId === materialId ? { ...u, verb } : u)));
  }

  function remove(materialId: string) {
    onchange(uses.filter((u) => u.materialId !== materialId));
  }

  function add(e: Event) {
    const select = e.currentTarget as HTMLSelectElement;
    const id = select.value;
    select.value = '';
    if (!id) return;
    const o = options.find((x) => x.id === id);
    if (!o) return;
    onchange([...uses, { materialId: o.id, kind: o.kind, verb: 'inspire', name: o.name }]);
  }
</script>

<div class="materials">
  <div class="head">
    <span class="k-label">Materials</span>
    <p class="muted">Things Kyma can draw on while you make {selfName || 'this'}.</p>
  </div>

  {#if uses.length === 0}
    <p class="muted">Nothing pulled in yet. Inspire borrows mood and style; Link keeps something exactly as it is.</p>
  {:else}
    <ul class="rows">
      {#each uses as u (u.materialId)}
        <li class="row">
          <span class="name" title={u.name}>{u.name}<span class="kind">{u.kind && u.kind !== 'character' ? ` · ${u.kind}` : ''}</span></span>
          <select
            class="verb"
            aria-label="How Kyma uses {u.name}"
            value={shownVerb(u.verb)}
            onchange={(e) => setVerb(u.materialId, (e.currentTarget as HTMLSelectElement).value as Verb)}
          >
            <option value="inspire">Inspire · mood and style only</option>
            <option value="link">Link · this exact one, kept consistent</option>
            {#if canReroot(u)}<option value="re-root">Re-root · a new version that belongs here</option>{/if}
          </select>
          <button type="button" class="remove" aria-label="Remove {u.name}" onclick={() => remove(u.materialId)}>✕</button>
        </li>
      {/each}
    </ul>
  {/if}

  {#if options.filter((o) => o.id !== selfId).length === 0}
    <p class="muted">Your library is empty.</p>
  {:else}
    <select class="add" aria-label="Add from your library" onchange={add}>
      <option value="">+ add from your library</option>
      {#each groups as g (g.label)}
        <optgroup label={g.label}>
          {#each g.list as o (o.id)}
            <option value={o.id}>{o.name}</option>
          {/each}
        </optgroup>
      {/each}
    </select>
  {/if}

  {#if reroot}
    <p class="muted foot">Re-root makes a new version of it for {selfName || 'this world'}, waiting on the profile for you; the original is untouched.</p>
  {:else}
    <p class="muted foot">Re-root (a new version rooted in the original) is for worlds.</p>
  {/if}

  {#if selfKind && selfId}<LoreAbout kind={selfKind} id={selfId} name={selfName} />{/if}
  {#if selfKind && selfId && selfKind !== 'world'}<div><GrowWorld kind={selfKind} id={selfId} name={selfName} label="Grow a world from this" /></div>{/if}
</div>

<style>
  .materials {
    display: flex;
    flex-direction: column;
    gap: 12px;
    color: var(--ink);
    font: 14px var(--ui);
  }
  .head {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .muted {
    margin: 0;
    color: var(--muted);
    font: 13px/1.45 var(--ui);
  }
  .foot {
    font-size: 12px;
  }
  .rows {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .row {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: var(--r-input);
    background: var(--panel);
  }
  .row .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--ink);
    font-weight: 600;
  }
  .row {
    position: relative;
  }
  select {
    width: 100%;
    height: 32px;
    padding: 0 8px;
    border: 1px solid var(--edge);
    border-radius: var(--r-input);
    background: var(--raise);
    color: var(--ink);
    font: 14px var(--ui);
  }
  .verb {
    color: var(--ink2);
  }
  .remove {
    position: absolute;
    top: 6px;
    right: 6px;
    width: 24px;
    height: 24px;
    padding: 0;
    border: 0;
    border-radius: var(--r-input);
    background: transparent;
    color: var(--muted);
    font: 13px var(--ui);
    cursor: pointer;
  }
  .remove:hover {
    color: var(--ink);
    background: var(--raise);
  }
  .row .name {
    padding-right: 28px;
  }
  .kind {
    font-weight: 400;
    color: var(--muted);
  }
</style>
