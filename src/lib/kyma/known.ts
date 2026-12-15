// Hover knowledge in the chat log (K1, D-236). Words the story knows are
// marked in a line's rendered HTML; hovering one shows what the player's
// character knows about it. Only things the character knows are listed
// (`lore_known`), so a mark never gives away what they don't.

import type { Known } from './lore';

const ESC_RE = /[.*+?^${}()|[\]\\]/g;
const escRe = (s: string) => s.replace(ESC_RE, '\\$&');
const escHtml = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

export interface Matcher {
  re: RegExp;
  /** Lowercased term → index into `known`. */
  index: Map<string, number>;
}

/** One pattern for every term, longest first, matched as whole words. */
export function matcher(known: Known[]): Matcher | null {
  const index = new Map<string, number>();
  known.forEach((k, i) => {
    for (const t of k.terms) {
      const lc = t.trim().toLowerCase();
      if (lc.length >= 3 && !index.has(lc)) index.set(lc, i);
    }
  });
  if (!index.size) return null;
  // Terms are matched against escaped HTML text, so escape them the same way.
  const terms = [...index.keys()].sort((a, b) => b.length - a.length).map((t) => escRe(escHtml(t)));
  const re = new RegExp(`(?<![\\p{L}\\p{N}'])(${terms.join('|')})(?![\\p{L}\\p{N}'])`, 'giu');
  return { re, index };
}

const unesc = (s: string) => s.replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&amp;/g, '&');

/** The HTML with each known thing's first mention wrapped in a `.known`
 *  span (`data-known` = its index). Text inside tags and zero-size markers
 *  is left alone. */
export function markKnown(html: string, m: Matcher | null, known: Known[]): string {
  if (!m) return html;
  const seen = new Set<number>();
  let out = '';
  let inMark = 0;
  // Split into tags and text; mark text only.
  for (const part of html.split(/(<[^>]+>)/)) {
    if (part.startsWith('<')) {
      if (/^<span class="mk"/.test(part)) inMark++;
      else if (inMark && part === '</span>') inMark--;
      out += part;
      continue;
    }
    if (inMark || !part) {
      out += part;
      continue;
    }
    out += part.replace(m.re, (hit) => {
      const i = m.index.get(unesc(hit).toLowerCase());
      if (i === undefined || seen.has(i)) return hit;
      seen.add(i);
      return `<span class="known" tabindex="0" data-known="${i}" aria-label="What you know about ${escHtml(known[i].title)}">${hit}</span>`;
    });
  }
  return out;
}
