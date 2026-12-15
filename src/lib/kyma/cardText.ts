// Card text → readable blocks for the Reader. Almost every card in the wild
// is written for SillyTavern, not Kyma: XML-ish section tags, [bracketed
// instructions], W++/PList trait lists, markdown, "Key: value" sheets and
// unbroken walls of prose. This turns that into headings, paragraphs, trait
// chips, key/value rows and lists for display only; the stored card and the
// prompt keep the text verbatim.

import { proseHtml } from './prose';

export type Block =
  | { t: 'h'; text: string }
  | { t: 'p'; html: string }
  | { t: 'note'; html: string }
  | { t: 'chips'; label: string; items: string[] }
  | { t: 'kv'; rows: [string, string][] }
  | { t: 'list'; items: string[] }
  | { t: 'rule' };

const ESC: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
const esc = (s: string) => s.replace(/[&<>"']/g, (c) => ESC[c]);

/** Inline formatting for one paragraph (voices, bold), without the <p>. */
function inline(text: string): string {
  return proseHtml(text).replace(/^<p>|<\/p>$/g, '').replace(/<\/p><p>/g, '<br><br>');
}

/** "{{char}}'s info" → "Demolia's info"; tidy a tag name into a heading. */
function headingOf(raw: string): string {
  const t = raw.replace(/[_-]+/g, ' ').replace(/\s+/g, ' ').trim();
  return t.charAt(0).toUpperCase() + t.slice(1);
}

/** Split a long unbroken paragraph into runs of about three sentences. */
function breakWall(par: string): string[] {
  if (par.length < 700) return [par];
  const sentences = par.split(/(?<=[.!?…]["”'’)]?)\s+(?=["“(]?[A-Z{])/);
  if (sentences.length < 4) return [par];
  const out: string[] = [];
  let cur = '';
  for (const s of sentences) {
    cur = cur ? `${cur} ${s}` : s;
    if (cur.length > 320) {
      out.push(cur);
      cur = '';
    }
  }
  if (cur) {
    if (out.length && cur.length < 120) out[out.length - 1] += ` ${cur}`;
    else out.push(cur);
  }
  return out;
}

/** "(A+B+C)", "[A, B; C]", "Traits: A, B, C" → items, when they're short. */
function traitList(s: string): string[] | null {
  const inner = s.replace(/^[([{]\s*|\s*[)\]}]$/g, '');
  const sep = inner.includes('+') ? /\s*\+\s*/ : inner.includes(';') ? /\s*;\s*/ : /\s*,\s*/;
  const items = inner.split(sep).map((x) => x.replace(/^["“]|["”]$/g, '').trim()).filter(Boolean);
  if (items.length < 3 || items.some((x) => x.length > 80 || /\.(\s|$)/.test(x))) return null;
  if (items.filter((x) => x.length <= 40).length < items.length * 0.8) return null;
  return items;
}

/** W++ style "Key(value) Key2(value2)" → rows, when that's what the line is. */
function wpp(line: string): [string, string][] | null {
  const re = /([A-Z][\w /'’&-]{1,30}?)\s*\(((?:[^()]|\([^()]*\))*)\)/g;
  const rows: [string, string][] = [];
  let covered = 0;
  for (const m of line.matchAll(re)) {
    rows.push([m[1].trim(), m[2].trim()]);
    covered += m[0].length;
  }
  if (!rows.length || covered < line.length * 0.85) return null;
  // One "Key(value)" alone must hug its paren, so "She smiled (softly)" stays prose.
  if (rows.length === 1 && !/^[^(]*\S\(/.test(line)) return null;
  return rows;
}

/** A sheet value: "[A + B + C]" → chips (short) or a list (long); a long
 *  bracketed passage → paragraphs; anything else inline. */
function sheetValue(v: string): string {
  const inner = v.match(/^\[([\s\S]*)\]$/)?.[1]?.trim() ?? v;
  const parts = inner.split(/\s+\+\s+/).map((x) => x.trim()).filter(Boolean);
  if (parts.length >= 2) {
    if (parts.every((x) => x.length <= 60) && parts.filter((x) => x.length <= 40).length >= parts.length * 0.8) return parts.map((x) => `<span class="chip">${inline(x)}</span>`).join(' ');
    return `<ul>${parts.map((x) => `<li>${inline(x)}</li>`).join('')}</ul>`;
  }
  return breakWall(inner).map(inline).join('<br><br>');
}

/** "Key: value; Key: [A + B]; …" all on one line (a common card style). */
function sheet(par: string): [string, string][] | null {
  const segs = par.split(/;\s*(?=[A-Z][\w '’-]{1,30}:\s)/);
  if (segs.length < 3) return null;
  const rows: [string, string][] = [];
  for (const seg of segs) {
    const m = seg.trim().replace(/;$/, '').match(/^([A-Z][\w '’-]{1,30}):\s*([\s\S]+)$/);
    if (!m) return null;
    rows.push([m[1].trim(), sheetValue(m[2].trim())]);
  }
  return rows;
}

const KV = /^([A-Z{][\w{}'’ ./&-]{1,38}?)\s*[:=]\s*(.*)$/;

export function cardBlocks(text: string, name: string, user = 'you'): Block[] {
  const src = text
    .replace(/\r\n?/g, '\n')
    .replace(/\{\{char\}\}|<BOT>/gi, name)
    .replace(/\{\{user\}\}|<USER>/gi, user)
    // Remote images: never fetched; keep their alt text as a mention.
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, (_m, alt) => (alt ? `(image: ${alt})` : ''))
    .trim();
  const blocks: Block[] = [];
  const paras = src.split(/\n\s*\n+/);

  for (const raw of paras) {
    const rowsS = sheet(raw.replace(/\s*\n\s*/g, ' ').trim());
    if (rowsS) {
      blocks.push({ t: 'kv', rows: rowsS });
      continue;
    }
    const lines = raw.split('\n').map((l) => l.trim()).filter(Boolean);
    let buf: string[] = [];
    const flush = () => {
      if (!buf.length) return;
      for (const p of breakWall(buf.join(' '))) {
        const runin = p.match(/^([A-Z][\w'’ ]{2,40}):\s+(.{20,})$/s);
        blocks.push({
          t: 'p',
          html: runin ? `<b class="runin">${esc(runin[1])}.</b> ${inline(runin[2])}` : inline(p)
        });
      }
      buf = [];
    };

    for (let i = 0; i < lines.length; i++) {
      const line = lines[i];
      // Section tags: <Guideline>, <Demolia's info>; closing tags vanish.
      // <START> separates example dialogues in ST cards.
      if (/^<start>$/i.test(line)) {
        flush();
        blocks.push({ t: 'rule' });
        continue;
      }
      const open = line.match(/^<([^/<>][^<>]{0,48})>$/);
      if (open) {
        flush();
        blocks.push({ t: 'h', text: headingOf(open[1]) });
        continue;
      }
      if (/^<\/[^<>]{1,50}>$/.test(line)) {
        flush();
        continue;
      }
      // A tag wrapped round one line: <tone>wry</tone>
      const wrapped = line.match(/^<([^/<>]{1,40})>(.+)<\/\1>$/);
      if (wrapped) {
        flush();
        blocks.push({ t: 'kv', rows: [[headingOf(wrapped[1]), inline(wrapped[2])]] });
        continue;
      }
      if (/^([-*_=])\1{2,}$/.test(line)) {
        flush();
        blocks.push({ t: 'rule' });
        continue;
      }
      const md = line.match(/^#{1,6}\s*([^#\s].{0,80})$/) ?? line.match(/^\*{2,3}([^*]{2,60})\*{2,3}:?$/) ?? line.match(/^__([^_]{2,60})__$/);
      if (md) {
        flush();
        blocks.push({ t: 'h', text: md[1].replace(/:$/, '').trim() });
        continue;
      }
      // [Instructions to the model] on their own line.
      const bracket = line.match(/^\[(.{12,})\]$/s);
      if (bracket && !traitList(line)) {
        flush();
        blocks.push({ t: 'note', html: inline(bracket[1]) });
        continue;
      }
      // (A+B+C) or [A, B, C] trait lists, optionally "Label: (…)".
      const labelled = line.match(/^([^:()[\]]{2,40}):\s*([([{].+[)\]}])$/);
      const bare = /^[([{].+[)\]}]$/.test(line) ? line : null;
      const items = traitList(labelled?.[2] ?? bare ?? '');
      if (items) {
        flush();
        blocks.push({ t: 'chips', label: labelled ? labelled[1].trim() : '', items });
        continue;
      }
      const rowsW = wpp(line);
      if (rowsW) {
        flush();
        const rows = rowsW.map(([k, v]): [string, string] => [k, inline(v)]);
        const prev = blocks.at(-1);
        if (prev?.t === 'kv' && i > 0) prev.rows.push(...rows);
        else blocks.push({ t: 'kv', rows });
        continue;
      }
      // Bullets: consecutive lines.
      if (/^([-*•‣◦]|\d+[.)])\s+/.test(line)) {
        flush();
        const list: string[] = [];
        while (i < lines.length && /^([-*•‣◦]|\d+[.)])\s+/.test(lines[i])) {
          list.push(inline(lines[i].replace(/^([-*•‣◦]|\d+[.)])\s+/, '')));
          i++;
        }
        i--;
        blocks.push({ t: 'list', items: list });
        continue;
      }
      // Key: value sheets — two or more such lines in a row.
      if (KV.test(line) && line.length < 220 && i + 1 < lines.length && KV.test(lines[i + 1])) {
        flush();
        const rows: [string, string][] = [];
        while (i < lines.length && KV.test(lines[i]) && lines[i].length < 220) {
          const m = lines[i].match(KV)!;
          rows.push([m[1].trim(), m[2].trim() ? inline(m[2].trim()) : '<span class="blank">—</span>']);
          i++;
        }
        i--;
        blocks.push({ t: 'kv', rows });
        continue;
      }
      buf.push(line);
    }
    flush();
  }
  // Drop a heading that ends the text with nothing under it.
  while (blocks.at(-1)?.t === 'h' || blocks.at(-1)?.t === 'rule') blocks.pop();
  return blocks;
}
