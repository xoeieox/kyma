// Readings held by the browser dev stand-ins (dev-cast, dev-library), and a
// pretend background reader. WIRED LOCALLY: no model is called; a "read"
// waits a moment and proposes a fixed reading, for layout work only.

import type { QueueView, Reading, ReadingLabel } from './contracts';

export const devReadings = new Map<string, Reading>();

export function devLabel(id: string): ReadingLabel {
  const r = devReadings.get(id);
  if (!r) return 'none';
  return r.how === 'assisted' && r.status === 'pending' ? 'unreviewed' : r.how;
}

type Listener = (q: QueueView) => void;
const listeners = new Set<Listener>();
const queue: string[] = [];
let current: string | null = null;

export const devQueue = (): QueueView => ({ reading: current, queued: [...queue], failed: [], lane: 'utility' });
const tell = () => listeners.forEach((l) => l(devQueue()));

export function devOnChanged(cb: Listener) {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

const PROPOSALS = [
  ['truth-above-all', 'nurturing', 'duty-over-desire', 'stoic-acceptance'],
  ['strategic-deception', 'risk-taking', 'survival-instinct', 'social-charm'],
  ['curiosity-driven-exploration', 'joyful-optimism', 'loyal-companionship', 'humor-as-defense']
];

function propose(id: string, hash: string): Reading {
  const pick = PROPOSALS[[...id].reduce((s, ch) => s + ch.charCodeAt(0), 0) % PROPOSALS.length];
  const ws = [0.35, 0.3, 0.2, 0.15];
  return {
    character_id: id,
    primary: pick.map((p, i) => ({ primitive_id: p, weight: ws[i] })),
    shadow: [{ primitive_id: 'wrath', weight: 0.15 }],
    holds_to: [],
    how: 'assisted',
    catalog_hash: hash,
    status: 'pending',
    inherited_from: null,
    updated_at: new Date().toISOString(),
    notes: Object.fromEntries(pick.map((p) => [p, { rationale: 'Dev stand-in.', manifestation: `How ${p} shows (dev stand-in).` }])),
    method: { lane: 'utility', model: 'dev', prompt_version: 'kyma-read-1' }
  };
}

export function devRequest(ids: string[], hash: string, known: Set<string>) {
  for (const id of ids) if (!queue.includes(id) && id !== current) queue.push(id);
  tell();
  const run = () => {
    if (current || !queue.length) return;
    current = queue.shift()!;
    tell();
    setTimeout(() => {
      // Only real primitive ids are kept, like the engine does.
      const r = propose(current!, hash);
      r.primary = r.primary.filter((w) => known.has(w.primitive_id));
      if (!devReadings.has(current!) || devReadings.get(current!)!.status === 'pending') devReadings.set(current!, r);
      current = null;
      tell();
      run();
    }, 1500);
  };
  run();
}
