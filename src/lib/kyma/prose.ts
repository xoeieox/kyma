// Chat prose → safe HTML. Role-play text carries three voices, and each
// renders as its own semantic span with its own colour token (chat research
// G4), never by colour alone:
//   *emote*         → <span class="emote">  italic, --emote
//   "speech"        → <span class="speech"> quoted, --speech
//   everything else → narration, --ink
// **strong** stays bold. The `*` markers stay in the DOM at zero size, so
// copying a reply gives back the raw text. An unclosed marker runs to the end
// of its paragraph, which is also what lets a half-typed reply render well.
// An out-of-character aside, `(( … ))`, is its own run: its text is not parsed
// for *emote* or "speech", and it renders as <span class="ooc-inline">.
// In the player's own lines (`thoughts`), {a thought} renders as
// <span class="thought">, its braces kept at zero size like the asterisks
// (turn beats, D-119). `{{macros}}` are never thoughts. A thought Kyma found
// in unmarked prose is wrapped in U+E000 … U+E001 by `withThoughts`, which
// render as nothing.

const ESC: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
const esc = (s: string) => s.replace(/[&<>"']/g, (c) => ESC[c]);

interface Run {
  text: string;
  thought: boolean;
  emote: boolean;
  speech: boolean;
  strong: boolean;
  mark: boolean;
  ooc: boolean;
}

const THINK_OPEN = '\uE000';
const THINK_CLOSE = '\uE001';

function runs(par: string, thoughts = false): Run[] {
  const out: Run[] = [];
  let thought = false;
  let emote = false;
  let speech = false;
  let strong = false;
  const push = (text: string, mark = false, ooc = false) => {
    const last = out.at(-1);
    if (last && !mark && !ooc && !last.mark && !last.ooc && last.thought === thought && last.emote === emote && last.speech === speech && last.strong === strong) {
      last.text += text;
    } else {
      out.push({ text, thought, emote, speech, strong, mark, ooc });
    }
  };
  for (let i = 0; i < par.length; i++) {
    const c = par[i];
    const close = c === '(' && par[i + 1] === '(' ? par.indexOf('))', i + 2) : -1;
    if (close > i + 1 && par.slice(i + 2, close).trim()) {
      // Out of character: taken whole, with its markers, and not parsed further.
      push(par.slice(i, close + 2), false, true);
      i = close + 1;
    } else if (c === THINK_OPEN || c === THINK_CLOSE) {
      thought = c === THINK_OPEN;
    } else if (thoughts && c === '{' && !thought && par[i + 1] !== '{' && par[i - 1] !== '{') {
      thought = true;
      push('{', true);
    } else if (thoughts && c === '}' && thought) {
      push('}', true);
      thought = false;
    } else if (c === '*' && par[i + 1] === '*') {
      push('**', true);
      strong = !strong;
      i++;
    } else if (c === '*') {
      push('*', true);
      emote = !emote;
    } else if ((c === '"' && !speech) || (c === '“' && !speech)) {
      speech = true;
      push(c);
    } else if ((c === '"' || c === '”') && speech) {
      push(c);
      speech = false;
    } else {
      push(c);
    }
  }
  return out;
}

const IMG = /!\[([^\]]*)\]\([^)\s]*\)/g;

function runHtml(r: Run): string {
  // Remote images in card text are never fetched; their alt text stays as a mention.
  const body = esc(r.text)
    .replace(IMG, (_m, alt) => `<span class="img-ref">[image${alt ? `: ${alt}` : ''}]</span>`)
    .replace(/\n/g, '<br>');
  if (r.mark) return `<span class="mk">${body}</span>`;
  const cls = r.ooc ? 'ooc-inline' : [r.thought && 'thought', r.emote && 'emote', r.speech && 'speech'].filter(Boolean).join(' ');
  let html = cls ? `<span class="${cls}">${body}</span>` : body;
  if (r.strong) html = `<strong>${html}</strong>`;
  return html;
}

/** Paragraphs (blank-line separated) as <p>, voices as spans. */
export function proseHtml(text: string, thoughts = false): string {
  return text
    .replace(/\r\n?/g, '\n')
    .trim()
    .split(/\n\s*\n+/)
    .map((par) => `<p>${runs(par.trim(), thoughts).map(runHtml).join('')}</p>`)
    .join('');
}

/** A sentence as the engine split it, found again in the text as typed:
 *  the engine drops `*` stress marks and evens out spaces. */
function sentenceAt(text: string, sentence: string, from: number): [number, number] | null {
  const pat = [...sentence.trim()]
    .map((ch) => (/\s/.test(ch) ? '\\*{0,2}\\s+' : '\\*{0,2}' + ch.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')))
    .join('');
  const re = new RegExp(pat, 'g');
  re.lastIndex = from;
  const m = re.exec(text);
  return m ? [m.index, m.index + m[0].length] : null;
}

/** A player line with the thoughts its reading found marked for proseHtml.
 *  `beats` is the line's kept reading; a line with none comes back as is. */
export function withThoughts(text: string, beats: { kind: string; text: string }[] | null): string {
  if (!beats) return text;
  let out = '';
  let at = 0;
  for (const b of beats.filter((b) => b.kind === 'think')) {
    // Found sentence by sentence, marked as one run from the first to the last.
    const sentences = b.text.match(/[^.!?…]+(?:[.!?…]+(?=\s|$)|$)/g) ?? [b.text];
    let span: [number, number] | null = null;
    let from = at;
    for (const s of sentences) {
      if (!s.trim()) continue;
      const hit = sentenceAt(text, s, from);
      if (!hit) continue;
      span = span ? [span[0], hit[1]] : hit;
      from = hit[1];
    }
    if (!span) continue;
    out += text.slice(at, span[0]) + THINK_OPEN + text.slice(span[0], span[1]) + THINK_CLOSE;
    at = span[1];
  }
  return out + text.slice(at);
}

/** One-line plain text for excerpts and previews: no emphasis marks, no
 *  inline images, whitespace collapsed. */
export function plainText(text: string): string {
  return text
    .replace(/!\[[^\]]*\]\([^)]*\)/g, ' ')
    .replace(/[*\uE000\uE001]+/g, '')
    .replace(/\s+/g, ' ')
    .trim();
}

/** Paragraph count, for "Read on · N more paragraphs". */
export const paragraphs = (text: string) => text.trim().split(/\n\s*\n+/).filter(Boolean).length;

/** "≈ N min read" at ~230 words a minute; nothing for short replies. */
export function readTime(text: string): string {
  const words = text.trim().split(/\s+/).length;
  if (words < 115) return '';
  return `≈ ${Math.max(1, Math.round(words / 230))} min read`;
}

/** {{char}} / {{user}} for previews (the backend resolves them for real). */
export function resolveMacros(text: string, char: string, user: string): string {
  return text
    .replace(/\{\{char\}\}|<BOT>/gi, char)
    .replace(/\{\{user\}\}|<USER>/gi, user);
}

/** A reply arriving: the same HTML as proseHtml, with every word after the
 *  first `skipWords` wrapped to fade in on a stagger, so the text flows in
 *  top to bottom rather than typing. Returns the HTML and the total time. */
export function flowHtml(text: string, skipWords = 0, maxMs = 2600): { html: string; ms: number } {
  const html = proseHtml(text);
  const pieces = html.split(/(<[^>]+>)/);
  const total = (text.match(/[^\s*]+/g) ?? []).length - skipWords;
  const step = Math.max(6, Math.min(40, maxMs / Math.max(1, total)));
  let n = 0;
  let k = 0;
  const out = pieces.map((p) => {
    if (p.startsWith('<')) return p;
    return p.replace(/[^\s]+\s*/g, (w) => {
      if (/^\*+\s*$/.test(w)) return w;
      if (n++ < skipWords) return w;
      return `<span class="flow" style="animation-delay:${Math.round(k++ * step)}ms">${w}</span>`;
    });
  });
  return { html: out.join(''), ms: Math.round(k * step) + 450 };
}

/** Words in a text, counted the way flowHtml counts them. */
export const wordCount = (text: string) => (text.match(/[^\s*]+/g) ?? []).length;

// Out-of-character lines. A player message is OOC when the whole message is
// wrapped in `(( … ))`, or starts with `/ooc `. The text still goes to the
// model unchanged; this only decides how the line is shown.
const OOC_WRAP = /^\(\(\s*([\s\S]*?)\s*\)\)$/;
const OOC_CMD = /^\/ooc\s+([\s\S]*)$/i;

/** The inner text of an out-of-character message, or null if it is in character. */
export function oocOf(text: string): string | null {
  const t = text.trim();
  const wrap = OOC_WRAP.exec(t);
  // `((a)) and ((b))` is two asides, not one OOC line.
  if (wrap && wrap[1] && !wrap[1].includes('))')) return wrap[1];
  const cmd = OOC_CMD.exec(t);
  if (cmd && cmd[1].trim()) return cmd[1].trim();
  return null;
}

/** An OOC message as HTML, with its `((` `))` markers kept visible. */
export function oocHtml(text: string): string {
  const inner = oocOf(text);
  const shown = inner === null ? text.trim() : `(( ${inner} ))`;
  return esc(shown).replace(/\r\n?|\n/g, '<br>');
}
