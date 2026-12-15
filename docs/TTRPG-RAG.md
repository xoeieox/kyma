# TTRPG_RAG in Kyma

Reference doc for how Kyma consumes TTRPG rules/prose content. See the StarHouse
service at `/data/rag/ttrpg-rag/` for the curation pipeline.

## Purpose

Kyma's session flows — Passive Voice Transcription, live card surfacing, the
Collaborative Table Engine — need rules-layer content (terms, moves, oracles,
GM procedures) scoped to the active game system. TTRPG_RAG is the corpus and
retrieval layer for that content.

Design principle: Kyma is the table's RAM, not a Dewey Decimal System.
Retrieval returns the rule text itself, ready to render on a card — never a
page reference.

## Runtime location: local, not server

The TTRPG_RAG runtime ships with Kyma. Lookups during play happen on the user's
machine, not against a remote server.

Rationale:

- **Session latency.** Passive Voice Transcription hits TTRPG_RAG on every
  Whisper chunk. Local embedding + vector search is single-digit ms; a network
  roundtrip adds 50–300ms per lookup. Over a 3-hour session the difference
  between "card appeared with the word" and "card appeared seconds later."
- **Architectural alignment.** Kyma's cloud surface is LLM calls and Kyma
  service calls. Data lookup is local — same category as character sheets or
  the world graph.
- **Offline capability.** Sessions work without internet.
- **Legal optics.** Shipping a licensed SRD corpus with the app is "user
  downloaded under the license," analogous to how Roll20 and Obsidian ship
  content packs. Hosting a query server is "we are the distributor" — more
  legally exposed.

## Role of the StarHouse server

`http://<starhouse-host>:8204` is **not** a production Kyma dependency. It is:

1. The curation and corpus-assembly environment
2. A versioned asset-distribution endpoint Kyma pulls corpora from on install
   or system-add
3. (Optional) A server-side "what system should I run?" discovery endpoint for
   pre-install / discovery-phase queries, where latency is not critical and a
   full catalog is useful

## Corpus composition (current)

1,490 chunks total:

| System | Chunks | Source |
|--------|--------|--------|
| Ironsworn | 669 | Datasworn JSON + Ironsworn Rulebook PDF |
| Ironsworn Delve | 61 | Datasworn JSON |
| Worlds Without Number | 472 | WWN SRD PDF |
| Cities Without Number | 288 | CWN SRD plaintext |

Chunk metadata: `system_id`, `chunk_type` (move / oracle / asset / truth / prose),
`name`, `category`, `source`, `page`.

## Kyma integration (to be built)

New Tauri command queries the locally bundled TTRPG_RAG alongside the existing
campaign KB during transcription, merges results into the `CardPool`
(`src-tauri/src/surfacing.rs`). Game-system state lives in
`src-tauri/src/game_systems/mod.rs` (`Ironsworn` | `Wwn` | `SystemAgnostic`);
the active `system_id` scopes TTRPG_RAG retrieval during play.

Implementation sketch:

- Embed `rust-fastembed` and a Chroma-compatible local vector store inside the
  Tauri binary
- First-run (or system-add) flow downloads the corpus bundle for that system
  from the StarHouse asset endpoint; stores it under the app's data dir
- Live-session query path: transcription chunk → local embedding → local
  vector search filtered by `system_id` → merge into `CardPool`

## Legal curation principle

Only ship systems with clear distribution licenses:

- Ironsworn family — CC-BY
- Worlds Without Number / Cities Without Number SRDs — CC-BY 4.0
- Open D&D SRDs and similar

Never bundle closed-IP commercial system prose. Mechanics references for
closed-IP systems, if supported at all, must be our own summaries — not
excerpted rules text.

## Related references

- `architecture/kyma-ttrpg-rag` (mem) — original vision doc
- `infra/ttrpg-rag` (mem) — live StarHouse deployment details
- `decision/ttrpg-rag-local-vs-server-2026-04-22` (mem) — this decision
- `decision/kyma-ram-not-dewey` (mem) — the design principle
