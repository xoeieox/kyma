"""Compile Kyma's archetypes pack (S0).

Scoring catalog: archetypes-core 88 (D-042). Card bodies: local Archetypal
Intelligence YAMLs (80). Situations: local catalog (43) + YAML prose.
Blocks + textures: local engine. Sample cast: the 15 archetype canonicals (D-047).

usage: python -I scripts/archetypes/compile_pack.py <archetypes-core dir> <archetypal-intelligence dir> <out dir>
"""
import ast
import hashlib
import json
import sys
from pathlib import Path

import yaml

core_dir, ai_dir, out_dir = map(Path, sys.argv[1:4])
out_dir.mkdir(parents=True, exist_ok=True)


def literal_assignments(path: Path, names: set[str]) -> dict:
    tree = ast.parse(path.read_text())
    found = {}
    for node in tree.body:
        if isinstance(node, ast.Assign) and len(node.targets) == 1:
            t = node.targets[0]
            if isinstance(t, ast.Name) and t.id in names:
                found[t.id] = ast.literal_eval(node.value)
    missing = names - set(found)
    assert not missing, f"{path}: missing {missing}"
    return found


warnings: list[str] = []

# --- primitives (scoring from the 88) ---------------------------------------
P = literal_assignments(core_dir / "archetypes_core/primitives/catalog.py", {"PRIMITIVES"})["PRIMITIVES"]
assert len(P) == 88, len(P)

bodies: dict[str, dict] = {}
for f in sorted((ai_dir / "cards/primitives").glob("*/*.yaml")):
    card = yaml.safe_load(f.read_text())
    cid = card["card_id"]
    # character_examples name historical/imported compositions Kyma does not ship.
    card.pop("character_examples", None)
    for k in ("date_added",):
        if k in card:
            card[k] = str(card[k])
    bodies[cid] = card

primitives = []
for pid in sorted(P):
    p = P[pid]
    entry = {
        "id": pid,
        "name": p["name"],
        "category": p["category"],
        "description": p["description"],
        "tension_with": p["tension_with"],
        "complementary_with": p["complementary_with"],
        "shadow_volatility": p["shadow_volatility"],
        "body": "card" if pid in bodies else "scoring-only",
    }
    primitives.append(entry)
    for rel in ("tension_with", "complementary_with"):
        for other in p[rel]:
            if other not in P:
                warnings.append(f"primitive {pid}.{rel} names unknown primitive {other}")

extra_bodies = sorted(set(bodies) - set(P))
for b in extra_bodies:
    warnings.append(f"card body {b} has no entry in the 88 catalog (body kept, not scored)")
scoring_only = [p["id"] for p in primitives if p["body"] == "scoring-only"]

# --- situations ---------------------------------------------------------------
S = literal_assignments(ai_dir / "archetypes/core/situations/catalog.py", {"SITUATIONS"})["SITUATIONS"]
assert len(S) == 43, len(S)
sit_yaml = {}
for f in sorted((ai_dir / "cards/situations").glob("*/*.yaml")):
    card = yaml.safe_load(f.read_text())
    sit_yaml[card["situation_id"]] = card
assert set(sit_yaml) == set(S), set(sit_yaml) ^ set(S)

situations = []
for sid in sorted(S):
    s = S[sid]
    y = sit_yaml[sid]
    assert y["dynamics"]["intensity"] == s["intensity"], sid
    entry = {"id": sid, **s}
    entry["agent_prompt_fragment"] = y.get("agent_prompt_fragment", "").strip()
    entry["scenario_examples"] = y.get("scenario_examples", [])
    entry["tags"] = y.get("tags", [])
    situations.append(entry)
    for pt in s["pressure_targets"]:
        if pt["primitive_id"] not in P:
            warnings.append(f"situation {sid} pressure target {pt['primitive_id']} is not in the 88 catalog")
    for sa in s["shadow_activators"]:
        if sa not in P:
            warnings.append(f"situation {sid} shadow activator {sa} is not in the 88 catalog")
    for rel in ("complementary_situations", "tension_situations"):
        for other in s.get(rel, []):
            if other not in S:
                warnings.append(f"situation {sid}.{rel} names unknown situation {other}")

# --- blocks ------------------------------------------------------------------
blocks_src = (ai_dir / "archetypes/core/scenarios/blocks.py").read_text()
ns: dict = {}
exec(compile(blocks_src, "blocks.py", "exec"), ns)  # dataclasses only, no imports beyond stdlib
blocks = [b.to_dict() for b in ns["SCENARIO_BLOCKS"].values()]
assert len(blocks) == 14
for b in blocks:
    for sid in b["situation_ids"]:
        assert sid in S, (b["block_id"], sid)

# --- textures ----------------------------------------------------------------
tx = literal_assignments(ai_dir / "archetypes/core/engine/tcv.py", {"_TENSION_TEXTURES", "_COMPLEMENTARITY_TEXTURES"})
textures = {
    "tension": [{"a": a, "b": b, "text": t} for (a, b), t in sorted(tx["_TENSION_TEXTURES"].items())],
    "complement": [{"a": a, "b": b, "text": t} for (a, b), t in sorted(tx["_COMPLEMENTARITY_TEXTURES"].items())],
}

# --- sample cast ---------------------------------------------------------------
cast = []
for f in sorted((ai_dir / "cards/characters/archetypes").glob("*.yaml")):
    card = yaml.safe_load(f.read_text())
    assert card.get("character_type") == "canonical", f
    card["created_date"] = str(card.get("created_date", ""))
    comp = card["primitive_composition"]
    for layer in ("primary", "shadow"):
        for e in comp.get(layer, []):
            if e["primitive_id"] not in P:
                warnings.append(f"sample cast {card['character_id']} {layer} {e['primitive_id']} is not in the 88 catalog")
    psum = sum(e["weight"] for e in comp["primary"])
    if abs(psum - 1.0) > 0.011:
        warnings.append(f"sample cast {card['character_id']} primary weights sum to {psum:.2f}")
    cast.append(card)
assert len(cast) == 15


def dump(obj) -> str:
    return json.dumps(obj, ensure_ascii=False, indent=1, sort_keys=False, default=str) + "\n"


catalog = {
    "primitives": primitives,
    "situations": situations,
    "blocks": blocks,
    "textures": textures,
}
catalog_hash = hashlib.sha256(json.dumps(catalog, sort_keys=True, ensure_ascii=False, default=str).encode()).hexdigest()

pack = {
    "pack": "archetypes",
    "license": "Apache-2.0",
    "sources": {
        "scoring": "archetypes-core 0c1c16e (88-primitive catalog, 04-17 calibration; D-042)",
        "bodies": "Archetypal Intelligence cards (local copy, 80 primitive cards, 43 situation cards)",
        "engine": "Archetypal Intelligence archetypes/core/engine (local copy): blocks, textures",
    },
    "catalog_hash": catalog_hash,
    "counts": {
        "primitives": len(primitives),
        "with_body": len(primitives) - len(scoring_only),
        "scoring_only": len(scoring_only),
        "situations": len(situations),
        "blocks": len(blocks),
        "sample_cast": len(cast),
    },
    "scoring_only": scoring_only,
    "warnings": warnings,
    **catalog,
}

(out_dir / "pack.json").write_text(dump(pack))
(out_dir / "bodies.json").write_text(dump({"catalog_hash": catalog_hash, "drafts": [], "bodies": bodies}))
(out_dir / "sample-cast.json").write_text(dump({"catalog_hash": catalog_hash, "characters": cast}))

print(json.dumps(pack["counts"]))
print("hash", catalog_hash)
print("scoring-only:", scoring_only)
print("extra bodies:", extra_bodies)
print(f"{len(warnings)} warnings")
for w in warnings:
    print("  ", w)
