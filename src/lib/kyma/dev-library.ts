// In-memory stand-in for the library commands, used only when the frontend
// runs in a plain browser (`pnpm dev`, no Tauri). Seeded with the design
// handoff's placeholder cast; add `?empty` to the URL for an empty library.
// WIRED LOCALLY: none of this reaches the app build's data.

import type { CardView, Flag, ImportResult, PartView, VersionRef } from './library';
import { devLabel } from './cast/dev-readings';

const P = (
  name: string,
  favorite: boolean,
  like_to_play: boolean,
  flags: string[],
  description: string,
  tags: string[],
  sessions_played: number
): CardView => ({
  id: 'dev-' + name.toLowerCase(),
  spec: 'chara_card_v2',
  name,
  creator: 'placeholder',
  character_version: '1.0',
  description,
  personality:
    'Patient until she isn’t. Answers questions sideways, keeps promises exactly, and notices who is missing from a room before who is in it.',
  scenario: '',
  first_mes: 'The lamp room, after the storm…',
  alternate_greetings: ['A knock at the keeper’s door…', 'Low tide; the causeway is open…'],
  mes_example: '',
  system_prompt: '',
  post_history_instructions: '',
  creator_notes: '',
  tags,
  tagline: '',
  lorebook: null,
  has_portrait: false,
  favorite,
  like_to_play,
  is_new: false,
  sessions_played,
  flags,
  reading: 'none',
  met_in: null,
  age: null
});

const seed = (): CardView[] => [
  P('Ada', true, true, ['fighters'], 'A lamplighter who answers every question with another.', ['coast', 'wry'], 6),
  P('Bram', false, false, [], 'Market trader; counts everything twice, trusts nothing once.', ['town'], 2),
  P('Corin', false, true, ['fighters'], 'Shepherd turned sellsword, still talks to the sheep.', ['pastoral'], 3),
  P('Dorothea', true, false, ['cozy'], 'Retired cartographer with a map for every regret.', ['gentle'], 0),
  P('Edmund', false, false, ['villains'], 'A courtier who remembers every slight, alphabetically.', ['court'], 1),
  P('Fenna', false, true, ['cozy'], 'Baker, midwife, keeper of the village secrets.', ['village'], 4),
  { ...P('Maud', false, false, [], 'Runs the counter at the harbour café.', [], 0), met_in: 'Ada & Corin' },
  P('Gawain', true, true, ['fighters'], 'Knight under a vow he no longer remembers making.', ['oath', 'grim'], 11),
  P('Hester', false, false, [], 'Seamstress; sews names into hems for luck.', ['quiet'], 2),
  P('Ishmael', false, false, [], 'Sailor home too early, with no ship to show for it.', ['sea'], 0),
  P('Juno', false, true, [], 'Courier who has never once been on time, or late.', ['road'], 5),
  P('Lenore', true, false, [], 'Keeper of the northern light. Waits for no one, still.', ['gothic', 'slow-burn'], 4),
  P('Mordecai', false, false, ['villains'], 'Wrecker. Smiles like a closing door.', ['foe'], 0)
];

const isEmpty = () => typeof location !== 'undefined' && new URLSearchParams(location.search).has('empty');

// Parts-bin and version-family stand-ins for the browser dev path (F1, F2, F3).
const devParts = (): PartView[] => [
  { id: 'dev-part-maud', name: 'Maud', description: 'Runs the counter at the harbour café.', met_in: 'Ada & Corin', met_at: '2026-12-01T00:00:00Z', has_portrait: false, status: 'pending', finished_elsewhere: false },
  { id: 'dev-part-pell', name: 'Pell', description: 'A wish the story overheard and wrote down.', met_in: 'Lira Vane', met_at: '2026-12-02T00:00:00Z', has_portrait: false, status: 'pending', finished_elsewhere: true },
  { id: 'dev-part-orsk', name: 'Orsk', description: 'Set aside before it could be finished.', met_in: 'Lira Vane', met_at: '2026-11-20T00:00:00Z', has_portrait: false, status: 'archived', finished_elsewhere: false }
];
const devVersions = (id: string): VersionRef[] => [
  { id, name: 'Dev', version: 2, created_at: '2026-12-01T00:00:00Z', source_name: 'edited in Kyma', hash8: 'ab12cd34', status: 'active' },
  { id: id + '-r', name: 'Dev', version: 1, created_at: '2026-11-01T00:00:00Z', source_name: 'imported.json', hash8: 'ef56ab78', status: 'superseded' }
];

let cards: CardView[] | null = null;
const flags: Flag[] = [
  { id: 'fighters', label: 'my fighters', icon: '⚑' },
  { id: 'villains', label: 'villains', icon: '⚑' },
  { id: 'cozy', label: 'cozy', icon: '⚑' }
];

const lib = () => (cards ??= isEmpty() ? [] : seed());

const empty = (shelf: string | null): ImportResult => ({
  added: [],
  conflicts: [],
  unchanged: [],
  failed: [],
  skipped: 0,
  shelf
});

export const devLibrary = {
  async call<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
    const shelf = (args.shelf as string | null) ?? null;
    switch (cmd) {
      case 'library_list':
        return lib().map((c) => ({ ...c, reading: devLabel(c.id) })) as T;
      case 'character_set_age': {
        const c = lib().find((x) => x.id === args.id);
        if (!c) throw new Error('Nobody by that id.');
        const raised = c.age !== null && c.age < 18 && Number(args.years) >= 18;
        c.age = Number(args.years);
        return { id: c.id, note: raised ? 'Takes effect from your next session.' : null } as T;
      }
      case 'library_flags':
        return flags as T;
      case 'library_create_flag': {
        const f = { id: 'f' + flags.length, label: String(args.label), icon: '⚑' };
        flags.push(f);
        return f as T;
      }
      case 'library_portrait':
        return null as T;
      case 'library_mark_seen':
        lib().forEach((c) => c.id === args.id && (c.is_new = false));
        return undefined as T;
      case 'library_import_text': {
        const res = empty(shelf);
        try {
          const j = JSON.parse(String(args.text));
          const d = j.data ?? j;
          const card = P(d.name, false, false, shelf ? [shelf] : [], d.description ?? '', d.tags ?? [], 0);
          card.is_new = true;
          card.id = 'dev-' + Math.random().toString(36).slice(2);
          lib().push(card);
          res.added.push({ id: card.id, name: card.name });
        } catch {
          res.failed.push({ file: 'the pasted JSON', reason: "the character data isn't valid JSON" });
        }
        return res as T;
      }
      case 'library_import_paths':
        return empty(shelf) as T;
      case 'library_resolve':
        return undefined as T;
      case 'library_list_parts':
        return devParts() as T;
      case 'character_versions': {
        const rid = String(args.rootOrVersionId);
        const c = lib().find((x) => x.id === rid) ?? lib()[0];
        return devVersions(c?.id ?? rid) as T;
      }
      case 'character_set_head': {
        const c = lib().find((x) => x.id === args.versionId) ?? lib()[0];
        return { ...c } as T;
      }
      case 'character_archive':
      case 'character_restore': {
        const c = lib().find((x) => x.id === args.rootOrVersionId);
        return (c ? [{ id: c.id, name: c.name }] : []) as T;
      }
      default:
        throw new Error(`dev library: no ${cmd}`);
    }
  }
};
