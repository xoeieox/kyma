# Starting compiler: agent stores to a Kyma agent package

A starting point (D-316), meant to be adapted by each agent framework. Kyma itself knows no framework (D-312): it only reads the package this writes. The agent keeps its canonical stores; this script makes the character version from them. Run it again whenever the stores change and import the result; Kyma matches it by `agent_id` and makes a new version only when something in it is new (D-317).

```
python3 scripts/agent_compile/compile.py folder PATH -o OUT_DIR [--with-history] [--stamp-time]
python3 scripts/agent_compile/compile.py letta FILE.af -o OUT_DIR [--agent N] [--with-history] [--stamp-time]
python3 -m unittest scripts/agent_compile/test_compile.py
```

## The package

- `<name>.card.json`: a Character Card v3. Lore is the card's `character_book`. The stamp is in two places: CCv3 `source` (`agent:<id>@<rev>`) and `character_version` for other apps, and `extensions.kyma.source` (`agent_id`, `rev`, `compiler`, `compiler_version`, `compiled_at` only with `--stamp-time`) for Kyma.
- `<name>.history.jsonl`: prior history as a SillyTavern chat, only with `--with-history`. Kyma's chat import reads it.
- `package.json`: the manifest: `agent_id`, `rev`, each file's sha256 and `package_sha256` over them.

`rev` is a hash of what was read, and the card is canonical JSON, so the same stores always give the same bytes.

Optional fields Kyma reads:
- `extensions.kyma.retained_state`: the last thing the character was doing when the scene ended, was checkpointed or was chaptered (R6) — an activity, not a posed tableau. Kyma tells it first, verbatim, at the character's next first opening; after a few showings it becomes memory rather than a billboard (REVIEW-D 4.1), and a release row ends it.
- On a lore entry, `extensions.kyma.from.session`: the Kyma session this memory came from (from a digest). Kyma does not read it back into that session, so a memory isn't doubled.

## Performed, not lived (REVIEW-D 4.5)

A lore entry carrying `from_session` was said on a stage, not lived. Keep that
provenance all the way through the journal and every recompile: keep the
header, and never strip it to tidy a folder. And the rule for the persona
fields: **do not bake scene-text into self-description.** A line the character
said in play may become something she remembers doing; it must not become who
she is. A character quoting her own performances across generations of
recompiles is a loop of a person. The compiler prints how many lore entries
came from Kyma sessions, so an agent sees at the seam what of its memory was
performed.

## Source 1: a plain folder

| File | Becomes |
|---|---|
| `agent.json` | `agent_id` and `name` (required), `creator`, `tags` |
| `persona.md` | description |
| `personality.md`, `scenario.md`, `system.md`, `examples.md` | those card fields |
| `greetings.md` | first message; more greetings after lines of `---` |
| `memory/*.md` | one lore entry each; an optional header `---` / `title:` / `keys: a, b` / `from_session:` / `---` |
| `retained_state.txt` | the held state: the last activity when the scene ended |
| `history.jsonl` | prior history (SillyTavern chat), with `--with-history` |
| `user/` | **never read**: the agent's notes about its person |

## Source 2: a Letta Agent File (`.af`)

The `persona` block becomes the description and every other memory block a lore entry named by its label. Inline blocks (older files) and `block_ids` into the file's `blocks` (newer files) both work. Messages become history only with `--with-history`.

Never copied: the `human` block (it is about the user), the framework's system prompt, tools, tool code, tool environment variables and any secret (D-315). Changing those doesn't change `rev`.

## Adapting it

Write a `read_<yours>()` that fills an `Agent` and records each store it read in `inputs`; `write_package` does the rest. Keep notes about the person out, as both readers here do. The fixtures under `fixtures/` are invented characters; `fixtures/expected/` is what the tests compare against, and Kyma's own test imports those cards.
