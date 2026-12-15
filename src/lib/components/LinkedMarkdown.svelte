<script lang="ts">
  import { resolveEntityLinks, getPlayerWorldCard } from '$lib/tauri';
  import type { EntityMatch, WorldCard } from '$lib/tauri';
  import { renderMarkdown } from '$lib/markdown';

  let { text }: { text: string } = $props();

  let matches = $state<EntityMatch[]>([]);
  let popover = $state<{ card: WorldCard; top: number; left: number } | null>(null);
  let loadingCardId = $state<string | null>(null);

  $effect(() => {
    if (text && text.trim()) {
      resolveEntityLinks(text).then(m => { matches = m; }).catch(() => { matches = []; });
    } else {
      matches = [];
    }
  });

  function escapeHtml(s: string): string {
    return s
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  function annotate(raw: string, ms: EntityMatch[]): string {
    if (!ms.length) return raw;
    // Sort by start, drop overlapping (same logic as LinkedContent)
    const sorted = [...ms].sort((a, b) => a.start - b.start);
    let out = '';
    let pos = 0;
    for (const m of sorted) {
      if (m.start < pos) continue;
      if (m.start > pos) out += raw.slice(pos, m.start);
      const shown = raw.slice(m.start, m.end);
      out += `<button type="button" class="entity-inline" data-card-id="${escapeHtml(m.card_id)}" title="${escapeHtml(m.card_title)}">${escapeHtml(shown)}</button>`;
      pos = m.end;
    }
    if (pos < raw.length) out += raw.slice(pos);
    return out;
  }

  let html = $derived(renderMarkdown(annotate(text ?? '', matches)));

  async function handleClick(e: MouseEvent) {
    const target = (e.target as HTMLElement)?.closest('.entity-inline') as HTMLElement | null;
    if (!target) return;
    e.preventDefault();
    e.stopPropagation();
    const cardId = target.dataset.cardId;
    if (!cardId) return;
    if (popover && popover.card.id === cardId) {
      popover = null;
      return;
    }
    const rect = target.getBoundingClientRect();
    loadingCardId = cardId;
    try {
      const card = await getPlayerWorldCard(cardId);
      if (card) {
        popover = {
          card,
          top: rect.bottom + window.scrollY + 6,
          left: rect.left + window.scrollX,
        };
      } else {
        popover = null;
      }
    } catch {
      popover = null;
    } finally {
      loadingCardId = null;
    }
  }

  function closePopover() {
    popover = null;
  }

  function handleOverlayKey(e: KeyboardEvent) {
    if (e.key === 'Escape') closePopover();
  }
</script>

<svelte:window onkeydown={handleOverlayKey} />

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="linked-md" onclick={handleClick}>{@html html}</div>

{#if popover}
  <button
    type="button"
    class="popover-overlay"
    aria-label="Close card preview"
    onclick={closePopover}
  ></button>
  <div
    class="entity-popover"
    role="dialog"
    aria-labelledby="entity-popover-title"
    style="top: {popover.top}px; left: {popover.left}px"
  >
    <div class="ep-head">
      <span class="ep-type">{popover.card.card_type}</span>
      <button class="ep-close" type="button" onclick={closePopover} aria-label="Close">×</button>
    </div>
    <h4 id="entity-popover-title">{popover.card.title}</h4>
    <p class="ep-content">{popover.card.content}</p>
    {#if popover.card.content_learned}
      <p class="ep-learned"><span class="ep-learned-label">Learned:</span> {popover.card.content_learned}</p>
    {/if}
  </div>
{/if}

<style>
  .linked-md :global(.entity-inline) {
    display: inline;
    background: none;
    border: none;
    padding: 0;
    margin: 0;
    color: #c9a55a;
    font: inherit;
    cursor: pointer;
    border-bottom: 1px dotted #4a3f35;
    transition: border-color 0.2s, color 0.15s;
  }
  .linked-md :global(.entity-inline:hover) {
    border-bottom-color: #c9a55a;
    color: #d4b470;
  }

  .popover-overlay {
    position: fixed; inset: 0;
    background: transparent; border: none; padding: 0; margin: 0;
    cursor: default;
    z-index: 500;
  }

  .entity-popover {
    position: absolute;
    z-index: 501;
    max-width: 340px;
    padding: 0.75rem 0.85rem;
    background: #1a1a1a;
    border: 1px solid #4a3f35;
    border-left: 3px solid #c9a55a;
    border-radius: 6px;
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.6);
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    font-size: 0.85rem;
  }
  .ep-head {
    display: flex; align-items: center; gap: 0.4rem;
    margin-bottom: 0.1rem;
  }
  .ep-type {
    font-size: 0.65rem; letter-spacing: 0.08em; text-transform: uppercase;
    color: #8b8680;
    padding: 0.1rem 0.35rem;
    background: #252525;
    border-radius: 3px;
  }
  .ep-close {
    margin-left: auto;
    background: none; border: none;
    color: #6b6560; font-size: 1.2rem;
    cursor: pointer; padding: 0; line-height: 1;
  }
  .ep-close:hover { color: #e85050; }

  .entity-popover h4 {
    margin: 0; font-size: 1rem; color: #f0ece4; font-weight: 500;
  }
  .ep-content {
    margin: 0; color: #d0ccc5; line-height: 1.55;
  }
  .ep-learned {
    margin: 0.3rem 0 0;
    padding: 0.35rem 0.5rem;
    background: #1e2318;
    border: 1px solid #2e3520;
    border-radius: 4px;
    color: #b5c09a;
    line-height: 1.5;
    font-size: 0.8rem;
  }
  .ep-learned-label {
    font-size: 0.65rem; letter-spacing: 0.08em; text-transform: uppercase;
    color: #8ba55a; margin-right: 0.35rem;
  }
</style>
