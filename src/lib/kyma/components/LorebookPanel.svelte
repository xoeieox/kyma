<script lang="ts">
  // A book as play reads it (L1, L2, B1): a character's or a world's. Each
  // entry's kind, who in the story knows it, and whether it is held back.
  // Entries that read as instructions to the model are held until you let
  // them through. Ask Kyma to sort proposes kinds and who knows what; nothing
  // changes until you accept. A character's entries can be written here too:
  // that saves the character's next version quietly (D-266), and the card as
  // imported never changes. A world's entries are written in Create › World.
  // An entry can be about things in the library (B1d): it then comes into
  // play when they're present, and shows on their page as Lore about this.
  import {
    ABOUT_WORDS,
    KIND_WORDS,
    LORE_KINDS,
    knownWords,
    loreAccept,
    loreAskSort,
    loreBook,
    loreDismiss,
    loreEditEntry,
    loreLink,
    loreLinkOptions,
    loreSet,
    loreUnlink,
    type About,
    type EntryEdit,
    type LoreEntry,
    type LoreKind,
    type Owner
  } from '$lib/kyma/lore';

  const {
    owner,
    name,
    onversion
  }: {
    owner: Owner;
    name: string;
    /** A character's edit saved a new version: its id. */
    onversion?: (cardId: string) => void;
  } = $props();

  const writable = $derived(owner.kind === 'character');
  /** The entry being written (its uid), `new` for a new one, or null. */
  let writing = $state<string | null>(null);
  let draft = $state<EntryEdit>({ title: '', keys: [], text: '', constant: false });
  let keysText = $state('');

  let entries = $state<LoreEntry[]>([]);
  let note = $state('');
  let busy = $state(false);
  let open = $state<string | null>(null);
  /** The who-knows field being typed, per entry. */
  let knownDraft = $state<Record<string, string>>({});

  $effect(() => {
    const o = owner;
    loreBook(o)
      .then((e) => (entries = e))
      .catch((e) => (note = `✕ ${e}`));
  });

  const waiting = $derived(entries.filter((e) => e.sorted === 'proposed').length);
  const held = $derived(entries.filter((e) => e.held).length);

  async function run(f: () => Promise<LoreEntry[]>, done = '') {
    busy = true;
    note = '';
    try {
      entries = await f();
      note = done;
    } catch (e) {
      note = `✕ ${e}`;
    } finally {
      busy = false;
    }
  }

  const askSort = () => run(() => loreAskSort(owner), 'Kyma has proposed a sort. Nothing changes until you accept it.');
  const acceptAll = () => run(() => loreAccept(owner, null));
  const accept = (e: LoreEntry) => run(() => loreAccept(owner, e.uid));
  const dismiss = (e: LoreEntry) => run(() => loreDismiss(owner, e.uid));
  const setKind = (e: LoreEntry, kind: LoreKind) => run(() => loreSet(owner, e.uid, kind, e.known_to, kind === 'instruction' ? true : e.held));
  const setHeld = (e: LoreEntry, h: boolean) => run(() => loreSet(owner, e.uid, e.kind, e.known_to, h));

  function startWriting(e: LoreEntry | null) {
    writing = e ? e.uid : 'new';
    draft = e ? { title: e.title, keys: e.keys, text: e.text, constant: e.constant } : { title: '', keys: [], text: '', constant: false };
    keysText = draft.keys.join(', ');
    open = e ? e.uid : null;
  }

  /** Save the entry (or remove it, `remove`) as the character's next version. */
  async function saveEntry(uid: string | null, remove = false) {
    const entry = remove ? null : { ...draft, keys: keysText.split(',').map((k) => k.trim()).filter(Boolean) };
    await run(async () => {
      const r = await loreEditEntry(owner.id, uid, entry);
      writing = null;
      onversion?.(r.card_id);
      return r.entries;
    }, remove ? 'Removed. The version before is kept in its history.' : 'Saved. The version before is kept in its history.');
  }
  function setKnown(e: LoreEntry) {
    const raw = knownDraft[e.uid];
    if (raw === undefined) return;
    const list = raw.split(',').map((s) => s.trim()).filter(Boolean);
    delete knownDraft[e.uid];
    run(() => loreSet(owner, e.uid, e.kind, list, e.held));
  }
  /** What entries can be about, loaded when an entry first opens. */
  let targets = $state<About[] | null>(null);
  $effect(() => {
    if (open && targets === null) {
      targets = [];
      loreLinkOptions()
        .then((o) => (targets = o.targets))
        .catch(() => (targets = []));
    }
  });
  const targetGroups = (e: LoreEntry) =>
    Object.entries(ABOUT_WORDS)
      .map(([k, label]) => ({ label, list: (targets ?? []).filter((t) => t.kind === k && !e.about.some((a) => a.kind === k && a.name === t.name)) }))
      .filter((g) => g.list.length);
  function link(e: LoreEntry, ev: Event) {
    const select = ev.currentTarget as HTMLSelectElement;
    const [kind, id] = select.value.split('|');
    select.value = '';
    if (kind && id) run(() => loreLink(owner, e.uid, kind, id));
  }
  const unlink = (e: LoreEntry, a: About) => run(() => loreUnlink(owner, e.uid, a.kind, a.id));

  const status = (e: LoreEntry) =>
    e.sorted === 'accepted' ? 'Set' : e.sorted === 'proposed' ? `Kyma proposes: ${e.why}` : `Kyma's quick read: ${e.why}`;
</script>

<section class="lorebook" aria-label="{name}'s lore">
  <div class="top">
    <span class="k-label">Lore · {entries.length} {entries.length === 1 ? 'entry' : 'entries'}{held ? ` · ${held} held back` : ''}</span>
    <div class="acts">
      <button aria-label="Ask Kyma to sort the lorebook" class="k-outline" onclick={askSort} disabled={busy || !entries.length}>
        {busy ? 'Sorting…' : 'Ask Kyma to sort'}
      </button>
      {#if waiting}
        <button aria-label="Accept every proposal" class="k-primary" onclick={acceptAll} disabled={busy}>Accept {waiting}</button>
      {/if}
    </div>
  </div>
  <p class="hint">
    In play, Kyma pulls an entry when a line names one of its keys, when it's always on, or when it's about someone present, and only for characters who could know it.
    {#if !writable}Write or change this world's entries in Create › World.{/if}
  </p>
  {#if writable && writing === 'new'}
    {@render writer(null)}
  {:else if writable}
    <button aria-label="Add an entry to {name}'s lore" class="k-outline add" onclick={() => startWriting(null)} disabled={busy}>+ Add an entry</button>
  {/if}
  {#if note}<p class="note" role="status">{note}</p>{/if}
  <ul>
    {#each entries as e (e.uid)}
      <li class:held={e.held} class:proposed={e.sorted === 'proposed'}>
        <button aria-label="Open entry {e.title}" class="row" onclick={() => (open = open === e.uid ? null : e.uid)} aria-expanded={open === e.uid}>
          <span class="title">{e.title}</span>
          <span class="chip">{KIND_WORDS[e.kind]}</span>
          {#if e.held}<span class="chip held-chip">Held back</span>{/if}
          {#if e.constant}<span class="chip">Always on</span>{/if}
          {#if !e.enabled}<span class="chip">Off in the card</span>{/if}
          <span class="who">{knownWords(e.known_to)}</span>
        </button>
        {#if open === e.uid}
          <div class="detail">
            {#if e.keys.length}<p class="keys">Keys: {e.keys.join(', ')}{e.selective && e.secondary.length ? ` · and one of: ${e.secondary.join(', ')}` : ''}</p>{/if}
            <p class="text">{e.text}</p>
            <p class="status">{status(e)}</p>
            <div class="about">
              <span>About:</span>
              {#each e.about as a (a.kind + a.id)}
                <span class="chip">{a.name}<button aria-label="Unlink {e.title} from {a.name}" class="x" onclick={() => unlink(e, a)} disabled={busy}>✕</button></span>
              {:else}
                <span class="none">nothing linked</span>
              {/each}
              <select aria-label="Link {e.title} to something in your library" onchange={(ev) => link(e, ev)} disabled={busy || !targets?.length}>
                <option value="">+ link to…</option>
                {#each targetGroups(e) as g (g.label)}
                  <optgroup label={g.label}>
                    {#each g.list as t (t.kind + t.id)}<option value="{t.kind}|{t.id}">{t.name}</option>{/each}
                  </optgroup>
                {/each}
              </select>
            </div>
            <div class="controls">
              <label>
                Kind
                <select aria-label="Kind of entry {e.title}" value={e.kind} onchange={(ev) => setKind(e, (ev.currentTarget as HTMLSelectElement).value as LoreKind)} disabled={busy}>
                  {#each LORE_KINDS as k (k)}<option value={k}>{KIND_WORDS[k]}</option>{/each}
                </select>
              </label>
              <label class="grow">
                Who knows it
                <input
                  aria-label="Who knows entry {e.title}"
                  value={knownDraft[e.uid] ?? e.known_to.join(', ')}
                  placeholder="everyone, self, gm, or groups: knights, the clergy"
                  oninput={(ev) => (knownDraft[e.uid] = (ev.currentTarget as HTMLInputElement).value)}
                  onblur={() => setKnown(e)}
                  onkeydown={(ev) => ev.key === 'Enter' && setKnown(e)}
                  disabled={busy}
                />
              </label>
              <label class="check">
                <input aria-label="Hold back entry {e.title}" type="checkbox" checked={e.held} onchange={(ev) => setHeld(e, (ev.currentTarget as HTMLInputElement).checked)} disabled={busy} />
                Held back
              </label>
            </div>
            {#if writable}
              {#if writing === e.uid}
                {@render writer(e)}
              {:else}
                <div class="controls">
                  <button aria-label="Change entry {e.title}" class="k-outline" onclick={() => startWriting(e)} disabled={busy}>Change</button>
                  <button aria-label="Remove entry {e.title}" class="k-outline" onclick={() => saveEntry(e.uid, true)} disabled={busy}>Remove</button>
                </div>
              {/if}
            {/if}
            {#if e.sorted === 'proposed'}
              <div class="controls">
                <button aria-label="Accept Kyma's sort for {e.title}" class="k-primary" onclick={() => accept(e)} disabled={busy}>Accept</button>
                <button aria-label="Set Kyma's sort aside for {e.title}" class="k-outline" onclick={() => dismiss(e)} disabled={busy}>Set aside</button>
              </div>
            {/if}
          </div>
        {/if}
      </li>
    {/each}
  </ul>
</section>

{#snippet writer(e: LoreEntry | null)}
  <div class="writer">
    <label>
      Title
      <input aria-label="Title of the entry" bind:value={draft.title} disabled={busy} />
    </label>
    <label>
      Keys (words that bring it in, separated by commas)
      <input aria-label="Keys of the entry" bind:value={keysText} placeholder="ferry, the crossing" disabled={busy} />
    </label>
    <label>
      Text
      <textarea aria-label="Text of the entry" rows="4" bind:value={draft.text} disabled={busy}></textarea>
    </label>
    <label class="check">
      <input aria-label="Always on" type="checkbox" bind:checked={draft.constant} disabled={busy} />
      Always on
    </label>
    <div class="controls">
      <button aria-label="Save the entry" class="k-primary" onclick={() => saveEntry(e ? e.uid : null)} disabled={busy || !draft.title.trim() || !draft.text.trim()}>Save</button>
      <button aria-label="Stop writing the entry" class="k-outline" onclick={() => (writing = null)} disabled={busy}>Cancel</button>
    </div>
  </div>
{/snippet}

<style>
  .add {
    margin: 4px 0 8px;
  }
  .writer {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 6px 2px 10px;
    font-size: 12px;
    color: var(--muted);
  }
  .writer label {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .writer label.check {
    flex-direction: row;
    align-items: center;
    gap: 4px;
  }
  textarea {
    font-family: var(--prose);
    font-size: 14px;
    color: var(--ink);
    background: var(--raise);
    border: 1px solid var(--edge);
    border-radius: 4px;
    padding: 4px 6px;
  }
  .lorebook {
    margin: 8px 0 18px;
    font-family: var(--ui);
  }
  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
  }
  .acts {
    display: flex;
    gap: 6px;
  }
  .hint,
  .note,
  .status,
  .keys {
    font-size: 12px;
    color: var(--muted);
    margin: 6px 0;
  }
  ul {
    list-style: none;
    padding: 0;
    margin: 0;
    border-top: 1px solid var(--line);
  }
  li {
    border-bottom: 1px solid var(--line);
  }
  li.held .title {
    color: var(--muted);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    background: none;
    border: 0;
    padding: 8px 2px;
    text-align: left;
    color: var(--ink);
    cursor: pointer;
    font: inherit;
    font-size: 13px;
  }
  .title {
    font-weight: 600;
  }
  .chip {
    font-size: 11px;
    border: 1px solid var(--edge);
    border-radius: 9px;
    padding: 0 6px;
    color: var(--ink2);
  }
  .about {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--muted);
    margin: 4px 0;
  }
  .about .none {
    font-style: italic;
  }
  .x {
    background: none;
    border: 0;
    color: var(--muted);
    cursor: pointer;
    font-size: 10px;
    padding: 0 0 0 4px;
  }
  .held-chip {
    border-style: dashed;
  }
  li.proposed .row::after {
    content: '◇';
    color: var(--kyma);
    margin-left: 2px;
  }
  .who {
    margin-left: auto;
    font-size: 12px;
    color: var(--muted);
  }
  .detail {
    padding: 0 2px 10px;
  }
  .text {
    font-family: var(--prose);
    font-size: 14px;
    color: var(--ink2);
    white-space: pre-wrap;
    margin: 4px 0;
  }
  .controls {
    display: flex;
    gap: 10px;
    align-items: end;
    flex-wrap: wrap;
    margin-top: 6px;
    font-size: 12px;
    color: var(--muted);
  }
  .controls label {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .controls label.grow {
    flex: 1;
    min-width: 180px;
  }
  .controls label.check {
    flex-direction: row;
    align-items: center;
    gap: 4px;
  }
  select,
  input:not([type='checkbox']) {
    font: inherit;
    font-size: 13px;
    color: var(--ink);
    background: var(--raise);
    border: 1px solid var(--edge);
    border-radius: 4px;
    padding: 3px 6px;
  }
</style>
