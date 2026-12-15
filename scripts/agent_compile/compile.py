#!/usr/bin/env python3
"""Starting compiler: an agent's own stores to a Kyma agent package (D-316).

Kyma knows no agent framework (D-312). An agent keeps its canonical stores;
this script reads them and writes the character version Kyma imports: a
standard Character Card v3 with its lore as the card's book, stamped in
`extensions.kyma.source`. Each framework adapts this script to its own
stores; two sources are built in to show the shape is general:

  folder   a plain folder (see README.md for the layout)
  letta    a Letta Agent File (.af)

The output is content-addressed: `rev` is a hash of what was read, the card
is written as canonical JSON, and no time goes in unless --stamp-time is
given. Compiling the same stores twice writes the same bytes, and Kyma
records "checked, unchanged" (D-317).

What is never copied: the agent's notes about its user (a Letta `human`
block, a folder's `user/`), tool code, tool environment and secrets
(D-315). Prior history is copied only with --with-history.

Standard library only. Usage:
  compile.py folder PATH  -o OUT_DIR [--with-history] [--stamp-time]
  compile.py letta  FILE.af -o OUT_DIR [--agent N] [--with-history] [--stamp-time]
"""
from __future__ import annotations

import argparse
import datetime as _dt
import hashlib
import json
import re
import sys
from pathlib import Path

COMPILER = "kyma-agent-compile"
COMPILER_VERSION = "0.1.0"
PACKAGE_VERSION = 1

# ───────────────────────── shared ─────────────────────────


def canonical(v) -> str:
    """Sorted keys, no extra whitespace: the form hashes are taken over."""
    return json.dumps(v, sort_keys=True, ensure_ascii=False, separators=(",", ":"))


def sha256(b: bytes) -> str:
    return hashlib.sha256(b).hexdigest()


def slug(s: str) -> str:
    return re.sub(r"[^a-z0-9]+", "-", s.lower()).strip("-") or "agent"


def entry(title: str, content: str, keys: list[str], order: int, from_session: str | None = None) -> dict:
    e = {
        "comment": title,
        "content": content.strip(),
        "enabled": True,
        "insertion_order": order,
        "keys": keys or [title],
        "use_regex": False,
        "extensions": {},
    }
    if from_session:
        # Loop-back (r1 §4.3): lore grown from a Kyma session says so, and
        # Kyma does not read it back into that same session.
        e["extensions"] = {"kyma": {"from": {"session": from_session}}}
    return e


class Agent:
    """What any source boils down to before it becomes a card."""

    def __init__(self, agent_id: str, name: str):
        self.agent_id = agent_id
        self.name = name
        self.creator = ""
        self.description = ""
        self.personality = ""
        self.scenario = ""
        self.first_mes = ""
        self.alternate_greetings: list[str] = []
        self.mes_example = ""
        self.system_prompt = ""
        self.tags: list[str] = []
        self.lore: list[dict] = []
        self.retained_state = ""
        self.history: list[dict] = []  # SillyTavern chat lines, only with --with-history
        self.inputs: list[tuple[str, bytes]] = []  # (name, bytes) of every store read, for rev


def rev_of(a: Agent) -> str:
    h = hashlib.sha256()
    for name, b in sorted(a.inputs):
        h.update(name.encode() + b"\0" + sha256(b).encode() + b"\n")
    h.update(f"{COMPILER}@{COMPILER_VERSION}".encode())
    return h.hexdigest()[:16]


def card_of(a: Agent, stamp_time: bool) -> dict:
    rev = rev_of(a)
    source = {"agent_id": a.agent_id, "rev": rev, "compiler": COMPILER, "compiler_version": COMPILER_VERSION}
    data = {
        "name": a.name,
        "description": a.description.strip(),
        "personality": a.personality.strip(),
        "scenario": a.scenario.strip(),
        "first_mes": a.first_mes.strip(),
        "alternate_greetings": [g.strip() for g in a.alternate_greetings if g.strip()],
        "mes_example": a.mes_example.strip(),
        "system_prompt": a.system_prompt.strip(),
        "post_history_instructions": "",
        "creator_notes": f"Compiled from agent {a.agent_id} (rev {rev}). Edit the agent's own stores and compile again; edits made in Kyma are marked as a divergence.",
        "creator": a.creator,
        "character_version": rev,
        "tags": sorted(set(a.tags)),
        # CCv3 provenance, readable by any app (r1 §4.1).
        "source": [f"agent:{a.agent_id}@{rev}"],
        "group_only_greetings": [],
        "extensions": {"kyma": {"source": source}},
    }
    if a.lore:
        data["character_book"] = {"name": f"{a.name}'s own lore", "entries": a.lore, "extensions": {}}
    if a.retained_state.strip():
        data["extensions"]["kyma"]["retained_state"] = a.retained_state.strip()
    if stamp_time:
        now = _dt.datetime.now(_dt.timezone.utc)
        source["compiled_at"] = now.isoformat(timespec="seconds")
        data["modification_date"] = int(now.timestamp())
    return {"spec": "chara_card_v3", "spec_version": "3.0", "data": data}


def write_package(a: Agent, out: Path, with_history: bool, stamp_time: bool) -> dict:
    out.mkdir(parents=True, exist_ok=True)
    card = card_of(a, stamp_time)
    base = slug(a.name)
    files: dict[str, bytes] = {}
    files[f"{base}.card.json"] = (json.dumps(card, sort_keys=True, ensure_ascii=False, indent=2) + "\n").encode()
    if with_history and a.history:
        head = {"user_name": "You", "character_name": a.name, "create_date": "", "chat_metadata": {}}
        lines = [canonical(head)] + [canonical(m) for m in a.history]
        files[f"{base}.history.jsonl"] = ("\n".join(lines) + "\n").encode()
    for name, b in files.items():
        (out / name).write_bytes(b)
    manifest = {
        "kyma_agent_package": PACKAGE_VERSION,
        "agent_id": a.agent_id,
        "rev": card["data"]["extensions"]["kyma"]["source"]["rev"],
        "compiler": COMPILER,
        "compiler_version": COMPILER_VERSION,
        "files": {n: sha256(b) for n, b in sorted(files.items())},
    }
    manifest["package_sha256"] = sha256(canonical(manifest["files"]).encode())
    (out / "package.json").write_text(json.dumps(manifest, sort_keys=True, indent=2) + "\n")
    return manifest


# ───────────────────────── source 1: a plain folder ─────────────────────────

FRONT = re.compile(r"\A---\n(.*?)\n---\n?", re.S)


def front_matter(text: str) -> tuple[dict, str]:
    """A tiny `key: value` header between --- lines; lists are comma-separated."""
    m = FRONT.match(text)
    if not m:
        return {}, text
    meta = {}
    for line in m.group(1).splitlines():
        if ":" in line:
            k, v = line.split(":", 1)
            meta[k.strip().lower()] = v.strip()
    return meta, text[m.end():]


def read_folder(root: Path, with_history: bool) -> Agent:
    meta_path = root / "agent.json"
    if not meta_path.is_file():
        raise SystemExit(f"{root}: no agent.json (needs at least agent_id and name)")
    raw = meta_path.read_bytes()
    meta = json.loads(raw)
    if not meta.get("agent_id") or not meta.get("name"):
        raise SystemExit(f"{meta_path}: agent_id and name are required")
    a = Agent(str(meta["agent_id"]), str(meta["name"]))
    a.creator = str(meta.get("creator", ""))
    a.tags = [str(t) for t in meta.get("tags", [])]
    a.inputs.append(("agent.json", canonical({k: v for k, v in meta.items()}).encode()))

    def text(name: str) -> str:
        p = root / name
        if not p.is_file():
            return ""
        b = p.read_bytes()
        a.inputs.append((name, b))
        return b.decode("utf-8")

    a.description = text("persona.md")
    a.personality = text("personality.md")
    a.scenario = text("scenario.md")
    a.system_prompt = text("system.md")
    a.mes_example = text("examples.md")
    a.retained_state = text("retained_state.txt")
    greet = text("greetings.md")
    if greet.strip():
        parts = [p for p in re.split(r"\n-{3,}\n", greet) if p.strip()]
        a.first_mes, a.alternate_greetings = parts[0], parts[1:]
    mem = root / "memory"
    if mem.is_dir():
        for i, p in enumerate(sorted(mem.glob("*.md"))):
            b = p.read_bytes()
            a.inputs.append((f"memory/{p.name}", b))
            fm, body = front_matter(b.decode("utf-8"))
            title = fm.get("title") or p.stem.replace("-", " ").replace("_", " ").strip().capitalize()
            keys = [k.strip() for k in fm.get("keys", "").split(",") if k.strip()]
            a.lore.append(entry(title, body, keys, i, fm.get("from_session") or None))
    # user/ is the agent's notes about its person: never compiled (D-315).
    hist = root / "history.jsonl"
    if with_history and hist.is_file():
        b = hist.read_bytes()
        a.inputs.append(("history.jsonl", b))
        a.history = [json.loads(l) for l in b.decode("utf-8").splitlines() if l.strip()]
    return a


# ───────────────────────── source 2: a Letta Agent File ─────────────────────────

NOT_CHARACTER = {"human", "user"}  # blocks about the person, not the character


def letta_blocks(doc: dict, agent: dict) -> list[dict]:
    """Memory blocks, inline (older .af) or by id into the file's `blocks` (newer)."""
    for key in ("core_memory", "memory_blocks", "blocks"):
        v = agent.get(key)
        if isinstance(v, list) and v and isinstance(v[0], dict):
            return v
    mem = agent.get("memory")
    if isinstance(mem, dict) and isinstance(mem.get("blocks"), list):
        return mem["blocks"]
    ids = agent.get("block_ids") or []
    by_id = {b.get("id"): b for b in doc.get("blocks", []) if isinstance(b, dict)}
    return [by_id[i] for i in ids if i in by_id]


def letta_text(content) -> str:
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(c.get("text", "") for c in content if isinstance(c, dict) and c.get("type", "text") == "text")
    return ""


def read_letta(path: Path, index: int, with_history: bool) -> Agent:
    raw = path.read_bytes()
    doc = json.loads(raw)
    agents = doc.get("agents") if isinstance(doc.get("agents"), list) else [doc]
    if not agents or index >= len(agents):
        raise SystemExit(f"{path}: no agent {index}")
    ag = agents[index]
    name = str(ag.get("name") or "").strip()
    if not name:
        raise SystemExit(f"{path}: the agent has no name")
    a = Agent(str(ag.get("id") or f"letta:{slug(name)}"), name)
    a.creator = "letta"
    a.tags = [str(t) for t in ag.get("tags", []) if isinstance(t, str)]
    blocks = letta_blocks(doc, ag)
    # Only what makes the character goes into rev: secrets, tools and the
    # person's block never touch the package, so changing them is no change.
    kept = []
    for i, b in enumerate(blocks):
        label = str(b.get("label") or b.get("name") or f"block {i}").strip()
        value = str(b.get("value") or "").strip()
        if not value or label.lower() in NOT_CHARACTER:
            continue
        kept.append({"label": label, "value": value})
        if label.lower() == "persona":
            a.description = value
        else:
            a.lore.append(entry(label.replace("_", " ").capitalize(), value, [label], len(a.lore)))
    a.inputs.append(("letta.blocks", canonical(kept).encode()))
    if with_history:
        for m in ag.get("messages", []) or []:
            role, text = m.get("role"), letta_text(m.get("content")).strip()
            if role in ("user", "assistant") and text:
                a.history.append({"name": name if role == "assistant" else "You", "is_user": role == "user", "mes": text})
        a.inputs.append(("letta.history", canonical(a.history).encode()))
    return a


# ───────────────────────── main ─────────────────────────


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("kind", choices=["folder", "letta"])
    ap.add_argument("path", type=Path)
    ap.add_argument("-o", "--out", type=Path, required=True)
    ap.add_argument("--agent", type=int, default=0, help="which agent in a multi-agent .af (from 0)")
    ap.add_argument("--with-history", action="store_true", help="also write prior history as a SillyTavern chat")
    ap.add_argument("--stamp-time", action="store_true", help="put the compile time in the card (the bytes then change every run)")
    args = ap.parse_args(argv)
    a = read_folder(args.path, args.with_history) if args.kind == "folder" else read_letta(args.path, args.agent, args.with_history)
    m = write_package(a, args.out, args.with_history, args.stamp_time)
    # Performed, not lived (REVIEW-D 4.5): say at the seam what of the memory
    # came from a Kyma session, so the compiling agent can keep it out of its
    # self-description. See README.md.
    performed = sum(1 for e in a.lore if "from" in e.get("extensions", {}).get("kyma", {}))
    note = f", {performed} performed in Kyma (from_session: do not bake this into the persona)" if performed else ""
    print(f"{a.name}: agent {m['agent_id']}, rev {m['rev']}, {len(a.lore)} lore entries{note} -> {args.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
