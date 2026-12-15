<script lang="ts">
  // Lore about this (B1d, D-258): every entry, in any character's or world's
  // book, that is about this character, item, setting, scene, monster or
  // world. Link lore… picks an entry from any book; linked, it comes into
  // play whenever this one is present. The entry stays in its own book.
  import { loreAbout, loreLink, loreLinkOptions, loreUnlink, type BookIndex, type LoreAbout } from '$lib/kyma/lore';

  const { kind, id, name }: { kind: string; id: string; name: string } = $props();

  let found = $state<LoreAbout[]>([]);
  let books = $state<BookIndex[]>([]);
  let picking = $state(false);
  let bookKey = $state('');
  let uid = $state('');
  let note = $state('');
  let busy = $state(false);

  const load = () =>
    loreAbout(kind, id)
      .then((f) => (found = f))
      .catch((e) => (note = `✕ ${e}`));
  $effect(() => {
    void kind;
    void id;
    load();
  });

  const book = $derived(books.find((b) => `${b.owner_kind}|${b.owner_id}` === bookKey));
  const free = $derived(book ? book.entries.filter((e) => !found.some((f) => f.owner_id === book.owner_id && f.entry.uid === e.uid)) : []);
  const where = $derived([...new Set(found.map((f) => f.owner_name))]);

  async function startPicking() {
    picking = true;
    note = '';
    try {
      books = (await loreLinkOptions()).books;
    } catch (e) {
      note = `✕ ${e}`;
    }
  }

  async function act(f: () => Promise<unknown>, done: string) {
    busy = true;
    note = '';
    try {
      await f();
      await load();
      note = done;
    } catch (e) {
      note = `✕ ${e}`;
    } finally {
      busy = false;
    }
  }

  const link = () =>
    book &&
    uid &&
    act(async () => {
      await loreLink({ kind: book.owner_kind, id: book.owner_id }, uid, kind, id);
      uid = '';
    }, `Linked. It comes into play when ${name || 'this'} is present.`);
  const unlink = (f: LoreAbout) => act(() => loreUnlink({ kind: f.owner_kind, id: f.owner_id }, f.entry.uid, kind, id), 'Unlinked. The entry stays in its book.');
</script>

<section class="about" aria-label="Lore about {name || 'this'}">
  <span class="k-label">Lore about {name || 'this'}</span>
  <p class="muted">
    {#if found.length}
      {found.length} {found.length === 1 ? 'entry' : 'entries'} in {where.join(', ')}.
    {:else}
      No entry in any book is about {name || 'this'} yet.
    {/if}
  </p>
  {#if found.length}
    <ul>
      {#each found as f (f.owner_id + f.entry.uid)}
        <li>
          <span class="title" title={f.entry.text}>{f.entry.title}</span>
          <span class="from">{f.owner_name}</span>
          <button aria-label="Unlink {f.entry.title} from {name}" class="x" onclick={() => unlink(f)} disabled={busy}>✕</button>
        </li>
      {/each}
    </ul>
  {/if}
  {#if picking}
    <div class="pick">
      <select aria-label="Book to link lore from" bind:value={bookKey} onchange={() => (uid = '')} disabled={busy}>
        <option value="">Choose a book…</option>
        {#each books as b (b.owner_kind + b.owner_id)}
          <option value="{b.owner_kind}|{b.owner_id}">{b.owner_name} · {b.owner_kind === 'world' ? 'world' : 'character'}</option>
        {/each}
      </select>
      {#if book}
        <select aria-label="Entry to link" bind:value={uid} disabled={busy}>
          <option value="">Choose an entry…</option>
          {#each free as e (e.uid)}<option value={e.uid}>{e.title}</option>{/each}
        </select>
      {/if}
      <div class="acts">
        <button aria-label="Link the chosen entry to {name}" class="k-primary" onclick={link} disabled={busy || !uid}>Link</button>
        <button aria-label="Stop linking lore" class="k-outline" onclick={() => (picking = false)} disabled={busy}>Done</button>
      </div>
      {#if !books.length}<p class="muted">No book in your library has entries yet.</p>{/if}
    </div>
  {:else}
    <button aria-label="Link lore to {name}" class="k-outline link" onclick={startPicking} disabled={busy}>Link lore…</button>
  {/if}
  {#if note}<p class="muted" role="status">{note}</p>{/if}
</section>

<style>
  .about {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font: 14px var(--ui);
    color: var(--ink);
    margin-top: 8px;
  }
  .muted {
    margin: 0;
    color: var(--muted);
    font: 13px/1.45 var(--ui);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: flex;
    align-items: baseline;
    gap: 8px;
    padding: 3px 0;
    font-size: 13px;
  }
  .title {
    font-weight: 600;
  }
  .from {
    color: var(--muted);
    font-size: 12px;
  }
  .x {
    margin-left: auto;
    background: none;
    border: 0;
    color: var(--muted);
    cursor: pointer;
    font-size: 11px;
  }
  .pick {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .acts {
    display: flex;
    gap: 6px;
  }
  .link {
    align-self: flex-start;
  }
  select {
    font: inherit;
    font-size: 13px;
    color: var(--ink);
    background: var(--raise);
    border: 1px solid var(--edge);
    border-radius: 4px;
    padding: 3px 6px;
  }
</style>
