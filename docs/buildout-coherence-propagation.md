# Coherence Propagation — Buildout Plan

**Status**: Draft
**Depends on**: Phase 3 (Content Layering + Wiki Navigation)
**Date**: 2026-04-03

---

## The Problem

A GM changes something about their world after sessions have already been played. Maybe a faction's secret motivation shifts, an NPC's hidden allegiance gets rewritten, a location's buried history needs retconning, or an improvised revelation had cascading consequences nobody anticipated.

The world graph has downstream dependencies. Cards are connected by typed edges. Some of those cards have been surfaced to players in recorded sessions. The GM needs to propagate their change through the graph without contradicting what players already experienced as truth.

This is the "uh-oh" problem: retroactive coherence repair with session history as an inviolable constraint.

## Design Principles

1. **CPU-first, LLM-assist** — The CPU layer determines what CAN change (graph walk + session constraint analysis). The LLM only drafts HOW to change the mutable content. The LLM never proposes changes the GM would have to reject for structural reasons.

2. **Session history is sacred** — If a card's surface content was revealed in a session (`session_card_touches`), that content is player-experienced truth. It cannot change. Deeper layers (learned, secret) and forward-facing content on untouched cards are mutable.

3. **GM approval on every card** — Same accept/reject UX as World Seed card proposals. No silent propagation. The GM sees every proposed change and decides.

4. **Edge semantics drive propagation** — Not every connection carries influence. A `contains` edge means a faction's secret colors its members. A `related` edge might not. Propagation eligibility is defined per edge type, overridable per edge instance.

---

## What Already Exists

| Component | Location | What it does |
|-----------|----------|-------------|
| Three-tier content | `models.rs:35-38` | `content` (surface), `content_learned`, `content_secret` per card |
| `strip_for_player()` | `db.rs:435` | Filters secrets from player view |
| Session card touches | `db.rs:199`, `models.rs:160` | Tracks which cards were surfaced in which sessions, with `touch_type` |
| BFS graph traversal | `cpu/graph.rs` | `bfs_distances()`, `connected_components()`, `isolated_nodes()` |
| Typed edges | `validation.rs:8-12` | `tension`, `complement`, `generates`, `overcomes`, `contains`, `guards`, `threatens`, `related` |
| Card evolution | `commands/explore.rs` | In-place card updates with `replaces` field, history preservation |
| Entity matching | `cpu/entities.rs` | Fuzzy matching against card titles (Levenshtein, threshold 0.75) |
| Accept/reject UX | Seed exploration frontend | GM reviews proposed cards before they become canon |

---

## What Needs to Be Built

### Layer 1: Change Tracking (`card_changelog`)

A new table recording content edits with before/after state:

```sql
CREATE TABLE IF NOT EXISTS card_changelog (
    id TEXT PRIMARY KEY,
    card_id TEXT NOT NULL REFERENCES world_cards(id) ON DELETE CASCADE,
    field_changed TEXT NOT NULL,  -- 'content', 'content_learned', 'content_secret'
    old_value TEXT,
    new_value TEXT,
    change_source TEXT NOT NULL,  -- 'manual', 'propagation', 'session_review'
    propagation_id TEXT,          -- links to a propagation batch, NULL for manual edits
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_card_changelog_card ON card_changelog(card_id);
CREATE INDEX IF NOT EXISTS idx_card_changelog_propagation ON card_changelog(propagation_id);
```

**Why before/after**: The LLM needs the delta, not just the current state. "The Founder's secret changed from 'seeks redemption' to 'seeks vengeance'" produces dramatically better propagation drafts than "The Founder's secret is 'seeks vengeance'."

**Integration point**: Every card edit (manual, via explore, via session review) writes a changelog row. This is a thin wrapper around existing `update_world_card()` in `db.rs`.

### Layer 2: Propagation Semantics on Edges

Add a `propagates` boolean column to `world_edges`:

```sql
ALTER TABLE world_edges ADD COLUMN propagates INTEGER NOT NULL DEFAULT 0;
```

**Default propagation by edge type** (CPU-side, in a new `cpu/propagation.rs`):

| Edge Type | Default `propagates` | Rationale |
|-----------|---------------------|-----------|
| `contains` | true | A faction's secrets color its members |
| `guards` | true | A guardian's nature is shaped by what it guards |
| `threatens` | true | A threat's motivation affects what it threatens |
| `generates` | true | Source change implies generated-thing change |
| `overcomes` | true | If what's overcome changes, the overcomer's context shifts |
| `tension` | false | Tensions are relational, not directional influence |
| `complement` | false | Same — relational, not causal |
| `related` | false | Weak association, not influence |

These defaults are overridable per edge instance by the GM. The `propagates` column is the final authority; the defaults only apply when the column is first populated (migration) or when new edges are created.

**Propagation direction matters**: A `contains` edge from Faction A → NPC B means Faction A's secret change propagates TO NPC B, not the reverse. The edge's `source_id`/`target_id` already encodes direction. For `bidirectional` edges, propagation follows the direction of the triggering change — if the source card changed, propagate to target; if target changed, propagate to source.

### Layer 3: Session Constraint Classification (CPU)

New module: `cpu/propagation.rs`

When a card is edited and propagation is triggered, the CPU layer:

1. **Graph walk** — BFS from the changed card, following only edges where `propagates = true`. Collect all reachable cards within a configurable depth limit (default: 3 hops). Uses existing `bfs_distances()` logic from `cpu/graph.rs` but filtered by propagation eligibility.

2. **Classify each reached card's mutability**:

```rust
enum CardMutability {
    /// Never surfaced in any session. All three content layers are mutable.
    Untouched,
    /// Surfaced in a session (touch_type = "mentioned" or "created").
    /// Surface content is frozen. Learned and secret layers are mutable.
    /// Forward-facing surface content (new additions, not edits to existing text) is allowed.
    SurfaceFrozen,
    /// Content was explicitly revealed/discussed in session (touch_type = "updated" or
    /// the card's learned_visible was true during a session where it was touched).
    /// Surface AND learned content are frozen. Only secret layer is mutable.
    LearnedFrozen,
}
```

**How to determine mutability**:
- Query `session_card_touches` for any touches on the card
- If no touches → `Untouched`
- If touched but `touch_type` is only `"mentioned"` → `SurfaceFrozen` (players know it exists and what it says on the surface, but haven't dug deeper)
- If touched with `"created"` or `"updated"`, OR if the card's `learned_visible` was true during any session where it was touched → `LearnedFrozen`

3. **Build the propagation context** — For each reachable card, package:
   - Card title, type, all three content layers
   - Its mutability classification (which layers the LLM may propose changes to)
   - The edge path from the changed card to this card (so the LLM understands the relationship chain)
   - Graph distance from the changed card

4. **Output**: A `PropagationPlan` struct that the LLM layer receives:

```rust
struct PropagationPlan {
    trigger_card_id: String,
    trigger_field: String,         // which layer changed
    old_value: Option<String>,
    new_value: Option<String>,
    affected_cards: Vec<AffectedCard>,
}

struct AffectedCard {
    card: WorldCard,
    mutability: CardMutability,
    mutable_fields: Vec<String>,   // explicitly: ["content_learned", "content_secret"] etc.
    edge_path: Vec<EdgeHop>,       // how we got here from the trigger card
    graph_distance: usize,
}

struct EdgeHop {
    edge_id: String,
    edge_type: String,
    from_title: String,
    to_title: String,
}
```

### Layer 4: LLM Propagation Drafting

New prompt template in `llm/prompts.rs` — the propagation prompt.

The LLM receives:
- The delta (old → new value on the trigger card)
- The list of affected cards with their mutable fields clearly marked
- The edge paths explaining why each card is affected
- Explicit instruction: "Only propose changes to fields marked as mutable. Do not alter frozen content."

The LLM returns proposed updates in a structured format (same `<cards>` tag pattern, extended with a `propagation_updates` variant):

```
<propagation_updates>[
  {
    "card_id": "...",
    "card_title": "...",
    "updates": {
      "content_learned": "new learned text...",
      "content_secret": "new secret text..."
    },
    "reasoning": "Because the Founder's motivation shifted, this NPC's loyalty is now..."
  }
]</propagation_updates>
```

**LLM model selection**: Propagation is a precision task — it needs to respect constraints and produce internally consistent updates across multiple cards. This should default to the deep dive model (Sonnet/Opus, from Phase 2), not Haiku. The stakes are higher than conversational world-building; a bad propagation edit is harder to catch than a bad card proposal.

### Layer 5: Propagation Review UX (Frontend)

New route: `/campaigns/[id]/propagate/[propagationId]`

**Entry point**: When the GM edits a card's content in the card detail view, and that card has propagation-eligible outgoing edges, show a prompt: "This card has N connected cards. Would you like Kyma to check for downstream effects?" This is opt-in, never automatic.

**Review flow**:
1. GM sees the trigger change at the top (what they edited, before/after)
2. Below: a list of affected cards, each showing:
   - Card title and type
   - The edge path from the trigger card (e.g., "Faction of the Veil --[contains]--> Keeper Vaelith")
   - Mutability badge: "All layers editable" / "Surface frozen" / "Secret only"
   - The proposed changes with diff highlighting
   - Accept / Reject / Edit per card
3. GM can accept all, reject all, or review individually
4. Accepted changes are applied as a batch, each writing a `card_changelog` row with the `propagation_id`

**Undo**: A propagation batch can be rolled back using the changelog. "Undo propagation X" reverts all changes in that batch to their `old_value`. This is the safety net that makes the feature low-risk to use.

---

## Implementation Order

### Step 1: Schema + Change Tracking
- Add `card_changelog` table to `db.rs` schema
- Add `propagates` column to `world_edges`
- Migration logic for existing databases
- Wrap `update_world_card()` to write changelog rows
- Set default `propagates` values based on edge type

**Files**: `db.rs`, `models.rs`
**Tests**: changelog insertion, migration of existing edges

### Step 2: CPU Propagation Engine
- New module `cpu/propagation.rs`
- Propagation-filtered BFS (reuse graph.rs internals)
- Session constraint classification (`CardMutability`)
- `PropagationPlan` builder

**Files**: `cpu/propagation.rs`, `cpu/mod.rs`
**Tests**: BFS with propagation filter, mutability classification with mock session touches, edge direction handling

### Step 3: LLM Propagation Prompt + Parser
- Propagation prompt template in `llm/prompts.rs`
- Parser for `<propagation_updates>` response format in `llm/parse.rs`
- Constraint validation: reject any LLM-proposed change to a frozen field

**Files**: `llm/prompts.rs`, `llm/parse.rs`
**Tests**: prompt construction, response parsing, constraint violation detection

### Step 4: Tauri Commands
- `propagation_plan` — CPU only: returns the plan for preview
- `propagation_draft` — CPU + LLM: returns proposed updates
- `propagation_apply` — applies accepted updates as a batch
- `propagation_undo` — rolls back a batch via changelog

**Files**: `commands/propagation.rs`, `lib.rs` (command registration), `tauri.ts` (invoke wrappers)

### Step 5: Frontend
- Propagation trigger in card detail edit view
- Propagation review page
- Batch accept/reject/edit UX
- Undo action in propagation history

**Files**: New route `campaigns/[id]/propagate/`, card detail page modifications

---

## Edge Cases

**Circular propagation**: Card A → Card B → Card C → Card A. The BFS naturally handles this — visited nodes aren't revisited. But the GM should see the cycle in the review UI so they know the graph has a loop.

**Cascade depth**: A change to the seed could theoretically propagate to every card in the graph. The depth limit (default 3 hops) prevents runaway propagation. The GM can increase it for a specific propagation if needed. The review UI always shows how many cards are affected before the LLM runs.

**Conflicting propagations**: GM triggers propagation A, then edits another card and triggers propagation B before reviewing A. Both might propose changes to the same cards. Resolution: propagations are sequential. The second propagation sees the world state including any applied changes from the first. If A hasn't been applied yet, B works from the pre-A state, and the GM is warned about the overlap.

**Empty propagation**: The CPU walk finds affected cards, but all of them have all layers frozen (everything was player-experienced). The system reports "all downstream cards are constrained by session history — no propagation possible" and suggests the GM consider a narrative explanation (new card) rather than a retcon.

**New edge types**: If new edge types are added to `validation.rs`, they default to `propagates = false` unless explicitly configured. Conservative default.

---

## Relationship to Existing Features

- **World Seed exploration**: Propagation reuses the accept/reject card UX but with a different entry point (edit trigger vs. GM prompt) and additional constraints (mutability).
- **Session review (Step 5)**: Session review flags can trigger propagation. "Flag: Keeper Vaelith's allegiance was revealed differently than her secret states" → GM edits the secret → propagation handles downstream.
- **Between-sessions brainstorm (Step 6)**: "What if I change X?" → GM can preview a propagation plan without committing, using it as a brainstorming tool.
- **Card evolution**: Propagation is the graph-aware generalization of single-card evolution. The `replaces` mechanism in explore.rs handles one card; propagation handles the ripple.

---

## What This Is NOT

- **Automatic world updates** — Every change requires GM review and approval.
- **Mechanical state tracking** — This is narrative coherence, not rule enforcement.
- **Version control** — The changelog enables undo, but this isn't git-for-worldbuilding. It's a safety net for a specific workflow.
- **Player-facing** — Propagation is GM-only. Players see the results after the GM approves them, through the normal content layer filtering.
