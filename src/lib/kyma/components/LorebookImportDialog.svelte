<script lang="ts">
  // Import a lorebook (B1c, D-258). A lorebook is a format, not a thing: one
  // that covers a setting lands as a draft world, one about a single
  // character in your library joins their lore (their next version, D-266),
  // and a newer copy of a book a world already holds updates that world.
  // Kyma picks the likeliest; you can pick another before importing.
  import { goto } from '$app/navigation';
  import { library } from '$lib/kyma/library-store.svelte';
  import { message as errText } from '$lib/kyma/chat';
  import { importBook, previewBook, type BookPreview } from '$lib/kyma/lore';

  const { path, onclose }: { path: string; onclose: () => void } = $props();

  let preview = $state<BookPreview | null>(null);
  let error = $state('');
  let busy = $state(false);
  /** `world`, `character:<id>` or `update:<world id>`. */
  let choice = $state('world');

  $effect(() => {
    previewBook(path)
      .then((p) => {
        preview = p;
        choice = p.worlds.length ? `update:${p.worlds[0].id}` : p.about ? `character:${p.about.id}` : 'world';
      })
      .catch((e) => (error = errText(e)));
  });

  const changes = (d: BookPreview['worlds'][number]['diff']) =>
    [d.new.length && `${d.new.length} new`, d.changed.length && `${d.changed.length} changed`, d.removed.length && `${d.removed.length} gone`]
      .filter(Boolean)
      .join(', ') || 'nothing changed';

  async function submit(e: Event) {
    e.preventDefault();
    if (!preview) return;
    busy = true;
    error = '';
    const [into, target] = choice.includes(':') ? (choice.split(':', 2) as [string, string]) : [choice, null];
    try {
      const landed = await importBook(path, into as 'world' | 'character' | 'update', target);
      onclose();
      if (landed.kind === 'world') {
        await goto(`/create/world?id=${encodeURIComponent(landed.id)}`);
      } else {
        await library.load();
        await library.openReader(landed.id);
      }
    } catch (err) {
      error = errText(err);
    } finally {
      busy = false;
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions, a11y_no_noninteractive_element_interactions -->
<div class="scrim" role="presentation" onclick={onclose}>
  <form class="card" onsubmit={submit} onclick={(e) => e.stopPropagation()} onkeydown={(e) => e.key === 'Escape' && onclose()}>
    <div class="mark"><span class="diamond" aria-hidden="true"></span>KYMA</div>
    <p class="line">Import a lorebook.</p>
    {#if !preview && !error}
      <p class="quiet">Reading {path.split(/[\\/]/).pop()}…</p>
    {/if}
    {#if preview}
      <p class="quiet">"{preview.name}" · {preview.entries} {preview.entries === 1 ? 'entry' : 'entries'}: {preview.titles.join(', ')}{preview.entries > preview.titles.length ? '…' : ''}</p>
      <div class="speakers" role="radiogroup" aria-label="Where the lorebook goes">
        {#each preview.worlds as w (w.id)}
          <label class="check">
            <input aria-label="Update the world {w.name}" type="radio" name="into" value="update:{w.id}" bind:group={choice} />
            Update {w.name || 'the world'} with this copy ({changes(w.diff)}). A new version of the world; links and sorts stay.
          </label>
        {/each}
        {#if preview.about}
          <label class="check">
            <input aria-label="Add it to {preview.about.name}'s lore" type="radio" name="into" value="character:{preview.about.id}" bind:group={choice} />
            Add it to {preview.about.name}'s lore. Every entry is about them; their earlier version is kept.
          </label>
        {/if}
        <label class="check">
          <input aria-label="Make a draft world of it" type="radio" name="into" value="world" bind:group={choice} />
          Make a draft world of it. Its entries wait for Kyma to place them, and you name the center when you're ready.
        </label>
      </div>
    {/if}
    {#if error}
      <p class="error">✕ {error}</p>
    {/if}
    <div class="buttons">
      <button aria-label="Cancel importing the lorebook" type="button" class="cancel" onclick={onclose}>Cancel</button>
      <button aria-label="Import the lorebook" type="submit" class="k-primary add" disabled={!preview || busy}>{busy ? 'Importing…' : 'Import'}</button>
    </div>
  </form>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.18);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 20;
  }
  .card {
    width: 520px;
    max-height: 86vh;
    overflow: auto;
    border-radius: 16px;
    padding: 28px;
    background: var(--panel);
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.18);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .mark {
    display: flex;
    align-items: center;
    gap: 10px;
    font: 500 10.5px var(--mono);
    letter-spacing: 0.16em;
    color: var(--kyma);
  }
  .diamond {
    width: 12px;
    height: 12px;
    border: 2px solid var(--kyma);
    transform: rotate(45deg);
  }
  .line {
    margin: 0;
    font-family: var(--prose);
    font-size: 22px;
  }
  .quiet {
    margin: 0;
    font-size: 12.5px;
    color: var(--ink2);
  }
  .error {
    margin: 0;
    font-size: 12.5px;
    color: var(--danger, #b3261e);
  }
  .speakers {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .check {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    font-size: 12.5px;
    color: var(--ink2);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
  }
</style>
