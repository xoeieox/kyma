#!/usr/bin/env python3
"""Where a session's model time goes, from Kyma's model-call log.

Kyma writes one JSON line per model call (and one per turn) to
`logs/model-calls.jsonl` in its app-data folder, or to the file `KYMA_CALL_LOG`
names. This prints, for each turn, the calls it made in order; then totals
per stage and per model kind; then how long the player waited per turn.

    python3 scripts/model_calls_report.py [LOG] [--session ID] [--last N] [--rate PREFILL,DECODE]

`--rate` (tokens per second) adds an estimate of what the same calls would
cost on another server: prompt tokens at the prefill rate plus completion
tokens at the decode rate. Calls with no token counts are estimated from
their character counts (about four characters per token).
"""
import argparse
import json
import os
import sys
from collections import OrderedDict, defaultdict


def default_log():
    env = os.environ.get("KYMA_CALL_LOG")
    if env and env != "0":
        return env
    home = os.path.expanduser("~")
    for d in (
        os.path.join(home, "Library", "Application Support", "com.erhei.kyma"),
        os.path.join(home, ".local", "share", "com.erhei.kyma"),
    ):
        p = os.path.join(d, "logs", "model-calls.jsonl")
        if os.path.exists(p):
            return p
    return "model-calls.jsonl"


def tokens(c):
    pt = c.get("prompt_tokens")
    ct = c.get("completion_tokens")
    est = False
    if pt is None:
        pt = (c.get("system_chars", 0) + c.get("prompt_chars", 0)) // 4
        est = True
    if ct is None:
        ct = (c.get("reply_chars", 0) + c.get("reasoning_chars", 0)) // 4
        est = True
    return pt, ct, est


def secs(ms):
    return f"{ms / 1000:6.1f}s"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("log", nargs="?", default=default_log())
    ap.add_argument("--session")
    ap.add_argument("--last", type=int, help="only the last N turns")
    ap.add_argument("--rate", help="PREFILL,DECODE tokens per second, for an estimate")
    ap.add_argument("--quiet", action="store_true", help="totals only")
    a = ap.parse_args()
    rate = tuple(float(x) for x in a.rate.split(",")) if a.rate else None

    calls, turns = [], {}
    with open(a.log) as f:
        for raw in f:
            raw = raw.strip()
            if not raw:
                continue
            try:
                x = json.loads(raw)
            except json.JSONDecodeError:
                continue
            if a.session and x.get("session") != a.session:
                continue
            if x.get("line") == "turn":
                turns[x["turn"]] = x
            elif x.get("line") == "call":
                calls.append(x)

    by_turn = OrderedDict()
    for c in calls:
        by_turn.setdefault(c.get("turn") or "-", []).append(c)
    keys = list(by_turn)
    if a.last:
        keys = keys[-a.last:]
    keep = set(keys)
    calls = [c for c in calls if (c.get("turn") or "-") in keep]

    def est_ms(c):
        pt, ct, _ = tokens(c)
        return 1000 * (pt / rate[0] + ct / rate[1])

    if not a.quiet:
        print(f"# Model calls in {a.log}\n")
        for t in keys:
            cs = by_turn[t]
            info = turns.get(t, {})
            head = f"## turn {t} ({info.get('turn_kind') or cs[0].get('turn_kind') or 'none'})"
            if info:
                head += f": the player waited {secs(info['wall_ms']).strip()}"
            print(head)
            for c in cs:
                pt, ct, est = tokens(c)
                tag = " ~" if est else ""
                flags = []
                if c.get("retry"):
                    flags.append("retry:" + c["retry"])
                if c.get("background"):
                    flags.append("after the turn")
                if c.get("error"):
                    flags.append("ERROR")
                if c.get("finish") == "length":
                    flags.append("cut off")
                if c.get("reasoning_tokens"):
                    flags.append(f"{c['reasoning_tokens']} reasoning")
                e = f"  est {secs(est_ms(c))}" if rate else ""
                print(f"  {secs(c['wall_ms'])}  {c.get('stage', '?'):20} {c.get('kind') or '-':8} {c.get('served') or c.get('model', ''):22} {pt:6} in {ct:5} out{tag}{e}  {' '.join(flags)}")
            print()

    print("## By stage (all turns)\n")
    agg = defaultdict(lambda: [0, 0, 0, 0, 0, 0.0])
    for c in calls:
        k = (c.get("stage", "?"), c.get("kind") or "-", bool(c.get("background")))
        pt, ct, _ = tokens(c)
        r = agg[k]
        r[0] += 1
        r[1] += c["wall_ms"]
        r[2] += pt
        r[3] += ct
        r[4] += 1 if c.get("retry") else 0
        r[5] += est_ms(c) if rate else 0
    total = sum(r[1] for r in agg.values()) or 1
    print(f"| stage | kind | calls | retries | wall | share | avg | tokens in | tokens out{' | est' if rate else ''} |")
    print(f"|---|---|---|---|---|---|---|---|---{'|---' if rate else ''}|")
    for (stage, kind, bg), r in sorted(agg.items(), key=lambda kv: -kv[1][1]):
        name = stage + (" (after the turn)" if bg else "")
        est = f" | {r[5] / 1000:.1f}s" if rate else ""
        print(f"| {name} | {kind} | {r[0]} | {r[4]} | {r[1] / 1000:.1f}s | {100 * r[1] / total:.0f}% | {r[1] / r[0] / 1000:.1f}s | {r[2]} | {r[3]}{est} |")

    print("\n## By model kind\n")
    kinds = defaultdict(lambda: [0, 0, 0, 0])
    for c in calls:
        pt, ct, _ = tokens(c)
        k = kinds[c.get("kind") or "-"]
        k[0] += 1
        k[1] += c["wall_ms"]
        k[2] += pt
        k[3] += ct
    for kind, k in sorted(kinds.items(), key=lambda kv: -kv[1][1]):
        print(f"- {kind}: {k[0]} calls, {k[1] / 1000:.1f}s, {k[2]} tokens in, {k[3]} out")

    waits = [turns[t]["wall_ms"] for t in keys if t in turns]
    if waits:
        fg = [c for c in calls if not c.get("background") and (c.get("turn") or "-") in turns]
        in_calls = sum(c["wall_ms"] for c in fg)
        n = len(waits)
        print(f"\n## The player's wait\n\n{n} turns, {sum(waits) / 1000:.1f}s in all, {sum(waits) / n / 1000:.1f}s on average, longest {max(waits) / 1000:.1f}s.")
        print(f"Model calls in the wait: {len(fg)} ({len(fg) / n:.1f} a turn), {in_calls / 1000:.1f}s; outside model calls: {(sum(waits) - in_calls) / 1000:.1f}s.")


if __name__ == "__main__":
    sys.exit(main())
