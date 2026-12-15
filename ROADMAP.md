# Kyma MVP Roadmap — Dead God to First Flight

Five phases from "finish the Dead God world" to "Tony and Marcos play a session." Each phase unlocks the next. Decided 2026-04-02.

---

## Phase 1: Flexible Phase System

**Goal**: Remove hard-coded step limits so the GM controls when to move on.

**What's broken**: The `PHASES` array in `seed/+page.svelte` hard-codes `max` exchanges per phase (1, 2, 2, 2, 3, 1). When exchanges hit `max`, auto-advance fires whether the GM is ready or not. The review phase is worst — `max: 1` means the input form vanishes the instant the GM submits anything, even if Haiku is mid-thought ("Before we lock this...").

**Scope**:
- Remove `max` from PHASES. No auto-advance based on exchange count.
- Add a "Move on" button per phase — GM clicks when *they* decide the phase is explored enough. Keep the skip button for phases they want to bypass entirely.
- Fix review completion: replace `isComplete = exchanges.some(e => e.phase === 'review')` with an explicit "Seal the world" action. The GM can have a full review conversation before consciously closing.
- Optionally: after 2+ exchanges in a phase, append a soft signal to the LLM system prompt suggesting it may be natural to move on. Never force it.

**Files touched**: `src/routes/campaigns/[id]/seed/+page.svelte` (frontend phase logic). Backend `explore` command is unaffected — it doesn't enforce step counts.

**Unblocks**: Finishing the Dead God world properly without being cut off mid-exploration.

---

## Phase 2: Deep Dive Mode (Multi-Model)

**Goal**: Let the GM route individual exchanges to a more capable model without leaving Kyma.

**Discovery**: During Dead God world building, Haiku couldn't handle a conceptual depth question ("what would the proportions of a human body inverted look like?"). The GM went to Claude Opus externally, got a rich answer, and pasted it back. The flow break is the problem — the depth was available, just not in-house.

**Scope**:
- Add a "Deep Dive" button next to the normal send button in the seed exploration UI.
- Normal send → Haiku (default, cheap, great for conversational flow).
- Deep Dive send → configurable model (Sonnet or Opus, set in campaign or app settings).
- Backend: `explore` command accepts an optional `model_override: Option<String>` parameter. If provided, the LLM call uses that model instead of the default from `LlmConfig`. Same conversation history, same CPU enrichment, different model.
- Frontend: visual indicator on exchanges that used deep dive (subtle badge or border), so the GM can see which responses came from which model.
- Settings: a simple model selector in app settings or `.env` for the deep dive model ID + a separate API key field if needed (users may have different tier access).

**Tiering philosophy**: Haiku IS the best base experience for conversational world building. Deep dive costs more to run — price it honestly based on compute, not artificial scarcity. User experience is the highest objective. Nothing stops users from using external tools; this keeps it in-house as a convenience. Free tier = Haiku only. Paid tier = deep dive available.

**Files touched**: `src-tauri/src/llm/mod.rs` (model selection per-call), `src-tauri/src/commands/explore.rs` (accept model param), `src/routes/campaigns/[id]/seed/+page.svelte` (deep dive button + indicator), `src/lib/tauri.ts` (invoke wrapper update).

**Unblocks**: Full-depth world building without leaving the app.

---

## Phase 3: Content Layering + Wiki Navigation

**Goal**: Cards become a browsable, visibility-layered wiki — the player-facing content surface.

### Content Layering

Replace `WorldCard.content: String` with three visibility layers:

| Layer | Who sees it | Purpose |
|-------|-------------|---------|
| `content_surface` | Everyone | What's publicly known — the first thing anyone learns |
| `content_learned` | GM-controlled per player/party | Deeper context earned through play or background |
| `content_secret` | GM only, always | World truths, hidden motivations, plot hooks |

**Data model changes**:
- `world_cards` table: `content` column → `content_surface`, add `content_learned TEXT`, `content_secret TEXT`.
- Migration: existing `content` moves to `content_surface`. Other layers start NULL.
- Party-level default: `learned_visible BOOLEAN DEFAULT FALSE` on `world_cards` — GM flips it, all players see the learned layer.
- Per-player override (after character creation exists): `card_player_visibility(card_id, player_id, learned_unlocked: bool)` join table. If a row exists, it overrides the party default. Resolution: check player override → fall back to card default → `content_secret` never shows to players.

**Who writes the layers**:
- Free tier: GM manually splits content in the card editor (three text areas).
- Paid tier: after world seed or on demand, a heavier model drafts layer splits from the single content block. GM reviews and adjusts.

### Wiki Navigation

Make cards browsable with wiki-like cross-referencing:

- **Card detail page**: show connected cards (from edges) as clickable links. This is the primary navigation — follow connections through the world graph.
- **Inline entity linking**: CPU-side pass using existing `cpu::entities` fuzzy matching — when card content mentions another card by name, render it as a clickable link in the frontend.
- **Breadcrumb trail**: "World > The Ashen Tower > Keeper Vaelith" — SvelteKit route structure handles this naturally.
- **Player route**: `/campaigns/[id]/player/` — read-only, filtered view. Shows `content_surface` always, `content_learned` where GM has unlocked it, never `content_secret`. Same card graph, same edges, just filtered rendering.

### Metagaming Edge Case

Players could theoretically change character backgrounds to unlock different "learned" content. Kyma's approach: **inform, don't enforce**. Show the GM an audit trail ("Player A changed background from Scholar to Blood Gang initiate") but don't gate content automatically. The GM controls all visibility toggles. This is a table-culture question, not a software question.

**Files touched**: `src-tauri/src/models.rs`, `src-tauri/src/db.rs` (schema migration + queries), `src-tauri/src/commands/cards.rs` (layer-aware CRUD), card detail page, new player route, `src/lib/tauri.ts`.

**Unblocks**: Player onboarding, character creation, the Tony/Marcos first-flight test.

---

## Phase 4: Passive Transcription (whisper-rs)

**Goal**: During live sessions, Kyma listens passively and auto-populates the session log.

**Why MVP**: The session UI already has manual entry with tags, but the GM is *playing the game*. Asking them to type notes in real-time defeats Kyma's purpose: offloading memory so humans can play. Passive transcription is the magic moment.

**Scope**:
- **Audio capture**: `cpal` crate for cross-platform microphone input. Chunked capture (5-10 second segments).
- **Transcription**: `whisper-rs` (Rust bindings for whisper.cpp). Whisper small model (~500MB) is the sweet spot for English accuracy vs. speed. Model ships with app or downloads on first launch.
- **Platform permissions** (must be configured first):
  - macOS: `NSMicrophoneUsageDescription` in `src-tauri/Info.plist`, `audio` permission in `tauri.conf.json`
  - iOS/iPadOS: same plist key + Xcode project config
  - Android: `android.permission.RECORD_AUDIO` in AndroidManifest.xml
  - Windows/Linux: no special entitlements, cpal uses WASAPI / PulseAudio/ALSA
- **Session UI changes**: recording toggle (start/stop button), visual indicator (pulsing dot or similar), auto-populated entries tagged as `transcription`.
- **Post-processing**: GM reviews transcribed entries during session review — edit, retag, delete, merge. Same workflow as manual entries.
- **Speaker diarization**: out of scope for MVP. All transcription attributed to "table" — speaker identification is a later enhancement.

**New Rust modules**: `src-tauri/src/audio/` (capture + whisper integration), new Tauri commands for start/stop recording.

**Unblocks**: The full live session experience. Sessions become useful without requiring the GM to type during play.

---

## Phase 5: Player Character Creation

**Goal**: Players create characters through a conversational flow grounded in the world's lore.

**Prerequisite**: Phase 3 (content layering + player route) must be complete. Character creation uses the filtered world graph as context.

**Scope**:
- **New model**: `PlayerCharacter` — name, concept, backstory, player_id, connections to world cards via edges.
- **Conversational flow**: same explore pattern as World Seed, but:
  - Context is player-scoped: LLM sees only `content_surface` + `content_learned` (where unlocked for this player). Never `content_secret`.
  - Phases are character-oriented (concept, background, connections, finalization) with the same flexible "move on when ready" pattern from Phase 1.
  - Output: proposed character card with edges connecting to existing world cards.
- **Lore grounding**: Haiku has the filtered world graph in its system prompt. If a player invents something that contradicts canon, Haiku flags it: "The Drogul lore says X — would you like to adjust, or is this a deliberate departure?" Not a blocker, just a nudge.
- **GM review**: character goes to GM for approval before becoming canon. GM sees the full card (all layers) and can adjust visibility based on what the character would know.
- **Per-player visibility activation**: after character creation, GM links character background to specific cards' learned layers. This is when the `card_player_visibility` join table from Phase 3 gets populated.

**Player onboarding flow**: Player receives link → opens player wiki route → browses world (surface + unlocked learned) → enters character creation → conversational Haiku session → character submitted for GM review → GM approves + sets visibility → player sees their character-specific view of the world.

**Files touched**: `src-tauri/src/models.rs` (PlayerCharacter), `src-tauri/src/db.rs` (new table + queries), new command module, new frontend route `/campaigns/[id]/player/create`, `src-tauri/src/llm/prompts.rs` (character creation phase prompts).

**Unblocks**: The Tony and Marcos first-flight test. The full loop: world seed → player wiki → character creation → session play.

---

## Dependency Graph

```
Phase 1 (phase fix)
  ↓
Phase 2 (deep dive) ← independent, can parallel with Phase 1
  ↓
Phase 3 (content layers + wiki)
  ↓                  ↘
Phase 4 (whisper)     Phase 5 (character creation)
  ↓                  ↙
First Flight Test (Tony + Marcos)
```

Phases 1 and 2 are independent and small. Phase 3 is the foundation for everything player-facing. Phases 4 and 5 can be built in parallel after Phase 3.
