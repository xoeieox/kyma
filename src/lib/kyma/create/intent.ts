// The front page's guess at what you're making. Local and CPU-only (build plan
// r5 §3: a model call per keystroke would break the no-model rule): a keyword
// scorer, plus pulled-in material as a nudge. It only ever guesses; your chip
// pick overrides it, and nothing is sent until you press Start.

import type { EntityKind } from './contracts';

type Guessable = Exclude<EntityKind, 'pack' | 'lore'>;

const WORDS: Record<Guessable, string[]> = {
  character: [
    'who', 'she', 'he', 'they', 'her', 'his', 'girl', 'boy', 'man', 'woman', 'apprentice', 'keeper', 'knight',
    'witch', 'priest', 'priestess', 'thief', 'merchant', 'trader', 'sailor', 'captain', 'queen', 'king', 'prince',
    'princess', 'healer', 'hunter', 'bard', 'smith', 'mage', 'wizard', 'soldier', 'mercenary', 'sellsword', 'widow',
    'orphan', 'daughter', 'son', 'mother', 'father', 'sister', 'brother', 'friend', 'rival', 'lover', 'stranger',
    'named', 'years old', 'nineteen', 'young', 'old', 'retired', 'courier', 'innkeeper', 'shepherd', 'monk', 'nun'
  ],
  scene: [
    'scene', 'when', 'meets', 'meet', 'arrives', 'after the', 'before the', 'during', 'night', 'storm', 'chase',
    'fight', 'duel', 'heist', 'ambush', 'dinner', 'wedding', 'funeral', 'argument', 'encounter', 'confrontation',
    'opening', 'goes sideways', 'reunion'
  ],
  world: [
    'world', 'kingdom', 'realm', 'empire', 'continent', 'land', 'lands', 'planet', 'gods', 'pantheon', 'cosmos',
    'archipelago', 'nations', 'age of', 'era', 'where the sun', 'setting where', 'a place where magic'
  ],
  item: [
    'sword', 'blade', 'dagger', 'rod', 'staff', 'wand', 'ring', 'amulet', 'necklace', 'cloak', 'armour', 'armor',
    'shield', 'potion', 'scroll', 'tome', 'key', 'lantern', 'relic', 'artifact', 'artefact', 'gem', 'sapphire',
    'crown', 'bow', 'that launches', 'that grants', 'enchanted'
  ],
  monster: [
    'monster', 'monsters', 'beast', 'creature', 'wolf', 'wolves', 'troll', 'goblin', 'goblins', 'ogre', 'dragon',
    'spider', 'golem', 'construct', 'robot', 'automaton', 'ooze', 'slime', 'skeleton', 'zombie', 'undead', 'ghoul',
    'wyvern', 'kraken', 'octopus', 'tentacle', 'tentacled', 'bestiary', 'stat block', 'horde', 'swarm'
  ],
  setting: [
    'tavern', 'inn', 'room', 'house', 'shop', 'temple', 'tower', 'lighthouse', 'harbour', 'harbor', 'market',
    'village', 'town', 'city', 'castle', 'forest', 'cave', 'ship', 'island', 'library', 'ruins', 'street', 'camp'
  ]
};

export interface Guess {
  kind: Guessable | null;
  /** The line under the chips: "sounds like a character" etc. */
  line: string;
}

const ARTICLE: Record<Guessable, string> = {
  character: 'a character',
  scene: 'a scene',
  world: 'a world',
  item: 'an item',
  setting: 'a setting',
  monster: 'a monster'
};

function score(text: string, words: string[]) {
  let s = 0;
  for (const w of words) {
    const re = new RegExp(`(^|[^a-z])${w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}([^a-z]|$)`, 'i');
    if (re.test(text)) s += w.includes(' ') ? 2 : 1;
  }
  return s;
}

export function guessKind(text: string, tokens: number, tokenKinds: EntityKind[] = []): Guess {
  const t = text.trim().toLowerCase();
  const pulled = tokens ? `${tokens} ${tokens === 1 ? 'piece' : 'pieces'} pulled in · ` : '';
  if (!t && !tokens) return { kind: null, line: '' };
  const scores = (Object.keys(WORDS) as Guessable[]).map((k) => {
    let s = score(t, WORDS[k]);
    // "a … who …" is the commonest way to describe a person.
    if (k === 'character' && /\b(a|an|the)\s+[\w'’-]+.*\bwho\b/.test(t)) s += 2;
    // Places are somewhere you are: "in the", "at a".
    if (k === 'setting' && /\b(in|at|inside)\s+(a|an|the)\b/.test(t)) s += 1;
    return { k, s };
  });
  // One person pulled in suggests a character; two or more, a scene with them in it.
  const people = tokenKinds.filter((k) => k === 'character').length;
  if (people === 1) scores.find((x) => x.k === 'character')!.s += 1;
  else if (people > 1) scores.find((x) => x.k === 'scene')!.s += 2;
  scores.sort((a, b) => b.s - a.s);
  const [top, next] = scores;
  if (!top.s || top.s === next.s) return { kind: null, line: `${pulled}not sure yet, keep going` };
  return { kind: top.k, line: `${pulled}sounds like ${ARTICLE[top.k]}` };
}

/** Lowercase words of three letters or more, for library matching. */
export function keywords(text: string): string[] {
  const stop = new Set(['the', 'and', 'who', 'that', 'with', 'for', 'her', 'his', 'she', 'from', 'into', 'this', 'was', 'has']);
  const words = (text.toLowerCase().match(/[\p{L}\p{N}'’-]{3,}/gu) ?? []).map((w) => w.replace(/['’]s?$/, ''));
  return [...new Set(words)].filter((w) => w.length >= 3 && !stop.has(w));
}

/** How well a piece of text matches the typed keywords (0 = not at all). */
export function matchScore(words: string[], name: string, rest: string): number {
  if (!words.length) return 0;
  const n = name.toLowerCase();
  const r = rest.toLowerCase();
  let s = 0;
  for (const w of words) {
    // Match at the start of a word, so "keep" finds "keeper" but "art" skips "heart".
    const at = new RegExp(`(^|[^\\p{L}\\p{N}])${w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`, 'u');
    if (at.test(n)) s += 3;
    else if (at.test(r)) s += 1;
  }
  return s;
}
