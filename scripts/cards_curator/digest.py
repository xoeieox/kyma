""""5 cards for today" digest (spec §4.6, §4.7; DoD-4).

Posture, stated once and enforced:

  * the digest is AGENT-SIDE CLIENT-SIDE PRESENTATION for the single user. It is
    never a network-served ordered browse surface (gate 6 / FROM-LAB-SEAMS-CLARIFIED
    §E.6 ranking ban). If a digest surface ever becomes a networked endpoint for
    other consumers, that needs a separate ruling FIRST.
  * pool = new ingests since the last digest; cross-day repeat suppression keeps
    yesterday's picks out of today's; an empty store / empty pool is HANDLED,
    not crashed, and says so honestly.
  * only vetted SFW rows enter the pool (quarantined cards never appear on any
    propose surface - gate 1c).
  * the made_with footer is present on every digest, including the agent
    (gate 7, never optional).
"""
import json

from . import gates


def build_digest(store, curator=None, n=5, day=None):
    """Returns the digest payload. No model call: this is a code-side selection
    over the vetted store, which is what makes it safe to run on a schedule."""
    from .store import today                       # local import: avoids cycle at import time
    day = day or today()
    rows = store.cards(vet_state="vetted", limit=5000, sfw_only=True)
    seen = set(store.digest_recent_ids(days=7))
    last_day = store.get_meta("digest_last_day")
    if last_day and day == last_day:
        # same-day re-run: pool stays what it was (idempotent digest)
        prev = store.digest_today_ids()
        if prev:
            return gates.made_with({"day": day, "cards": [_brief(store, i) for i in prev],
                                    "pool_size": store.count("cards"), "repeat": True})
        pool = [r for r in rows if r["id"] not in seen]
    else:
        pool = [r for r in rows if r["id"] not in seen]
    if not pool:
        return gates.made_with({"day": day, "cards": [], "pool_size": 0,
                                "note": "nothing new to propose: the vetted SFW slice is "
                                        "empty or every vetted card was already digested "
                                        "in the last 7 days"})
    picks = _pick(pool, n, curator=curator)
    ids = [c["id"] for c in picks]
    store.digest_add(ids, len(pool))
    store.set_meta("digest_last_day", day)
    store.history_add(getattr(curator, "session_id", "digest"), "digest",
                      payload={"day": day, "ids": ids, "pool_size": len(pool),
                               "suppressed": len(rows) - len(pool), "n": n})
    return gates.made_with({"day": day, "cards": [_brief(store, i) for i in ids],
                            "pool_size": len(pool), "n": len(ids)})


def _pick(pool, n, curator=None):
    """Deterministic, explainable ordering for ONE user's own screen: taste
    assertions first (client-side steering, §3.4), then newest ingest, tie-broken
    by id. (This is presentation ordering for a single seat - gate 6 is about
    network-served ranked browse, which this is not.)"""
    if curator is not None:
        try:
            from .curator import _steer                # client-side steering (§3.4)
            pool = _steer(pool, curator.store.taste_assertions())
        except Exception:                                  # steering never breaks the digest
            pass
    ordered = sorted(pool, key=lambda r: (r.get("ingested_at") or "", r["id"]), reverse=True)
    return ordered[:int(n)]


def _brief(store, card_id):
    c = store.get_card(card_id)
    if not c:
        return {"id": card_id, "missing": True}
    return {"id": c["id"], "name": c["name"], "creator": c["creator"],
            "origin_platform": c["origin_platform"], "card_style": c["card_style"],
            "token_count": c["token_count"],
            "consent_state": c["consent_state"],
            "vet_state": c["vet_state"],
            "display": gates.display_fields(json.loads(c["chara_json"] or "{}"))}
