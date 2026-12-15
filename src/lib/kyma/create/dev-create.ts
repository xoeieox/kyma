// In-memory stand-in for the Create commands when the frontend runs in a
// plain browser (`pnpm dev`, no Tauri). WIRED LOCALLY: nothing here reaches
// the app's data. Drafts edit the dev library's placeholder cast; the import
// check returns the handoff's Lenore fixture for any id.

import { devLibrary } from '../dev-library';
import type { CardView } from '../library';
import type { CheckedCard, Draft, DraftSummary } from './contracts';
import { emptyFields } from './contracts';
import { lenoreChecks } from './fixtures';

const drafts = new Map<string, Draft>();
const fixes = new Map<string, Record<string, unknown>>();

const now = () => new Date().toISOString();

function mk(fields: Draft['fields'], provenance: Draft['provenance'], parent: CardView | null): Draft {
  const d: Draft = {
    id: 'draft-' + Math.random().toString(36).slice(2, 8),
    kind: 'character',
    fields,
    provenance,
    parent_id: parent?.id ?? null,
    parent_name: parent?.name ?? null,
    has_portrait: false,
    lorebook: parent?.lorebook ?? null,
    author_limits: null,
    kept_keys: parent ? ['extensions'] : [],
    status: 'open',
    updated_at: now()
  };
  drafts.set(d.id, d);
  return d;
}

export const devCreate = {
  async call<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
    const id = String(args.id ?? '');
    switch (cmd) {
      case 'create_drafts':
        return [...drafts.values()]
          .filter((d) => d.status === 'open')
          .map<DraftSummary>((d) => ({
            id: d.id,
            name: d.fields.name,
            description: d.fields.description,
            parent_id: d.parent_id,
            updated_at: d.updated_at
          })) as T;
      case 'create_draft_get': {
        const d = drafts.get(id);
        if (!d) throw new Error("That draft isn't here any more");
        return structuredClone(d) as T;
      }
      case 'create_draft_new': {
        const f = emptyFields();
        const line = String(args.line ?? '').trim();
        f.description = line;
        return mk(f, line ? { description: 'authored' } : {}, null) as T;
      }
      case 'create_draft_edit': {
        const cards = await devLibrary.call<CardView[]>('library_list');
        const c = cards.find((x) => x.id === args.characterId);
        if (!c) throw new Error("That character isn't in the library");
        const open = [...drafts.values()].find((d) => d.parent_id === c.id && d.status === 'open');
        if (open) return structuredClone(open) as T;
        const f = { ...emptyFields(), ...c, alternate_greetings: [...c.alternate_greetings], tags: [...c.tags] };
        const prov: Draft['provenance'] = {};
        for (const k of ['name', 'description', 'personality', 'first_mes', 'creator', 'character_version', 'tags'] as const)
          if (String(f[k] ?? '').length) prov[k] = 'imported';
        return mk(f, prov, c) as T;
      }
      case 'character_make_twin': {
        const cards = await devLibrary.call<CardView[]>('library_list');
        const c = cards.find((x) => x.id === args.versionId);
        if (!c) throw new Error("That character isn't in the library");
        return { id: 'dev-twin-' + Math.random().toString(36).slice(2, 8), name: c.name } as T;
      }
      case 'create_draft_update': {
        const d = drafts.get(id);
        if (d) Object.assign(d, { fields: args.fields, provenance: args.provenance, updated_at: now() });
        return undefined as T;
      }
      case 'create_draft_abandon':
        drafts.get(id) && (drafts.get(id)!.status = 'abandoned');
        return undefined as T;
      case 'create_draft_portrait_url':
        return null as T;
      case 'create_draft_portrait':
        throw new Error('Portraits need the app');
      case 'create_draft_save': {
        const d = drafts.get(id);
        if (!d) throw new Error("That draft isn't here any more");
        if (!d.fields.name.trim()) throw new Error('A character needs a name');
        if (!d.fields.description.trim()) throw new Error('A character needs a description');
        if (!(d.fields.details ?? []).some((x) => x.id === 'age' && x.value.trim()))
          throw new Error('A character needs an age. Write it in Age (a number; adult is 18 or over).');
        d.status = 'saved';
        return { id: d.parent_id ?? 'dev-' + d.fields.name.toLowerCase(), name: d.fields.name } as T;
      }
      case 'create_field_defs': {
        // The canonical list as engine/fields.rs gives it; no packs in the browser.
        const f = (id: string, label: string, kind: string, unit: string | null = null, help: string | null = null) => ({
          id, label, kind, unit, values: [], help, required: id === 'age', family: null, gated: false, part: null, attr: null, source: 'kyma'
        });
        return {
          canonical: [
            f('age', 'Age', 'number', 'years', 'Required. Adult means 18 or over.'),
            f('species', 'Species', 'word'),
            f('gender', 'Gender', 'word'),
            f('pronouns', 'Pronouns', 'word'),
            f('height', 'Height', 'text', null, 'As you\'d say it: 180 cm, 5\'11".'),
            f('weight', 'Weight', 'text'),
            f('build', 'Build', 'word')
          ],
          packs: [],
          adult_ok: false
        } as T;
      }
      case 'library_export_ext':
        return 'json' as T;
      case 'library_export':
        throw new Error('Export needs the app');
      case 'import_check_cards':
        return (args.ids as string[]).map((i) => lenoreChecks(i, fixes.get(i) ?? {})) as T;
      case 'import_check_needs_look':
        return args.ids as T;
      case 'import_check_fix': {
        const o = String(args.originalId);
        const f = { ...(fixes.get(o) ?? {}) };
        if (args.fix) f[String(args.check)] = args.fix;
        else delete f[String(args.check)];
        fixes.set(o, f);
        return lenoreChecks(o, f) satisfies CheckedCard as T;
      }
      case 'create_assist':
      case 'create_assist_send':
      case 'create_assist_resolve':
        throw new Error('The Kyma assistant needs the app and a connected model.');
      default:
        throw new Error(`dev create: no ${cmd}`);
    }
  }
};
