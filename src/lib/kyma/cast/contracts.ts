// Shapes of the cast view and readings commands (src-tauri/src/readings.rs).

export interface Weighted {
  primitive_id: string;
  weight: number;
}

export interface CatalogPrimitive {
  id: string;
  name: string;
  category: string;
  description: string;
  tension_with: string[];
  complementary_with: string[];
  /** 'card', or 'scoring-only' for the 8 without a card body yet. */
  body: string;
}

export interface Catalog {
  catalog_hash: string;
  primitives: CatalogPrimitive[];
}

export interface SampleCharacter {
  id: string;
  name: string;
  source: string;
  primary: Weighted[];
  shadow: Weighted[];
}

export interface HoldsTo {
  phrase: string;
  primitives: Weighted[];
  toward: unknown;
  /** written: stored verbatim, not yet read into primitives. */
  state: 'written' | 'pending' | 'accepted';
  /** Which primitives Kyma picked and why. */
  why?: string;
}

/** The model's note on one primitive in an assisted reading. */
export interface PrimitiveNote {
  rationale?: string;
  trigger?: string;
  manifestation?: string;
}

export interface Reading {
  character_id: string;
  primary: Weighted[];
  shadow: Weighted[];
  holds_to: HoldsTo[];
  how: 'authored' | 'assisted';
  catalog_hash: string;
  status: 'pending' | 'accepted';
  inherited_from: string | null;
  updated_at: string;
  /** Per primitive id (assisted readings). */
  notes: Record<string, PrimitiveNote>;
  /** For assisted readings: the lane, model and prompt version. */
  method: { lane?: string; model?: string; prompt_version?: string };
}

/** How a reading shows: `unreviewed` is Kyma's, not reviewed yet. */
export type ReadingLabel = 'none' | 'inherited' | 'authored' | 'assisted' | 'unreviewed';

/** Background reading (src-tauri/src/reading_queue.rs). */
export interface QueueView {
  reading: string | null;
  queued: string[];
  failed: { character_id: string; error: string }[];
  /** utility | chat, or null when no model is connected. */
  lane: string | null;
}

export type MemberKind = 'sample' | 'library';
export interface MemberRef {
  kind: MemberKind;
  id: string;
}

export interface CastMember {
  key: string;
  kind: MemberKind;
  id: string;
  name: string;
  reading: 'sample' | ReadingLabel;
}

export interface PairContribution {
  a_primitive: string;
  b_primitive: string;
  contribution: number;
  texture?: string;
}

export interface ShadowContribution {
  source: 'a_shadow' | 'b_shadow';
  shadow_primitive: string;
  triggered_by: string[];
  contribution: number;
}

export interface PairLabel {
  label: string;
  description: string;
  icon: string;
}

export interface PairScores {
  a: string;
  b: string;
  a_name: string;
  b_name: string;
  t: number;
  c: number;
  v: number;
  label: PairLabel;
  tension_detail: PairContribution[];
  complementarity_detail: PairContribution[];
  volatility_detail: ShadowContribution[];
}

export interface Highlight {
  pair: string;
  a: string;
  b: string;
  t: number | null;
  c: number | null;
  v: number | null;
  total: number | null;
}

export interface CastMatrix {
  members: CastMember[];
  unread: string[];
  pairs: PairScores[];
  aggregates: { mean_t: number; mean_c: number; mean_v: number; party_charge: number } | null;
  highlights: {
    most_explosive: Highlight;
    most_synergistic: Highlight;
    most_volatile: Highlight;
    most_charged: Highlight;
  } | null;
  catalog_hash: string;
}

export type Want = 'tension' | 'complement' | 'volatile';

export interface Suggestion {
  member: CastMember;
  t: number;
  c: number;
  v: number;
  strongest_with: string;
}

export const memberKey = (m: MemberRef) => `${m.kind}:${m.id}`;
