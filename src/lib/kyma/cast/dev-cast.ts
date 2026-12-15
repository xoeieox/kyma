// In-memory stand-in for the cast and reading commands when the frontend runs
// in a plain browser (`pnpm dev`, no Tauri). WIRED LOCALLY: nothing here
// reaches the app's data. It reads the same pack JSON as the app and scores
// pairs with a small copy of the T/C/V arithmetic, for layout work only; the
// real engine (src-tauri/src/archetypes) is the one pinned to the goldens.

import { devLibrary } from '../dev-library';
import { devLabel, devOnChanged, devQueue, devReadings as readings, devRequest } from './dev-readings';
import type { CardView } from '../library';
import type {
  CastMatrix,
  CastMember,
  Catalog,
  CatalogPrimitive,
  MemberRef,
  PairScores,
  Reading,
  SampleCharacter,
  Suggestion,
  Want,
  Weighted
} from './contracts';

type Pack = {
  catalog_hash: string;
  primitives: (CatalogPrimitive & { shadow_volatility: number })[];
  textures: { tension: { a: string; b: string; text: string }[]; complement: { a: string; b: string; text: string }[] };
};
type CastFile = {
  characters: {
    character_id: string;
    character_name: string;
    source: string;
    primitive_composition: { primary: Weighted[]; shadow?: Weighted[] };
  }[];
};

let loaded: Promise<{ pack: Pack; cast: SampleCharacter[] }> | null = null;
const load = () =>
  (loaded ??= Promise.all([
    import('../../../../src-tauri/data/archetypes/pack.json'),
    import('../../../../src-tauri/data/archetypes/sample-cast.json')
  ]).then(([p, c]) => ({
    pack: p.default as unknown as Pack,
    cast: (c.default as unknown as CastFile).characters.map((x) => ({
      id: x.character_id,
      name: x.character_name,
      source: x.source,
      primary: x.primitive_composition.primary.map(({ primitive_id, weight }) => ({ primitive_id, weight })),
      shadow: (x.primitive_composition.shadow ?? []).map(({ primitive_id, weight }) => ({ primitive_id, weight }))
    }))
  })));

const r3 = (x: number) => Math.round(x * 1000) / 1000;

function classify(t: number, c: number, v: number) {
  const L = (label: string, description: string, icon: string) => ({ label, description, icon });
  if (v > 0.5) return L('Unpredictable', 'Shadow dynamics dominate — depends entirely on triggers', 'lightning');
  if (t > 0.5 && c > 0.5) return L('Explosive but rewarding', 'Deep friction AND deep synergy — the richest roleplay ground', 'fire');
  if (t > 0.5) return L('Straight conflict', 'Fundamental opposition with little to bridge the gap', 'swords');
  if (c > 0.5) return L('Reliable partnership', "Strong mutual support, covers each other's gaps", 'handshake');
  if (t > 0.3 && c > 0.3) return L('Interesting tension', 'Enough friction to spark, enough synergy to sustain', 'spark');
  if (t > 0.3) return L('Simmering friction', 'Underlying disagreement that could escalate', 'heat');
  if (c > 0.3) return L('Quiet synergy', 'Complementary strengths without much dramatic charge', 'link');
  return L('Little dynamic charge', 'Neutral — their primitives rarely interact', 'neutral');
}

type EC = { key: string; name: string; primary: Weighted[]; shadow: Weighted[] };

function score(pack: Pack, a: EC, b: EC): PairScores {
  const P = new Map(pack.primitives.map((p) => [p.id, p]));
  const rel = (x: string, y: string, k: 'tension_with' | 'complementary_with') =>
    !!P.get(x)?.[k].includes(y) || !!P.get(y)?.[k].includes(x);
  const tex = (x: string, y: string, axis: 'tension' | 'complement') => {
    const [ca, cb] = [P.get(x)?.category ?? 'unknown', P.get(y)?.category ?? 'unknown'].sort();
    return pack.textures[axis].find((r) => r.a === ca && r.b === cb)?.text;
  };
  const axis = (k: 'tension_with' | 'complementary_with', name: 'tension' | 'complement') => {
    let raw = 0;
    const detail = [];
    for (const pa of a.primary)
      for (const pb of b.primary)
        if (rel(pa.primitive_id, pb.primitive_id, k)) {
          raw += pa.weight * pb.weight;
          detail.push({
            a_primitive: pa.primitive_id,
            b_primitive: pb.primitive_id,
            contribution: pa.weight * pb.weight,
            texture: tex(pa.primitive_id, pb.primitive_id, name)
          });
        }
    return [r3(Math.min(raw * 5, 1)), detail] as const;
  };
  const [t, td] = axis('tension_with', 'tension');
  const [c, cd] = axis('complementary_with', 'complement');
  let raw = 0;
  const vd = [];
  for (const [me, other, source] of [[a, b, 'a_shadow'], [b, a, 'b_shadow']] as const)
    for (const s of me.shadow) {
      const base = s.weight * (P.get(s.primitive_id)?.shadow_volatility ?? 0.3);
      const trig = other.primary.filter((p) => P.get(s.primitive_id)?.tension_with.includes(p.primitive_id)).map((p) => p.primitive_id);
      const contribution = trig.length ? base : base * 0.2;
      raw += contribution;
      vd.push({ source, shadow_primitive: s.primitive_id, triggered_by: trig, contribution });
    }
  const v = r3(Math.min(raw * 1.5, 1));
  return {
    a: a.key, b: b.key, a_name: a.name, b_name: b.name, t, c, v,
    label: classify(t, c, v),
    tension_detail: td, complementarity_detail: cd, volatility_detail: vd
  };
}

async function resolve(m: MemberRef): Promise<[CastMember, EC | null]> {
  const { cast } = await load();
  const key = `${m.kind}:${m.id}`;
  if (m.kind === 'sample') {
    const s = cast.find((c) => c.id === m.id)!;
    return [{ key, kind: 'sample', id: m.id, name: s.name, reading: 'sample' }, { key, name: s.name, primary: s.primary, shadow: s.shadow }];
  }
  const cards = await devLibrary.call<CardView[]>('library_list');
  const name = cards.find((c) => c.id === m.id)?.name ?? m.id;
  const r = readings.get(m.id);
  return [
    { key, kind: 'library', id: m.id, name, reading: devLabel(m.id) },
    r ? { key, name, primary: r.primary, shadow: r.shadow } : null
  ];
}

export const devCast = {
  onChanged: devOnChanged,
  async call<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
    const { pack, cast } = await load();
    switch (cmd) {
      case 'archetypes_catalog':
        return { catalog_hash: pack.catalog_hash, primitives: pack.primitives } satisfies Catalog as T;
      case 'archetypes_sample_cast':
        return cast as T;
      case 'reading_get':
        return (readings.get(String(args.characterId)) ?? null) as T;
      case 'reading_save': {
        const primary = args.primary as Weighted[];
        const total = primary.reduce((s, w) => s + w.weight, 0) || 1;
        const prev = readings.get(String(args.characterId));
        const holds = (args.holdsTo as Reading['holds_to'] | null) ?? prev?.holds_to ?? [];
        const r: Reading = {
          character_id: String(args.characterId),
          primary: primary.filter((w) => w.weight > 0).map((w) => ({ ...w, weight: Math.round((w.weight / total) * 1e4) / 1e4 })),
          shadow: (args.shadow as Weighted[]).filter((w) => w.weight > 0),
          holds_to: holds.map((h) => ({ ...h, state: h.primitives.length ? 'accepted' : 'written' })),
          how: prev?.how === 'assisted' ? 'assisted' : 'authored',
          catalog_hash: pack.catalog_hash,
          status: 'accepted',
          inherited_from: null,
          updated_at: new Date().toISOString(),
          notes: prev?.notes ?? {},
          method: prev?.method ?? {}
        };
        readings.set(r.character_id, r);
        return r as T;
      }
      case 'readings_status':
        return devQueue() as T;
      case 'reading_request': {
        const cards = await devLibrary.call<CardView[]>('library_list');
        const ids = (args.characterIds as string[] | null) ?? cards.filter((c) => !readings.has(c.id)).map((c) => c.id);
        devRequest(ids, pack.catalog_hash, new Set(pack.primitives.map((p) => p.id)));
        return devQueue() as T;
      }
      case 'reading_clear':
        readings.delete(String(args.characterId));
        return undefined as T;
      case 'cast_matrix': {
        const members: CastMember[] = [];
        const ecs: EC[] = [];
        for (const m of args.members as MemberRef[]) {
          const [cm, ec] = await resolve(m);
          members.push(cm);
          if (ec) ecs.push(ec);
        }
        const pairs: PairScores[] = [];
        for (let i = 0; i < ecs.length; i++) for (let j = i + 1; j < ecs.length; j++) pairs.push(score(pack, ecs[i], ecs[j]));
        const mean = (k: 't' | 'c' | 'v') => r3(pairs.reduce((s, p) => s + p[k], 0) / (pairs.length || 1));
        const best = (f: (p: PairScores) => number) => pairs.reduce((b, p) => (f(p) > f(b) ? p : b), pairs[0]);
        const h = (p: PairScores, extra: object) => ({ pair: `${p.a_name} + ${p.b_name}`, a: p.a, b: p.b, t: null, c: null, v: null, total: null, ...extra });
        const out: CastMatrix = {
          members,
          unread: members.filter((m) => m.reading === 'none').map((m) => m.key),
          pairs,
          aggregates: pairs.length
            ? { mean_t: mean('t'), mean_c: mean('c'), mean_v: mean('v'), party_charge: r3((mean('t') + mean('c') + mean('v')) / 3) }
            : null,
          highlights: pairs.length
            ? {
                most_explosive: h(best((p) => p.t + p.c), { t: best((p) => p.t + p.c).t, c: best((p) => p.t + p.c).c }),
                most_synergistic: h(best((p) => p.c), { c: best((p) => p.c).c }),
                most_volatile: h(best((p) => p.v), { v: best((p) => p.v).v }),
                most_charged: h(best((p) => p.t + p.c + p.v), { total: r3(best((p) => p.t + p.c + p.v).t + best((p) => p.t + p.c + p.v).c + best((p) => p.t + p.c + p.v).v) })
              }
            : null,
          catalog_hash: pack.catalog_hash
        };
        return out as T;
      }
      case 'cast_suggest': {
        const members = args.members as MemberRef[];
        const want = args.want as Want;
        const ecs = (await Promise.all(members.map(resolve))).map(([, e]) => e).filter((e): e is EC => !!e);
        if (!ecs.length) return [] as T;
        const taken = new Set(members.map((m) => `${m.kind}:${m.id}`));
        const cards = await devLibrary.call<CardView[]>('library_list');
        const cands: MemberRef[] = [
          ...cast.map((c) => ({ kind: 'sample' as const, id: c.id })),
          ...cards.map((c) => ({ kind: 'library' as const, id: c.id }))
        ].filter((m) => !taken.has(`${m.kind}:${m.id}`));
        const out: Suggestion[] = [];
        for (const m of cands) {
          const [cm, ec] = await resolve(m);
          if (!ec) continue;
          const ps = ecs.map((o) => score(pack, ec, o));
          const k = want === 'tension' ? 't' : want === 'complement' ? 'c' : 'v';
          const strongest = ps.reduce((b, p) => (p[k] > b[k] ? p : b), ps[0]);
          const mean = (x: 't' | 'c' | 'v') => r3(ps.reduce((s, p) => s + p[x], 0) / ps.length);
          out.push({ member: cm, t: mean('t'), c: mean('c'), v: mean('v'), strongest_with: strongest.b_name });
        }
        const k = want === 'tension' ? 't' : want === 'complement' ? 'c' : 'v';
        return out.sort((a, b) => b[k] - a[k] || a.member.name.localeCompare(b.member.name)).slice(0, 3) as T;
      }
      default:
        throw new Error(`dev cast: no ${cmd}`);
    }
  }
};
