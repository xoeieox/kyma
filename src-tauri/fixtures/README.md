# Replay fixtures

Recorded sessions that play back with the same model replies (agentic
testing T1; design `Kyma_Product/design-drafts/KYMA-AGENTIC-TESTING-r2-2026-10-25.md`).
They check the engine, not the models: same requests, same record, same dice.

| Fixture | Covers |
|---|---|
| `jackie` | the turn pipeline with bodies tracked, parkour, a grapple, letting go, a two-round knife fight (rounds, dice, the fight link) |
| `table-reach` | prose that ties someone outside a fight; Kyma moving bodies from an aside at a test table |
| `contest` | a grab on someone awake rolls a contest; asleep, the same grab just happens |
| `world-seal` | a world conversation from a named center, proposals accepted, primitives derived, sealed |
| `monster-create` | a monster kind made With Kyma |

## Run them

    cargo test --no-default-features --lib fixtures::replay -- --nocapture

It prints one line per fixture and `checked: fixtures N/N`, which goes in
every bundle's MANIFEST. A divergence lists where the requests or the record
differ; it gets an entry in `FRICTION.yaml`, never a judgment call. Ids,
times, hashes, wall times and the guide's "What changed recently" and
"Tests" lists (which grow with every `changes.yaml` entry) are left out of
the comparison.

The agent player's scenarios (`../scenarios/`) write a fixture of each run.

## After an intended change

    KYMA_REBLESS=<name>|all cargo test --no-default-features --lib fixtures::replay

writes the new record and the new requests; the model replies stay as
recorded. Say which fixtures were reblessed, and why, in the MANIFEST.

## Record one

    KYMA_FIXTURE=<name> KYMA_LIVE_BASE_URL=http://127.0.0.1:8765/v1 \
      cargo test --no-default-features --lib fixtures::record -- --ignored --nocapture

Models come from `KYMA_LIVE_CHAT_MODEL` and `KYMA_LIVE_UTILITY_MODEL`
(Haiku by default, through the VM's stand-in lane). A fixture is three files:

- `script.yaml`: the pinned session id (the seed of every die), the cast,
  the setup and the steps. Steps: `send`, `claim`, `fight` (foes as in a
  fight's setup), `say`, `world`, `world_say`, `world_accept`, `world_seal`,
  `monster`, `monster_say`.
- `recording.jsonl`: one line per model call: the step that asked (the call
  log's `stage` and `kind`), the request's words, the reply.
- `golden.json`: the record at the end, with ids, times and hashes taken out.

**What may go in the tree:** fixtures built from made-up test cards, or from
real sessions that Erah has marked scrubbed or consented. A recording of
real play stays in Lapis (`Lapis/Resources/kyma/agentic-testing/recordings/`),
with its seed, source session and date. Any session can be recorded from the
app too: set `KYMA_RECORD=<file>` and every model call appends a line.
| `lore-book` | a card's lorebook drives the lore lane: the keyed and constant entries reach the reply prompt (WO-1 item 9) |
