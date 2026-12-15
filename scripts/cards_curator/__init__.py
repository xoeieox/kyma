"""cards_curator - Cards-Curator Lane v0 (spec /room/planning/specs/cards-curator-lane-v0.md rev-3).

Second domain on the DJ sidecar organ (spec §0, Erah GO 2026-12-01 16:46 PST):
dual-source ingest (Chub keyless + CharaVault tokened) into the placed store,
the nine code gates, the curator agent loop, the "5 cards for today" digest,
steering-only taste profile, and local-only collections.

Layout (all stdlib-only, same discipline as /data/agents/dj/sidecar.py):

  canon.py       canonicalization + the two hash keys (canonical / image / vendor)
  pngtext.py     PNG tEXt (chara / ccv3) decode - card payload from the wire
  gates.py       the nine gates, ALL in code, never model judgment (spec §4)
  ratelimit.py   gate 3: shared cross-process token bucket (file lock)
  creds.py       gate 4: CV_CREDS_PATH path-only credentials, token per process run
  net.py         honest-UA HTTP with the rate gate + 429/Retry-After backoff
  store.py       the placed store: SQLite metadata (BRIX) + content-addressed PNGs (GW)
  sources/       charavault.py (tokened), chub.py (keyless) - same canonical path
  ingest.py      batched ingest: ledger checkpoint + resume, dedupe merge
  curator.py     the agent loop: chat -> search -> propose -> explain -> steer -> history
  digest.py      "5 cards for today" (agent-side presentation, made_with footer)
  collections.py create/populate/list; shared-beyond-local blocked by §3.3 posture
  sidecar.py     loopback booth for the one seat (gate 6 guard lives here)
  cli.py         the entry points (ingest / smoke / loop / digest / collections / status)

Placement (spec §3): metadata DB = BRIX /data/agents/cards/cards.db (no PNG BLOBs);
PNG bytes = GW /data/curator/png/<first2>/<image_hash>.png. Never /, never /srv/fast.
"""
