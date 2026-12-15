<script lang="ts">
  // Paste JSON… (not designed yet in the addendum; uses the Connect card's
  // field style as the addendum suggests).
  import { clearDraft, draft as keep } from '$lib/kyma/drafts';
  import { library } from '$lib/kyma/library-store.svelte';

  const { onclose }: { onclose: () => void } = $props();
  let text = $state('');
  let area: HTMLTextAreaElement;

  $effect(() => area.focus());

  async function submit(e: Event) {
    e.preventDefault();
    if (!text.trim()) return;
    onclose();
    clearDraft('paste-card');
    await library.importText(text);
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions, a11y_no_noninteractive_element_interactions -->
<div class="scrim" role="presentation" onclick={onclose}>
  <form class="card" onsubmit={submit} onclick={(e) => e.stopPropagation()} onkeydown={(e) => e.key === 'Escape' && onclose()}>
    <div class="mark"><span class="diamond" aria-hidden="true"></span>KYMA</div>
    <p class="line">Paste a character card's JSON.</p>
    <label class="field">
      <span>Card JSON</span>
      <textarea aria-label="Card JSON" bind:this={area} bind:value={text} use:keep={{ key: 'paste-card', value: text }} rows="9" spellcheck="false"
        placeholder={'{ "spec": "chara_card_v2", "data": { "name": … } }'}></textarea>
    </label>
    <div class="buttons">
      <button aria-label="Cancel pasting" type="button" class="cancel" onclick={onclose}>Cancel</button>
      <button aria-label="Add to roster" type="submit" class="k-primary add" disabled={!text.trim()}>Add to roster</button>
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
    width: 460px;
    border-radius: 16px;
    padding: 28px;
    background: var(--panel);
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.18);
    display: flex;
    flex-direction: column;
    gap: 14px;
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
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13px;
    font-weight: 700;
    color: var(--ink2);
  }
  textarea {
    background: var(--raise);
    border: 1.5px solid var(--edge);
    border-radius: 8px;
    padding: 10px 12px;
    font: 13px/1.45 var(--mono);
    color: var(--ink);
    resize: vertical;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .cancel {
    font-size: 13.5px;
    padding: 8px 12px;
    color: var(--ink2);
  }
  .add {
    font-size: 13.5px;
    padding: 8px 16px;
  }
  .add:disabled {
    background: transparent;
    border: 1.5px solid var(--line);
    color: var(--muted);
    cursor: default;
  }
</style>
