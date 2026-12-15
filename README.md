# Kyma

A local-first game master and worldbuilding engine. You import or make characters, play
scenes with them, and Kyma — the built-in assistant — keeps track of what the story has
established. It began as a GM companion for tabletop RPGs; that half (worlds, campaigns,
live transcription) still ships. It runs on community machines: one window, one codebase,
any OpenAI-compatible model server or Anthropic on the other end, nothing phoning home.

Built with [Tauri 2](https://tauri.app/): Rust backend, SvelteKit frontend, macOS, Windows
and Linux from one repo.

**Engine, not platform.** The play loop is a small set of honest pieces — a turn
(read, cue, voice, gate, commit), a seeded dice service, a commit gate, and mods that
plug into it (dice, body, combat, psychology, image rendering). Nothing in the source names
an endpoint or a private model id; you point it at your own machine or your own server.

## The consent connection

Kyma borrows ideas the way it borrows characters: with a record attached. The Seams
plugin gives every install one identity (an Ed25519 key), signs what it sends, and keeps a
four-state provenance line for everything it takes in — *local only, deposited, refused
with code, not checked*. A character, a world, or a session you share leaves with its
consent hooks intact; a changed version you publish says so. Borrowed material carries its
consent record, and the lineage view shows Kyma's chain beside the source's holdings.

## Quick start

```bash
pnpm install
cp .env.example .env      # point the Chat lane at a model you run
pnpm tauri dev
```

The `.env` file is the whole configuration surface: two model lanes (Chat for character
replies, Utility for background work), each any OpenAI-compatible server (vLLM, sglang,
Ollama, OpenAI, OpenRouter) or Anthropic. Everything else is a saved setup in the app's
Settings screen.

## Requirements

- [Rust](https://rustup.rs/) (stable; see `rust-toolchain.toml`)
- Node.js + [pnpm](https://pnpm.io/)
- Tauri 2 system dependencies per platform (see the [Tauri guide](https://tauri.app/start/prerequisites/))
- A model endpoint — local or remote. No key needed for servers that don't ask for one.
- Optional: the `embeddings` feature (fastembed + ONNX) is on by default; build with
  `--no-default-features` where the ONNX download host is unreachable.

## What ships

- **The Kyma app** — Play, Session, Create (characters, scenes, things), Settings; the
  journal, Backstage, and the test table.
- **The engine** — the turn loop, the commit gate and table authority, rounds and
  initiative, chance, packs, canon passes and compaction, the mod and plugin tiers.
- **The Worlds half** — the earlier GM companion: worlds, campaigns, live transcription.
  Kept building and tested; not being extended while the role-play half leads.
- **`scripts/cards_curator/`** — a stdlib-only Python demo lane: dual-source card ingest
  (Chub keyless + CharaVault tokened), nine gates that are all code and never model
  judgment, a curator agent loop, and a "5 cards for today" digest. It shows the same
  discipline as the app at booth scale: the algorithm's preferences are an input layer you
  can read, argue with, and edit.

## Honest limitations

- Active development. The product direction lives in `SPEC.md` and `ROADMAP.md`; the code
  map is in `ARCHITECTURE.md`.
- Campaigns are an honest visible stub until full-state carry (wounds, stats, loot,
  relationship deltas) is built.
- The Worlds half is frozen by choice, not by rot.
- Single-player at the screen today; the Seams layer is the beginning of sharing, not the
  end of it.

## License

MIT — see [LICENSE](LICENSE).