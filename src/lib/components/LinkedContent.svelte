<script lang="ts">
  import { resolveEntityLinks } from '$lib/tauri';
  import type { EntityMatch } from '$lib/tauri';
  import { page } from '$app/stores';

  let { text, playerMode = false }: { text: string; playerMode?: boolean } = $props();
  let matches = $state<EntityMatch[]>([]);

  $effect(() => {
    if (text) {
      resolveEntityLinks(text).then(m => { matches = m; });
    } else {
      matches = [];
    }
  });

  interface Segment {
    text: string;
    link?: { cardId: string; title: string };
  }

  let segments = $derived(buildSegments(text, matches));

  function buildSegments(t: string, m: EntityMatch[]): Segment[] {
    if (!m.length) return [{ text: t }];

    const result: Segment[] = [];
    let pos = 0;

    for (const match of m) {
      // Skip overlapping matches
      if (match.start < pos) continue;

      // Text before the match
      if (match.start > pos) {
        result.push({ text: t.slice(pos, match.start) });
      }

      // The matched entity
      result.push({
        text: t.slice(match.start, match.end),
        link: { cardId: match.card_id, title: match.card_title },
      });

      pos = match.end;
    }

    // Remaining text
    if (pos < t.length) {
      result.push({ text: t.slice(pos) });
    }

    return result;
  }

  function cardUrl(cardId: string): string {
    const wid = $page.params.wid;
    const cid = $page.params.cid;
    if (playerMode && cid) {
      return `/worlds/${wid}/campaigns/${cid}/player/${cardId}`;
    }
    return `/worlds/${wid}/cards/${cardId}`;
  }
</script>

<span class="linked-content">{#each segments as seg}{#if seg.link}<a href={cardUrl(seg.link.cardId)} class="entity-link" title={seg.link.title}>{seg.text}</a>{:else}{seg.text}{/if}{/each}</span>

<style>
  .linked-content { white-space: pre-wrap; }
  .entity-link {
    color: #c9a55a;
    text-decoration: none;
    border-bottom: 1px dotted #4a3f35;
    transition: border-color 0.2s;
  }
  .entity-link:hover {
    border-bottom-color: #c9a55a;
  }
</style>
