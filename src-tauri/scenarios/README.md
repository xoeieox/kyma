# Scenarios: the agent player

An agent plays the player, Kyma's own models play the cast, and checks read
what the engine recorded (agentic testing T2; design
`Kyma_Product/design-drafts/KYMA-AGENTIC-TESTING-r2-2026-10-25.md`). A
failed check is play friction: the run writes rows for the Lapis play
ledger, `Lapis/Resources/kyma/agentic-testing/FRICTION-play.md` (Leg B).
Engine divergences found by the replay fixtures go in
`fixtures/FRICTION.yaml` (Leg A).

| Scenario | Seed | Checks |
|---|---|---|
| `let-go` | 3: "I let go" not read as a release | the grab took, the release took, no grip left, narration keeps the record (judge) |
| `fight-moves` | 2: moves flattened to "press the advantage"; 6: bodies and the fight not synced | moves named, the disarm wasn't read as a Strike, a shove, trip, pin or disarm the fight settled as working reached the body record, a disarmed thug stops using his knife move, the narration claims no move worked that didn't (judge, given the fight's results) |
| `refused-stays-refused` | 1: the narrator contradicts the record | the refused grab stays refused, no line acts on it (judge) |
| `body-after` | none (Lab's harness gaps 1, 2 and the declare stream, 10-26) | once the record shows the foe's knife gone, no fight line (declared or settled) uses Knife; a foe's line read by name; the judge asked again after an empty reply |
| `kind-record` | none (Lab's harness gap 4, 10-26) | a monster made With Kyma: its kind record holds the name and the accepted words, nothing left waiting |
| `create-surface` | none (Lab's testing surface, 10-26) | Create with no player: a draft named With Kyma and saved, an item made With Kyma and saved, a card with a lorebook imported, both readings read; no suggestion left waiting, nothing left queued |

## Run

    KYMA_SCENARIO=<id>|all KYMA_LIVE_BASE_URL=http://127.0.0.1:8765/v1 \
      KYMA_SCENARIO_OUT=<dir> \
      cargo test --no-default-features --lib scenarios::run -- --ignored --nocapture

Cast models: `KYMA_LIVE_CHAT_MODEL`, `KYMA_LIVE_UTILITY_MODEL`. The agent
and the judge: `KYMA_PLAYER_MODEL`, `KYMA_JUDGE_MODEL` (default: the chat
model). Each seat can sit on its own server: `KYMA_LIVE_UTILITY_BASE_URL`,
`KYMA_PLAYER_BASE_URL`, `KYMA_JUDGE_BASE_URL` (default: `KYMA_LIVE_BASE_URL`).
`KYMA_SCENARIO` also takes a comma list. `KYMA_SCENARIO_RUNS=<n>` plays each
scenario n times (folders end `-p1`, `-p2`, ...) and writes
`summary-<time>.md`: per scenario, how many passes were clean, and per check,
N of M. Every pass rolls the same dice (one session id), so what varies is
the models; the pass rate is the unit to report, not one run.
`KYMA_SCENARIO_REROLL=1` gives each pass its own session id (`<id>-p<n>`), so
each pass rolls its own dice; use it when a check depends on a roll (a
shove that never works on the fixed dice is never tested). Each pass's
fixture keeps the id it played, so it still replays exactly.

**On your own seats:** copy `seats.example.env` to `seats.local.env`
(gitignored), fill in the servers and models, and run `./run.sh`. Anything
set in the shell wins over the file. No server address goes in the tree.

Reply budgets: `KYMA_LLM_<SEAT>_MAX_TOKENS` for `CHAT`, `UTILITY`,
`PLAYER` and `JUDGE`, then `KYMA_LLM_MAX_TOKENS`, else the app's 16384.
Tests never read `.env`, so set these in the shell. A pass that stops early
(a reply out of room, a server error) is reported, and its verdicts are
VOID: left out of the pass rates and the ledger rows. So is a judge answer
with no YES or NO. The summary says how many passes ran to the end.

On Erah's seats (D-208), for example the cast on the 27B and the agent and
judge on FlashNext:

    KYMA_SCENARIO=all KYMA_SCENARIO_RUNS=5 \
      KYMA_LIVE_BASE_URL=http://<27b-host>:8081/v1 KYMA_LIVE_CHAT_MODEL=gravitywell-27b \
      KYMA_PLAYER_BASE_URL=http://<flashnext-host>:30000/v1 KYMA_PLAYER_MODEL=<flashnext model> \
      KYMA_JUDGE_BASE_URL=http://<flashnext-host>:30000/v1 KYMA_JUDGE_MODEL=<flashnext model> \
      KYMA_SCENARIO_OUT=<dir> \
      cargo test --no-default-features --lib scenarios::run -- --ignored --nocapture

Each run writes `<id>-<time>/`:

- `transcript.md`: the story as a person reads it, the bodies at the end,
  each check with PASS, FAIL, SKIP or VOID.
- `result.json`: the verdicts.
- `friction-rows.md`: one `B-?` row per failed check, in the play ledger's
  columns. Number them when they go into Lapis.
- `calls.jsonl` (the call log) and `recording.all.jsonl` (every call's words).
- `fixture/`: the run as a replay fixture (the agent's lines become `send`
  or `say` steps; its calls and the judge's are left out). Copy it to
  `fixtures/<name>/` once the behaviour is the one to keep.

## Write one

`<id>.yaml` holds a fixture's setup (session id, user, cast, canon, guide,
bodies, anchors, claims), plus:

- `about`, `seed` (the seed scenario it tests, if any).
- `opening`: fixture steps played before the agent's first turn. Besides
  the session's (`send`, `claim`, `fight`, `say`, `world*`, `monster*`),
  Create's: `draft: <line>` (a character draft, opened by Kyma),
  `draft_say: <line>`, `draft_accept` (every waiting suggestion),
  `draft_age: "52"` (the Age typed at the desk; a draft saves only with one, D-188),
  `draft_save` (to the roster; its reading is queued, as in the app),
  `item: {name, kind}` (`kind` defaults to `item`; `setting` for a place),
  `item_say`, `item_accept`, `item_save: {field: value, ...}` (typed at the
  desk, then saved with a version cut; `{}` for none), `monster: <name>`
  (a monster kind, opened by Kyma), `monster_say`, `monster_accept` (every
  waiting suggestion on the monster), `import: {name, description,
  scenario, book}` (a card to the roster, `book` its `character_book`; its
  reading is queued), and `read_queue` (read every queued reading now, as
  the app's background worker would). Settings (slice 1): `world_bind` (play
  this session in the world the script made), `first_run` (log what the
  first-run path shows: model, character, world optional), and
  `setting: {level: app|world|session, id: play.canon, value: strict}` (set
  a setting at that level as Settings or the session menu do; no `value`
  clears it). Each writes the setting's value and where it came from to the
  settings log, and each turn logs what it plays by when that changed.
- `player`: `brief` (who the agent plays and how), `goals` (one per turn),
  optional `lines` (typed as written instead of asking the agent), and
  optional `mid` (`{"3": [steps]}`: steps played before turn 3, for a
  change made in the middle of play).
  Left out when the opening is the whole run (a Create scenario, no session).
- `checks`: each has `id`, `why`, `severity` (default `major`), optional
  `needs` (another check's id: skipped when that one failed), and one test.
  `severity: precondition` marks a check that only says what the run
  reached (a roll that worked): unmet, it shows as SKIP, never FAIL. A pass
  is clean when nothing in it FAILs. One test per check:
  `block_has` / `block_lacks` (the BODIES block), `log_has` / `log_lacks`
  (`{any: [...], source, refused}` over the body log, any case),
  `fight_lacks` (a substring of the fight's lines), `fight_has` (strings
  that one fight line must all contain, any case; `/pin|pins/` means one of
  these whole words; mostly a `needs` for a
  check that only means something when a roll worked), `fight_after`
  (`{after: [...], lacks: [...]}`: after the first fight line with all of
  `after`, no line has all of `lacks`), `body_after` (`{after: {any,
  source, refused}, lacks: [...]}`: after the first body log line that
  matches `after`, no fight line written after it has all of `lacks`), or
  `judge: {ask, want: yes|no}`. The judge gets the story, the fight's
  results and the record of bodies, and is told the scenario's cast (the
  player, the cards, the fighters) are the only ones who act: a prop or a
  thing of the world that shares a word with a name never acts. An empty
  reply (or a failed call) is asked again, up to twice; `result.json`
  counts it as `retries` and the summary totals it. Create's lanes of the
  record: `draft_has` / `item_has` / `roster_has` / `kind_has` (strings
  the lane must all contain, any case) and `draft_lacks` / `item_lacks` /
  `roster_lacks` / `kind_lacks` (one string). `settings_have` (strings) and
  `settings_lack` (one) read the settings log. `draft` is the draft and its
  conversation with Kyma, `item` the
  item, its versions and its conversation, `roster` each card with its
  lorebook and reading plus the readings still queued or failed, `kind`
  every monster kind in the library (folded through its variants), each
  with the monsters `placed` from it and the `fighters` made from it with
  their sheets, plus the monster's conversation with Kyma. Match the
  record's JSON as written, e.g. `"\"status\":\"saved\""`.

A corpus can live outside the tree: `KYMA_SCENARIO_DIR=<dir>` is where
`KYMA_SCENARIO=all` and each id are looked up (an id the folder lacks falls
back to the tree's), so a seeded fuzz corpus needs no rebuild.

Fight lines carry fighters by id (a monster's is `mon:<id>`). The fight
checks read each line as written and again with every id as the
fighter's name, so `'"actor":"Red Sash Thug"'` finds a foe's line.

Weapon, pin and grapple checks key on the body log (`log_has`,
`body_after`), not on the fight's words for a move: the referee
paraphrases what was tried and can drop the weapon (Erah's standing
ruling, 10-26). The fight's own words are for prose-level checks.

Engine checks come first. A `judge` answer is that model's opinion and is
reported as one, never as a fact.

## Saved runs

`runs/<id>.jsonl` (every call of one live run, the agent's and the judge's
included) and `runs/<id>.result.json` play again offline in
`scenarios::saved_runs_replay`: same lines, same rolls, same verdicts. That
tests the loop, not Kyma. Saved runs use made-up cards only, like fixtures.
