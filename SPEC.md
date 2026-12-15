# Kyma — Product Spec

## Mission

Kyma is the table's shared cognitive RAM for tabletop RPGs. It remembers everything said, understands the rules of the game being played, knows who every character is at a behavioral level, and handles the cognitive overhead so humans can be fully present.

It is the first deployed product in the Lapis ecosystem — the proof that Archetypal Intelligence has consumer value.

## What Kyma Is

A standalone GM companion app (Tauri 2, cross-platform desktop + mobile). Three modes of value:

1. **Read** — Decompose any character into weighted behavioral primitives. The GM sees *why* a character behaves the way they do.
2. **Experiment** — Pairwise dynamics analysis. Situation primitives as pressure modifiers. See how characters interact before they do.
3. **Project** — Scenario simulation. Arrange pressure blocks, send a party through, watch relationships evolve.

These three modes are wrapped in a seven-step product loop: World Seed → Character Grounding → Party Formation → Live Session → Post-Session Review → Between Sessions → Story Assets.

## What Kyma Is Not

**Not a VTT.** External tools own commodity problems — battle grids, dice physics, token management. Kyma generates behavioral intelligence and tracks mechanical state that flows from what it hears and knows. The line is generative vs. commodity.

**Not a content platform.** Kyma produces ingredients, not meals. Story Assets carry attribution and consent through the Zephyrium protocol, but Kyma's job is insight, not publication.

**Not a replacement for playing the game.** Kyma offloads memory and analysis so humans can be more present, not less. If a feature pulls the GM's attention away from the table, it's wrong.

## Scope Philosophy

Kyma allows the product to touch what is logical to touch. If Kyma heard it and knows the rules, not tracking it is artificial friction. Three historical scope corrections established this:

1. **Inertia → Challenge** — Resisted being a better "Challenge" app. Corrected.
2. **Campaign Manager** — Resisted the label. Corrected when semantic campaign management emerged naturally from the world graph.
3. **Mechanical Layer** — Resisted tracking initiative/HP/conditions. Corrected when we realized Kyma already has the information via transcription + loaded rules.

The real boundary: **generates** behavioral intelligence, world structure, narrative projection. **Tracks** mechanical state that flows from what it hears and knows. **Does not own** battle grids, dice physics, or commodity visualization.

Friction from withholding logical capabilities becomes justification for the roadmap — not permanent scope limits.

## Architecture Principles

- **CPU first, LLM at boundaries.** Rust computes all structural context (graph traversal, entity matching, resonance scoring, gap detection). LLM (Haiku) handles only conversation and card extraction. This keeps costs near zero for the computational core and reserves LLM spend for genuine generative value.
- **Deep Dive, not model lock-in.** Default experience runs on the cheapest capable model (Haiku). Deeper models (Sonnet, Opus) available per-exchange when the GM needs conceptual depth. Never force the expensive path; never gatekeep the cheap path.
- **One database per campaign.** SQLite, local-first. No server dependency. Campaign data is the GM's property.
- **Node graph, not fixed schema.** World cards are graph nodes. Relationships are typed edges. The seed is the gravitational center. Structure emerges from connections, not from predetermined templates.
- **Copyright guardrail.** Local retrieval searches the GM's own data (always clean). LLM generation is grounded exclusively in GM-supplied world data, never fills from training knowledge of published settings.

## Supported Games

For supported games, Kyma provides the complete experience — behavioral intelligence, rules-aware facilitation, and mechanical state tracking. For any other game, Kyma provides world building, behavioral intelligence, and session facilitation while the GM handles mechanics.

| Game | Status | License | Notes |
|------|--------|---------|-------|
| Ironsworn | Done | CC-BY-4.0 | First supported game. Solo/co-op proves watched play mode. |
| Worlds Without Number | Done | CC0 | Second supported game. Faction turn engine. Proves semantic campaign management. |
| *(next)* | Campaign conversion | — | Ironsworn → WWN conversion as proof of conversion-as-digestion architecture. |

Build order: support a game → build digestion layer → prove campaign conversion between supported games. "Supported" means rules loaded as reference + capability of campaign conversion between all supported games.

## Product Position

```
LAPIS (company — protocol maintainer + one platform operator)
│
├── Zephyrium Protocol       ← the language for attribution, consent, identity
│   │                           any platform can speak it; Lapis maintains it
│   │
│   ├── Character Schema     ← compositions of Archetypal Intelligence primitives
│   ├── Attribution Graph    ← immutable lineage through forks and collaborations
│   ├── Ricardian Contracts  ← creator consent (human-readable + machine-executable)
│   └── DID Identity         ← portable, self-sovereign, platform-independent
│
├── Archetypal Intelligence  ← open-source engine (primitives, simulation)
│
├── KYMA                     ← first product (GM companion, revenue)
│   Characters built in Kyma are protocol-native entities.
│   Sessions produce history. History produces weight.
│   Story Assets carry attribution + consent into the ecosystem.
│
└── Act of Imagination       ← personal gateway (individual exploration)
```

Kyma is **Leg One** of the Lapis product ladder — first revenue-generating product. It validates that the Archetypal Intelligence engine produces consumer value.

**Kyma's role in the protocol ecosystem:** Kyma is where characters *live* — they accumulate history through play sessions, develop composition drift through lived experience, and build the weight that makes them meaningful protocol entities. A character with 40 hours of Kyma campaign history has genuine specificity that the protocol can protect. Kyma doesn't just produce Story Assets for Zephyrium; it produces the **history** that makes the protocol's consent and attribution infrastructure load-bearing.

Characters created in Kyma carry their composition, memory, provenance, and consent preferences through the Zephyrium protocol. They are portable — not trapped in Kyma, not trapped on any single platform. The protocol defines how they travel; Kyma is where they grow.

Depends on: `archetypes-core` (shared primitives library).
Feeds: Archetypal Intelligence (validation data), Zephyrium protocol (protocol-native characters with history and attribution).

## Tiering

- **Free tier**: Full world building (Haiku), card management, session facilitation. Sufficient to run a complete campaign.
- **Paid tier**: Deep Dive (heavier models per-exchange), AI-assisted content layer splitting, expanded usage. Priced honestly based on compute, not artificial scarcity.

User experience is the highest objective. Nothing stops users from using external tools — paid features keep depth in-house as a convenience.

## Current Roadmap State

Phases 1–4 implemented and merged (2026-04-03). Phase 5 (Player Character Creation) not yet built. See [ROADMAP.md](ROADMAP.md) for full phase details and dependency graph.

Target milestone: **First Flight** — Tony and Marcos playtest with the Dead God world.

## Vault References

Product strategy and vision docs live in the Inertia Vault, not in this repo:

- **`Lapis/Ecosystem-Spec.md`** — how all Lapis products connect, what each owns, the protocol layer *(read this first)*
- `Lapis/Products/Kyma/MOC-Kyma.md` — product map of content
- `Lapis/Products/Kyma/Documentation/Full-Loop-Vision.md` — complete seven-step loop
- `Lapis/Products/Kyma/Feature-Backlog.md` — unbuilt features by category
- `Lapis/Lapis-Philosophy.md` — flame and mirror, alchemical arc, Promethean ethos
- `Lapis/Products/Archetypal-Intelligence/Vision.md` — parent framework vision
- `Lapis/Products/Zephyrium-Platform/Documentation/Zephyrium-Protocol-First-Vision.md` — protocol-first architecture, consent infrastructure, history-as-trust

## The Name

From Greek *kyma* (wave) — the primitive concept underlying cymatics. Characters are waves; Kyma reveals the interference pattern that emerges when they meet.

---

*"The system is your RAM. The world remembers."*
