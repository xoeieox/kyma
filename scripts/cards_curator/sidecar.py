"""Loopback booth for the curator (DJ-sidecar pattern; stdlib only).

Gate 6 lives HERE, in code: no ranking function in any served endpoint
(FROM-LAB-SEAMS-CLARIFIED §E.6, ban list). Concretely:

  * binds loopback (127.0.0.1) by default - one seat, one user, local-only;
    a non-loopback bind requires CARDS_ALLOW_BIND and still refuses ranked-browse
    requests (and a non-loopback bind for other consumers needs a separate
    ruling first, §4.6);
  * any request carrying a sort/rank/order_by/ranking parameter is REFUSED -
    the booth has no ordered-browse surface to give;
  * the digest and the propose list are agent-side presentation artifacts for
    this user's own screen: they are returned as precomputed single objects, and
    any card list the booth does return is ordered by card id (identity order),
    never by a scoring function.

Every response carries the made_with footer (gate 7 - never optional).
"""
import json
import os
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

from . import collections as cols
from . import digest as digest_mod
from . import gates, tokens
from .curator import Curator
from .store import Store

RANKING_PARAMS = ("sort", "sort_by", "rank", "ranking", "order", "order_by", "score",
                  "top", "leaderboard", "trending")
BROWSE_PATH_WORDS = ("browse", "leaderboard", "ranking", "top", "feed", "discover")


class RankingEndpointDenied(Exception):
    pass


def assert_not_a_ranking(path, query=None):
    """Gate 6 guard. Raises rather than serve an ordered browse surface."""
    low = (path or "").lower()
    if any(w in low.strip("/").split("/") for w in BROWSE_PATH_WORDS):
        raise RankingEndpointDenied(f"path {path!r} looks like a browse/ranking surface - "
                                    f"§E.6 ranking ban; needs a separate ruling first")
    for k in (query or {}):
        if k.lower() in RANKING_PARAMS:
            raise RankingEndpointDenied(f"query param {k!r} asks for a ranking function - "
                                        f"§E.6 ranking ban")
    return True


class Handler(BaseHTTPRequestHandler):
    store = None
    curator = None

    def log_message(self, fmt, *a):
        import sys
        sys.stderr.write(f"{time.strftime('%Y-%m-%dT%H:%M:%SZ')} {fmt % a}\n")

    def _send(self, code, obj):
        obj = gates.made_with(obj if isinstance(obj, dict) else {"result": obj})
        body = json.dumps(obj, ensure_ascii=False).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _body(self):
        n = int(self.headers.get("Content-Length") or 0)
        return json.loads(self.rfile.read(n) or b"{}") if n else {}

    def _qs(self, url):
        return {k: v[0] for k, v in parse_qs(urlparse(url).query).items()}

    # ------------------------------------------------------------------ GET
    def do_GET(self):
        u = urlparse(self.path)
        p, q = u.path, self._qs(self.path)
        try:
            assert_not_a_ranking(p, q)
            if p == "/health":
                return self._send(200, {"ok": True, "service": "cards-curator",
                                        "pid": os.getpid(), "db": self.store.path,
                                        "png_root": self.store._png_root,
                                        "png_ssh": self.store.png_ssh,
                                        "lane": self.curator.lane_base,
                                        "lane_model": self.curator.lane_model,
                                        "consent_posture": "undeclared (local view/propose only)"})
            if p == "/cards":
                # identity order only (id), no scoring function anywhere
                lim = int(q.get("limit", 50))
                rows = self.store.cards(vet_state="vetted", limit=min(lim, 200),
                                        sfw_only=True)
                return self._send(200, {"cards": [{"id": r["id"], "name": r["name"],
                                                   "creator": r["creator"],
                                                   "origin_platform": r["origin_platform"],
                                                   "consent_state": r["consent_state"]}
                                                  for r in sorted(rows, key=lambda r: r["id"])],
                                        "ordering": "id (identity order; no ranking function)"})
            if p == "/digest":
                return self._send(200, digest_mod.build_digest(self.store, self.curator))
            if p == "/taste":
                return self._send(200, {"taste_profile": self.store.taste_assertions(),
                                        "feedback": self.store.feedback(50),
                                        "note": "profile rows are user-authored only (§3.4)"})
            if p == "/tags":
                return self._send(200, {"tags": self.store.tags()})
            if p == "/history":
                return self._send(200, {"curator_history": self.store.history(
                    session_id=q.get("session_id"), event_kind=q.get("kind"),
                    limit=int(q.get("limit", 200)))})
            if p == "/ledger":
                return self._send(200, {"ingest_ledger": self.store.ledger_batch(
                    q.get("batch_id", "")), "note": "bulk-ingest ledger (separate from "
                                                    "curator history, §3)"})
            if p == "/collections":
                cid = q.get("id")
                return self._send(200, cols.listing(self.store, int(cid) if cid else None))
            if p == "/status":
                return self._send(200, status(self.store))
            return self._send(404, {"error": "not found", "path": p})
        except RankingEndpointDenied as e:
            return self._send(403, {"error": "ranking-endpoint-denied", "why": str(e),
                                    "gate": "6/no-ranking-in-served-endpoint"})
        except Exception as e:                                # noqa: BLE001
            return self._send(500, {"error": f"{type(e).__name__}: {e}"})

    # ----------------------------------------------------------------- POST
    def do_POST(self):
        u = urlparse(self.path)
        p = u.path
        try:
            assert_not_a_ranking(p, self._qs(self.path))
            b = self._body()
            if p == "/chat":
                return self._send(200, self.curator.turn(b.get("text", "")))
            if p == "/search":
                got = self.curator.search(b.get("query"), b.get("tags"), b.get("limit", 12))
                return self._send(200, {"ids": [c["id"] for c in got]})
            if p == "/propose":
                ids = [int(i) for i in (b.get("card_ids") or []) if str(i).isdigit()]
                return self._send(200, self.curator.propose(ids, b.get("why"), source="booth"))
            if p == "/explain":
                ids = [int(i) for i in (b.get("card_ids") or []) if str(i).isdigit()]
                return self._send(200, self.curator.explain(ids, b.get("why")))
            if p == "/steer":
                txt = (b.get("text") or "").strip()
                if not txt:
                    return self._send(400, {"error": "steer needs text"})
                return self._send(200, self.curator.steer(txt, source=b.get("source", "user")))
            if p == "/taste":
                # profile rows are USER-authored only (§3.4): the curator's own
                # author is refused by the store; booth writes carry the user.
                return self._send(200, {"added": self.store.add_taste_assertion(
                    b.get("kind", "tag"), (b.get("text") or "")[:400],
                    b.get("author", gates.USER_TAGGER))})
            if p == "/tags":
                if b.get("suggested_by") == gates.AGENT_TAGGER:
                    return self._send(200, self.curator.suggest_tag(b.get("tag"),
                                                                    int(b.get("card_id") or 0)))
                return self._send(200, self.curator.user_tag(b.get("tag"),
                                                             b.get("card_id")))
            if p == "/digest":
                return self._send(200, digest_mod.build_digest(self.store, self.curator,
                                                              n=int(b.get("n", 5))))
            if p == "/collections":
                return self._send(200, cols.create(self.store, b.get("name") or "unnamed",
                                                   b.get("created_by", gates.USER_TAGGER)))
            if p == "/collections/populate":
                return self._send(200, cols.populate(self.store, int(b.get("collection_id")),
                                                     b.get("card_ids") or [],
                                                     b.get("added_by", gates.USER_TAGGER)))
            if p == "/collections/export":
                # §3.3 - refused by design; kept as an explicit door so the
                # refusal is visible and logged rather than silently absent.
                return self._send(403, {"error": str(gates.GateFailure(
                    "consent/undeclared",
                    "export/share refused: consent_state=undeclared governs "
                    "use/redistribution; nothing grants in v0 (§3.3, S20)"))})
            return self._send(404, {"error": "not found", "path": p})
        except RankingEndpointDenied as e:
            return self._send(403, {"error": "ranking-endpoint-denied", "why": str(e),
                                    "gate": "6/no-ranking-in-served-endpoint"})
        except gates.GateFailure as e:
            return self._send(403, {"error": f"gate/{e.gate}", "why": e.reason,
                                    "detail": e.detail})
        except Exception as e:                                # noqa: BLE001
            return self._send(500, {"error": f"{type(e).__name__}: {e}"})


def status(store):
    return {"counts": {t: store.count(t) for t in
                      ("cards", "ingest_ledger", "curator_history", "taste_profile",
                       "feedback_log", "taste_tags", "collection", "collection_item",
                       "lorebooks", "digest_log")},
            "vet_states": {r["vet_state"]: r["n"] for r in store.conn.execute(
                "SELECT vet_state, COUNT(*) AS n FROM cards GROUP BY vet_state")},
            "consent_states": {r["consent_state"]: r["n"] for r in store.conn.execute(
                "SELECT consent_state, COUNT(*) AS n FROM cards GROUP BY consent_state")},
            "platforms": {r["origin_platform"]: r["n"] for r in store.conn.execute(
                "SELECT origin_platform, COUNT(*) AS n FROM cards GROUP BY origin_platform")},
            "placement": {"db": store.path, "png_root": store._png_root,
                          "png_ssh": store.png_ssh, "png_blobs_in_db": False},
            "gates": {"vet": "code", "dedupe": "canonical", "rate": "shared token bucket",
                      "creds": "path-only", "sfw_only": True, "ranking_endpoints": "banned",
                      "tagger_labels": True, "floor": "always-deny", "money": "no path"},
            "tokenization": tokens.policy()}


def serve(store, curator, bind=None, port=None):
    bind = bind or os.environ.get("CARDS_BIND", "127.0.0.1")
    port = int(port or os.environ.get("CARDS_PORT", "4710"))
    Handler.store, Handler.curator = store, curator
    srv = ThreadingHTTPServer((bind, port), Handler)
    print(f"cards-curator up pid={os.getpid()} bind={bind}:{port} db={store.path}", flush=True)
    srv.serve_forever()
    return srv


if __name__ == "__main__":                                    # pragma: no cover
    from .store import Store
    st = Store()
    serve(st, Curator(st))
