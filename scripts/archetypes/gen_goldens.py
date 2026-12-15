"""Generate Python goldens for Kyma's Rust archetypes engine.

Runs the local Archetypal Intelligence engine (tcv/party/pressure/chain) and
archetypes-core's trajectory.py, with archetypes-core's 88 catalog swapped in,
over the 15 archetype canonicals.

usage: scripts/archetypes/make_harness.sh <archetypes-core dir> <archetypal-intelligence dir> <harness dir>
       python -I scripts/archetypes/gen_goldens.py <harness dir> src-tauri/data/archetypes/sample-cast.json src-tauri/src/archetypes/testdata/goldens.json
"""
import json
import sys

harness, cast_path, out_path = sys.argv[1:4]
sys.path.insert(0, harness)

from archetypes.core.engine.tcv import compute_pair_scores  # noqa: E402
from archetypes.core.engine.party import compute_party_matrix  # noqa: E402
from archetypes.core.engine.pressure import compute_modifiers, compute_pair_resonance, apply_weight_amplifications  # noqa: E402
from archetypes.core.engine.chain import run_chain  # noqa: E402
from archetypes.core.relationships.trajectory import summarize_chain  # noqa: E402
from archetypes.core.scenarios.blocks import SCENARIO_BLOCKS  # noqa: E402
from archetypes.core.situations import SITUATIONS  # noqa: E402

cast_cards = json.load(open(cast_path))["characters"]
chars = []
for c in cast_cards:
    comp = c["primitive_composition"]
    chars.append({
        "id": c["character_id"],
        "name": c["character_name"],
        "primary": [{"primitive_id": e["primitive_id"], "weight": e["weight"]} for e in comp["primary"]],
        "shadow": [{"primitive_id": e["primitive_id"], "weight": e["weight"]} for e in comp.get("shadow", [])],
    })
by_id = {c["id"]: c for c in chars}

out = {"cast": [c["id"] for c in chars]}

# 1. every pair, both orders
pairs = []
for i, a in enumerate(chars):
    for j, b in enumerate(chars):
        if i == j:
            continue
        p = compute_pair_scores(a, b)
        pairs.append({
            "a": p["a"], "b": p["b"], "t": p["t"], "c": p["c"], "v": p["v"],
            "label": p["label"]["label"],
            "tension_detail": p["tension_detail"],
            "complementarity_detail": p["complementarity_detail"],
            "volatility_detail": p["volatility_detail"],
        })
out["pairs"] = pairs

# 2. party matrices
parties = {
    "first5": [c["id"] for c in chars[:5]],
    "mid4": [c["id"] for c in chars[5:9]],
    "all15": [c["id"] for c in chars],
}
out["parties"] = {}
for name, ids in parties.items():
    m = compute_party_matrix([by_id[i] for i in ids])
    out["parties"][name] = {
        "ids": ids,
        "aggregates": m["aggregates"],
        "highlights": m["highlights"],
    }

# 3. modifiers per situation and per block
def mods_dict(m):
    return {
        "t": m.t_scale_modifier, "c": m.c_scale_modifier, "v": m.v_scale_modifier,
        "shadow_boost": m.shadow_trigger_boost,
        "amplifications": m.weight_amplifications,
        "describe": m.describe(),
    }

out["modifiers"] = {sid: mods_dict(compute_modifiers([sid])) for sid in sorted(SITUATIONS)}
out["block_modifiers"] = {bid: mods_dict(compute_modifiers(b.situation_ids)) for bid, b in SCENARIO_BLOCKS.items()}

# 4. amplification + resonance over the first5 party, every block
first5 = [by_id[i] for i in parties["first5"]]
res = []
amps = {}
for bid, b in SCENARIO_BLOCKS.items():
    m = compute_modifiers(b.situation_ids)
    mc = apply_weight_amplifications(first5, m.weight_amplifications) if m.weight_amplifications else first5
    amps[bid] = [{"id": c["id"], "primary": c["primary"], "shadow": c["shadow"]} for c in mc]
    for i in range(len(mc)):
        for j in range(i + 1, len(mc)):
            r = compute_pair_resonance(mc[i], mc[j], b.situation_ids)
            res.append({"block": bid, "a": mc[i]["id"], "b": mc[j]["id"], "r": list(r)})
out["amplified"] = amps
out["resonance"] = res

# 5. chains + trajectories
sequences = {
    "betrayal-arc": ["betrayal-revealed", "camp-and-counsel", "power-vacuum", "loss-and-grief", "revelation"],
    "all14": list(SCENARIO_BLOCKS),
    "temptation-arc": ["temptation", "identity-crisis", "forced-alliance", "shared-victory", "enemy-at-the-gate", "moral-crossroads"],
}
runs = [("first5", "all14"), ("mid4", "temptation-arc"), ("all15", "betrayal-arc"), ("first5", "temptation-arc")]
out["chains"] = []
for party, seq in runs:
    cs = run_chain([by_id[i] for i in parties[party]], [SCENARIO_BLOCKS[b] for b in sequences[seq]])
    summ = summarize_chain(cs)
    out["chains"].append({
        "party": party,
        "party_ids": parties[party],
        "blocks": sequences[seq],
        "block_results": [
            {
                "block_id": br.block_id,
                "modifiers": br.modifiers.describe(),
                "pairs": [
                    {"a": p["a"], "b": p["b"], "t": p["t"], "c": p["c"], "v": p["v"],
                     "label": p["label"]["label"], "resonance": p["resonance"]}
                    for p in br.pair_scores
                ],
                "activated_shadows": [
                    {k: s[k] for k in ("pair_key", "shadow_primitive", "triggered_by", "contribution", "char_name", "triggered_by_name", "description")}
                    for s in br.activated_shadows
                ],
                "critical_moments": [
                    {"pair_key": cm.pair_key, "moment_type": cm.moment_type, "magnitude": cm.magnitude, "description": cm.description}
                    for cm in br.critical_moments
                ],
            }
            for br in cs.block_results
        ],
        "pair_states": [ps.to_dict() for ps in cs.pair_states.values()],
        "summary": summ.to_dict(),
    })

json.dump(out, open(out_path, "w"), indent=None, separators=(",", ":"), ensure_ascii=False, sort_keys=False)
print("pairs", len(pairs), "resonance", len(res), "chains", len(out["chains"]))
for ch in out["chains"]:
    n_cm = sum(len(b["critical_moments"]) for b in ch["block_results"])
    arcs = {}
    for t in ch["summary"]["pair_trajectories"].values():
        arcs[t["arc_type"]] = arcs.get(t["arc_type"], 0) + 1
    print(ch["party"], len(ch["blocks"]), "moments", n_cm, arcs, ch["summary"]["critical_block"])
