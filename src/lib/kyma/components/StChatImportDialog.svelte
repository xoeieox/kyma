<script lang="ts">
  // Import a SillyTavern chat (.jsonl): preview what it holds, say who each
  // speaker is, then make the session. Reading it for canon is a second,
  // model-using step, on by default.
  import { goto } from '$app/navigation';
  import { library } from '$lib/kyma/library-store.svelte';
  import { message as errText } from '$lib/kyma/chat';
  import { previewChat, importChat, scanCanon, type StPreview, type StSpeakerMap } from '$lib/kyma/st-chat';

  const { path, onclose }: { path: string; onclose: () => void } = $props();

  let preview = $state<StPreview | null>(null);
  let error = $state('');
  let busy = $state(false);
  let maps = $state<StSpeakerMap[]>([]);
  let playAs = $state('');
  let userName = $state('');
  let readCanon = $state(true);

  $effect(() => {
    previewChat(path)
      .then((p) => {
        preview = p;
        userName = p.user_name ?? '';
        maps = p.speakers.map((s) => ({ name: s.name, is_user: s.is_user, to: s.is_user ? 'you' : (s.suggested ?? '') }));
      })
      .catch((e) => (error = errText(e)));
  });

  const ready = $derived(maps.length > 0 && maps.every((m) => m.to !== '') && maps.some((m) => m.to !== 'you' && m.to !== 'narrator' && m.to !== playAs));
  const day = (iso: string | null) => (iso ? new Date(iso).toLocaleDateString() : '?');

  async function submit(e: Event) {
    e.preventDefault();
    if (!preview || !ready) return;
    busy = true;
    error = '';
    try {
      const done = await importChat(path, preview.sha256, maps, playAs || null, userName);
      if (readCanon) scanCanon(done.session_id).catch(() => {});
      onclose();
      await goto(`/session?id=${encodeURIComponent(done.session_id)}`);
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
    <p class="line">Import a SillyTavern chat.</p>
    {#if !preview && !error}
      <p class="quiet">Reading {path.split(/[\\/]/).pop()}…</p>
    {/if}
    {#if preview}
      <p class="quiet">
        {preview.source_name} · {preview.counts.user + preview.counts.character + preview.counts.narrator} lines ·
        {day(preview.first_at)} to {day(preview.last_at)}{preview.group ? ' · group chat' : ''}
      </p>
      {#if preview.already}
        <p class="warn">This file was imported before. Importing again makes a second session.</p>
      {/if}
      <div class="speakers">
        {#each preview.speakers as s, i (s.name + s.is_user)}
          <label class="row">
            <span class="who">{s.name}{s.is_user ? ' (you)' : ''} <small>{s.lines} lines</small></span>
            <select aria-label="Who {s.name} is" bind:value={maps[i].to}>
              <option value="" disabled>Pick who this is…</option>
              <option value="you">Me, the player</option>
              <option value="narrator">Narration</option>
              {#each library.cards as c (c.id)}
                <option value={c.id}>{c.name}</option>
              {/each}
            </select>
          </label>
        {/each}
      </div>
      <label class="row">
        <span class="who">Play as</span>
        <select aria-label="Play as" bind:value={playAs}>
          <option value="">Just a name</option>
          {#each library.cards as c (c.id)}
            <option value={c.id}>{c.name}</option>
          {/each}
        </select>
      </label>
      {#if !playAs}
        <label class="row">
          <span class="who">Your name</span>
          <input aria-label="Your name" bind:value={userName} placeholder="You" />
        </label>
      {/if}
      {#if preview.notes.length}
        <ul class="notes">
          {#each preview.notes as n}<li>{n}</li>{/each}
        </ul>
      {/if}
      <label class="check">
        <input aria-label="Read it for canon afterwards" type="checkbox" bind:checked={readCanon} />
        Read it for canon afterwards. Kyma suggests the facts the chat established, in the Canon drawer, for you to accept or deny. This uses your background model.
      </label>
    {/if}
    {#if error}
      <p class="error">✕ {error}</p>
    {/if}
    <div class="buttons">
      <button aria-label="Cancel importing the chat" type="button" class="cancel" onclick={onclose}>Cancel</button>
      <button aria-label="Import the chat" type="submit" class="k-primary add" disabled={!ready || busy}>{busy ? 'Importing…' : 'Import'}</button>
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
  .quiet,
  .notes {
    margin: 0;
    font-size: 12.5px;
    color: var(--ink2);
  }
  .notes {
    padding-left: 18px;
  }
  .warn,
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
  .row {
    display: grid;
    grid-template-columns: 1fr 1fr;
    align-items: center;
    gap: 10px;
    font-size: 13px;
  }
  .who small {
    color: var(--ink2);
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
