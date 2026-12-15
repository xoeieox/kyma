// The design handoff's placeholder content (Maud, Lenore, the material list),
// for /dev/create and the browser dev stand-in. Screenshot parity only;
// nothing here is in the app's data.

import type { CheckedCard, Draft, ImportCheck } from './contracts';
import { emptyFields } from './contracts';

export const maudDraft = (): Draft => ({
  id: 'fixture-maud',
  kind: 'character',
  fields: {
    ...emptyFields(),
    name: 'Maud',
    description:
      'Second hand on the Saltmarsh ferry. Nineteen, sunburnt, quick with rope and slow to trust a coin she hasn’t counted.',
    tagline: 'the ferry’s second hand',
    tags: ['coastal'],
    personality: 'Careful with money.',
    creator: 'you'
  },
  provenance: { name: 'authored', description: 'authored', tagline: 'assisted', tags: 'authored', personality: 'authored' },
  parent_id: null,
  parent_name: null,
  has_portrait: false,
  lorebook: null,
  author_limits: null,
  kept_keys: [],
  status: 'open',
  updated_at: '2026-10-14T00:00:00Z'
});

const ALTS = [
  'The lamp room, after the storm. She’s already lit the wick when you come up the stairs…',
  'Low tide; the causeway is open, and she is halfway across it.'
];

export function lenoreChecks(id: string, fx: Record<string, unknown>): CheckedCard {
  const r = (k: string) => (fx[k] as Record<string, unknown> | undefined) ?? null;
  const checks: ImportCheck[] = [
    {
      id: 'first-message',
      level: 'look',
      message: 'First message empty · 2 alternates',
      resolution: r('first-message'),
      detail: { alternates: ALTS }
    },
    {
      id: 'tags',
      level: 'look',
      message: 'Tags came in as one string',
      resolution: r('tags'),
      detail: { tags: ['gothic, slow-burn,lighthouse'], split: ['gothic', 'slow-burn', 'lighthouse'] }
    },
    { id: 'limits', level: 'optional', message: 'No consent declared', resolution: r('limits'), detail: {} },
    {
      id: 'lorebook',
      level: 'optional',
      message: '12 lore entries, verbatim',
      resolution: r('lorebook'),
      detail: { entries: 12, name: 'Northern light' }
    },
    { id: 'creator', level: 'info', message: 'Creator: inkwell', resolution: null, detail: { creator: 'inkwell' } }
  ];
  return {
    original_id: id,
    current_id: id,
    name: 'Lenore',
    file: 'lenore.png',
    checks,
    open: checks.filter((c) => (c.level === 'look' || c.level === 'optional') && !c.resolution).length
  };
}

export const lenoreFields = () => ({
  ...emptyFields(),
  name: 'Lenore',
  tagline: 'keeper of the northern light',
  tags: ['gothic, slow-burn,lighthouse'],
  description:
    'Keeper of the northern light. Waits for no one, still. Weathered by years of salt wind, with ink-stained fingers and a coat that has outlived two owners.',
  personality:
    'Patient until she isn’t. Answers questions sideways, keeps promises exactly, and notices who is missing from a room before who is in it.',
  alternate_greetings: ALTS,
  creator: 'inkwell'
});
