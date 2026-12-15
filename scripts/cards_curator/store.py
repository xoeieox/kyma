"""The placed store (spec §3).

Two physical homes, one logical store:

  metadata  SQLite on BRIX  /data/agents/cards/cards.db
          metadata + hashes ONLY - no PNG BLOBs, ever (BRIX /data has ~27G free).
  pngs    content-addressed on GW  /data/curator/png/<first2>/<image_hash>.png
          (1.2T mount; never /, never BLOB, never /srv/fast).

Env overrides for the paths (CARDS_DB_PATH / CARDS_PNG_ROOT / CARDS_PNG_SSH)
exist so tests and the acceptance-test fixture copy can run against a temp
store; the defaults are the spec's placement. When CARDS_PNG_SSH is set
(user@host) the PNG leg goes over ssh to GW; otherwise the root is a local path.

Tables:
  cards            the §3 row, verbatim field list
  ingest_ledger    batch id, per-card result, checkpoint token - bulk ingest
                   writes HERE, never into curator history (§3)
  curator_history  curator actions only (§3; §5 "history complete")
  taste_profile    user-authored assertions only (§3.4) - the curator may NOT write it
  feedback_log     explicit feedback rows; the curator MAY append these (§3.4)
  taste_tags       tags that name their tagger (gate 7 / S4)
  collection, collection_item   local-only collections (§3.3 posture)
  lorebooks        schema defined; ingest is v0.1
  digest_log       "5 cards for today" bookkeeping (cross-day repeat suppression)
  meta             checkpoint bookkeeping
"""
import hashlib
import json
import os
import shlex
import sqlite3
import subprocess
import threading
from datetime import datetime, timezone

from . import gates

DB_PATH_DEFAULT = "/data/agents/cards/cards.db"
PNG_ROOT_DEFAULT = "/data/curator/png"

_SCHEMA = """
CREATE TABLE IF NOT EXISTS cards(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  canonical_key TEXT,
  name TEXT, creator TEXT,
  chara_json TEXT,
  token_count INTEGER, revision INTEGER,
  recommended_tier INTEGER,            -- advisory label only; never a gate input
  card_style TEXT,
  nsfw_flag INTEGER DEFAULT 0,
  nsfw_reasons TEXT,                   -- display / vet-advisory data, never a grant
  vet_state TEXT DEFAULT 'pending',    -- pending | vetted | quarantined
  vet_reasons TEXT,
  consent_state TEXT DEFAULT 'undeclared',   -- §3.3: undeclared forever in v0
  origin_platform TEXT, origin_uri TEXT,
  origin_aliases TEXT DEFAULT '[]',
  ingested_at TEXT, ingest_source TEXT,
  image_hash TEXT, image_path TEXT,
  content_hash_vendor TEXT,
  content_hash_canonical TEXT UNIQUE
);
CREATE INDEX IF NOT EXISTS cards_vet ON cards(vet_state);
CREATE INDEX IF NOT EXISTS cards_platform ON cards(origin_platform);
CREATE INDEX IF NOT EXISTS cards_ingested ON cards(ingested_at);

CREATE TABLE IF NOT EXISTS ingest_ledger(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  batch_id TEXT, source TEXT, query TEXT,
  origin_ref TEXT,                     -- platform-native id/file for the row
  result TEXT,                         -- ingested | duplicate | quarantined | refused | error | skipped
  reason TEXT, card_id INTEGER,
  checkpoint_token TEXT,               -- resume token (offset/cursor) for this item
  ts TEXT
);
CREATE INDEX IF NOT EXISTS ledger_batch ON ingest_ledger(batch_id, checkpoint_token);

CREATE TABLE IF NOT EXISTS curator_history(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts TEXT, session_id TEXT, event_kind TEXT,
  card_id INTEGER, payload_json TEXT,
  lane TEXT, wall_clock_s REAL, tool_rounds INTEGER,
  made_with TEXT
);
CREATE INDEX IF NOT EXISTS hist_kind ON curator_history(event_kind);

CREATE TABLE IF NOT EXISTS taste_profile(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  kind TEXT,                           -- tag | keyword | mood
  text TEXT, author TEXT, created_ts TEXT
);
CREATE TABLE IF NOT EXISTS feedback_log(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ts TEXT, kind TEXT, text TEXT, context_json TEXT
);
CREATE TABLE IF NOT EXISTS taste_tags(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  tag TEXT, tagger TEXT, suggested_by TEXT, card_id INTEGER, ts TEXT
);

CREATE TABLE IF NOT EXISTS collection(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT UNIQUE, created_ts TEXT, created_by TEXT,
  share_state TEXT DEFAULT 'local-only'
);
CREATE TABLE IF NOT EXISTS collection_item(
  collection_id INTEGER, card_id INTEGER, added_ts TEXT, added_by TEXT,
  PRIMARY KEY(collection_id, card_id)
);

CREATE TABLE IF NOT EXISTS lorebooks(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT, creator TEXT, origin_platform TEXT, origin_uri TEXT,
  entry_count INTEGER, topics TEXT, keywords TEXT, chub_id TEXT,
  ingested_at TEXT                     -- schema ready; ingest is v0.1 (spec §1)
);

CREATE TABLE IF NOT EXISTS digest_log(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  day TEXT, card_ids TEXT, pool_size INTEGER, made_with TEXT, created_ts TEXT
);

CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT);
"""

_LOCK = threading.Lock()

EVENT_KINDS = ("chat", "search", "propose", "explain", "steer", "digest",
               "collection_create", "collection_populate", "collection_list",
               "feedback", "lane_probe")


def now_iso():
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def today():
    return datetime.now(timezone.utc).strftime("%Y-%m-%d")


def db_path(env=None):
    env = os.environ if env is None else env
    return env.get("CARDS_DB_PATH") or DB_PATH_DEFAULT


def png_root(env=None):
    env = os.environ if env is None else env
    return env.get("CARDS_PNG_ROOT") or PNG_ROOT_DEFAULT


class Store:
    """SQLite metadata (BRIX) + content-addressed PNGs (GW). No PNG BLOBs
    anywhere: bytes go to the png root, the DB keeps only hash + relative path."""

    def __init__(self, path=None, png_root_path=None, env=None, png_ssh=None):
        env = os.environ if env is None else env
        self.path = path or db_path(env)
        self._png_root = png_root_path or png_root(env)
        self.png_ssh = png_ssh if png_ssh is not None else (env.get("CARDS_PNG_SSH") or None)
        d = os.path.dirname(os.path.abspath(self.path))
        os.makedirs(d, exist_ok=True)
        self._local = threading.local()
        self._all_conns = []
        c = self._db()
        c.executescript(_SCHEMA)
        c.commit()

    def _db(self):
        """Thread-local connection: the booth is a ThreadingHTTPServer and
        SQLite refuses to share a connection across threads."""
        c = getattr(self._local, "conn", None)
        if c is None:
            c = sqlite3.connect(self.path, timeout=30)
            c.row_factory = sqlite3.Row
            c.execute("PRAGMA journal_mode=WAL")
            c.execute("PRAGMA busy_timeout=30000")
            self._local.conn = c
            self._all_conns.append(c)
        return c

    @property
    def conn(self):
        return self._db()

    def close(self):
        for c in list(self._all_conns):
            try:
                c.close()
            except Exception:
                pass
        self._all_conns = []

    # ------------------------------------------------------------------ meta
    def get_meta(self, k):
        r = self.conn.execute("SELECT value FROM meta WHERE key=?", (k,)).fetchone()
        return r["value"] if r else None

    def set_meta(self, k, v):
        with _LOCK:
            self.conn.execute("INSERT INTO meta(key,value) VALUES(?,?) "
                              "ON CONFLICT(key) DO UPDATE SET value=excluded.value", (k, v))
            self.conn.commit()

    # --------------------------------------------------------------- png leg
    def png_relpath(self, image_hash):
        return f"{image_hash[:2]}/{image_hash}.png"

    def put_png(self, image_hash, png_bytes):
        """Content-addressed write on GW (never /, never /srv/fast, never BLOB).
        Idempotent: same hash => same file, no rewrite."""
        if not png_bytes or png_bytes[:8] != b"\x89PNG\r\n\x1a\n":
            raise ValueError("put_png refuses non-PNG bytes")
        expect = hashlib.sha256(png_bytes).hexdigest()
        if expect != image_hash:
            raise ValueError(f"png bytes do not match image_hash "
                             f"(expected {image_hash[:12]}…, got {expect[:12]}…)")
        rel = self.png_relpath(image_hash)
        full = f"{self._png_root.rstrip('/')}/{rel}"
        if self.png_ssh:
            # base64 through ssh: no shell quoting hazards for binary payloads
            import base64
            b64 = base64.b64encode(png_bytes).decode()
            cmd = (f"mkdir -p {shlex.quote(self._png_root.rstrip('/') + '/' + image_hash[:2])}"
                   f" && printf %s {shlex.quote(b64)} | base64 -d > {shlex.quote(full)}.part"
                   f" && mv -f {shlex.quote(full)}.part {shlex.quote(full)}")
            r = subprocess.run(["ssh", "-o", "BatchMode=yes", self.png_ssh, cmd],
                               capture_output=True, timeout=120)
            if r.returncode != 0:
                raise RuntimeError(f"png write over ssh failed: "
                                   f"{r.stderr.decode('utf-8','replace')[:200]}")
        else:
            full_local = full
            if os.path.exists(full_local):
                return rel
            os.makedirs(os.path.dirname(full_local), exist_ok=True)
            tmp = full_local + f".tmp.{os.getpid()}"
            with open(tmp, "wb") as f:
                f.write(png_bytes)
                f.flush()
                os.fsync(f.fileno())
            os.replace(tmp, full_local)
        return rel

    def has_png(self, image_hash):
        rel = self.png_relpath(image_hash)
        full = f"{self._png_root.rstrip('/')}/{rel}"
        if self.png_ssh:
            r = subprocess.run(["ssh", "-o", "BatchMode=yes", self.png_ssh,
                                f"test -f {shlex.quote(full)}"], capture_output=True, timeout=60)
            return r.returncode == 0
        return os.path.exists(full)

    # ----------------------------------------------------------------- cards
    def get_card(self, card_id):
        r = self.conn.execute("SELECT * FROM cards WHERE id=?", (card_id,)).fetchone()
        return dict(r) if r else None

    def cards(self, vet_state=None, limit=200, sfw_only=False):
        q, a = "SELECT * FROM cards", []
        wh = []
        if vet_state:
            wh.append("vet_state=?")
            a.append(vet_state)
        if sfw_only:
            wh.append("nsfw_flag=0")     # gate 5: v0 presents the SFW slice only
        if wh:
            q += " WHERE " + " AND ".join(wh)
        q += " ORDER BY id LIMIT ?"
        a.append(int(limit))
        return [dict(r) for r in self.conn.execute(q, a)]

    def count(self, table="cards"):
        if table not in ("cards", "ingest_ledger", "curator_history", "taste_profile",
                        "feedback_log", "taste_tags", "collection", "collection_item",
                        "lorebooks", "digest_log"):
            raise ValueError(f"unknown table {table}")
        return self.conn.execute(f"SELECT COUNT(*) AS n FROM {table}").fetchone()["n"]

    def upsert_card(self, *, canonical, chara, image_hash=None, image_path=None,
                    origin_platform, origin_uri=None, origin_ref=None,
                    name=None, creator=None, token_count=None, revision=None,
                    recommended_tier=None, card_style=None, nsfw_flag=False,
                    nsfw_reasons=None, content_hash_vendor=None, ingest_source=None,
                    vet_state="pending", vet_reasons=None):
        """Gate 2 (dedupe) + §3 merge rule, in code:

          * match on content_hash_canonical equality (exact);
          * on match keep the EARLIEST row; the later platform lands as an
            origin_alias on the winner;
          * CharaVault's nsfw signals (nsfw_flag/nsfw_reasons/recommended_tier)
            PROPAGATE to the winner - strictest-signal-wins, so a Chub-side
            copy of an NSFW card cannot launder into SFW.

        Returns (card_id, "ingested"|"duplicate").
        """
        ch = canonical
        with _LOCK:
            row = self.conn.execute("SELECT * FROM cards WHERE content_hash_canonical=?",
                                    (ch,)).fetchone()
            if row:
                aliases = json.loads(row["origin_aliases"] or "[]")
                alias = {"platform": origin_platform, "uri": origin_uri, "ref": origin_ref}
                if alias not in aliases and not any(
                        a.get("platform") == origin_platform and a.get("ref") == origin_ref
                        for a in aliases):
                    aliases.append(alias)
                upd = {"origin_aliases": json.dumps(aliases)}
                if origin_platform == "charavault":      # strictest-signal-wins
                    if bool(nsfw_flag) and not row["nsfw_flag"]:
                        upd["nsfw_flag"] = 1
                    if nsfw_reasons:
                        have = json.loads(row["nsfw_reasons"] or "[]")
                        merged = have + [r for r in nsfw_reasons if r not in have]
                        upd["nsfw_reasons"] = json.dumps(merged)
                    if recommended_tier is not None and (
                            row["recommended_tier"] is None or
                            int(recommended_tier) > int(row["recommended_tier"])):
                        upd["recommended_tier"] = int(recommended_tier)
                if not row["token_count"] and token_count:
                    upd["token_count"] = int(token_count)
                if not row["image_hash"] and image_hash:
                    upd["image_hash"], upd["image_path"] = image_hash, image_path
                if upd:
                    sets = ", ".join(f"{k}=?" for k in upd)
                    self.conn.execute(f"UPDATE cards SET {sets} WHERE id=?",
                                      (*upd.values(), row["id"]))
                self.conn.commit()
                return row["id"], "duplicate"

            cur = self.conn.execute(
                """INSERT INTO cards(canonical_key,name,creator,chara_json,token_count,
                   revision,recommended_tier,card_style,nsfw_flag,nsfw_reasons,vet_state,
                   vet_reasons,consent_state,origin_platform,origin_uri,origin_aliases,
                   ingested_at,ingest_source,image_hash,image_path,content_hash_vendor,
                   content_hash_canonical)
                   VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)""",
                (f"sha256:{ch[:16]}", name, creator, json.dumps(chara, ensure_ascii=False),
                 int(token_count) if token_count is not None else None,
                 int(revision) if revision is not None else None,
                 int(recommended_tier) if recommended_tier is not None else None,
                 card_style, 1 if nsfw_flag else 0, json.dumps(nsfw_reasons or []),
                 vet_state, json.dumps(vet_reasons or []), "undeclared",
                 origin_platform, origin_uri,
                 json.dumps([{"platform": origin_platform, "uri": origin_uri,
                              "ref": origin_ref}]),
                 now_iso(), ingest_source, image_hash, image_path,
                 content_hash_vendor, ch))
            self.conn.commit()
            return cur.lastrowid, "ingested"

    def set_vet_state(self, card_id, vet_state, reasons=None):
        if vet_state not in ("pending", "vetted", "quarantined"):
            raise ValueError(f"bad vet_state {vet_state}")
        with _LOCK:
            self.conn.execute("UPDATE cards SET vet_state=?, vet_reasons=? WHERE id=?",
                              (vet_state, json.dumps(reasons or []), card_id))
            self.conn.commit()

    def propagate_nsfw_signals(self, content_hash_canonical, *, nsfw_flag, nsfw_reasons,
                               recommended_tier, alias=None):
        """Gate 2's anti-laundering leg for rows the SFW posture will not store.

        A CharaVault row flagged NSFW is never v0-ingested (gate 5), but if its
        canonical payload already sits in the store as a Chub-side copy, its
        signals must still reach that winner - otherwise an NSFW card laundered
        into the SFW slice through the mirror stays surfaced. The proven twin is
        also recorded as an origin_alias (§3 merge rule: the later platform lands
        as an alias on the winner). Creates nothing; returns the winner id or None.
        """
        row = self.conn.execute("SELECT * FROM cards WHERE content_hash_canonical=?",
                                (content_hash_canonical,)).fetchone()
        if not row:
            return None
        upd = {}
        if nsfw_flag and not row["nsfw_flag"]:
            upd["nsfw_flag"] = 1
        if nsfw_reasons:
            have = json.loads(row["nsfw_reasons"] or "[]")
            merged = have + [r for r in nsfw_reasons if r not in have]
            upd["nsfw_reasons"] = json.dumps(merged)
        if recommended_tier is not None and (row["recommended_tier"] is None or
                                             int(recommended_tier) > int(row["recommended_tier"])):
            upd["recommended_tier"] = int(recommended_tier)
        if alias and alias.get("platform"):
            aliases = json.loads(row["origin_aliases"] or "[]")
            if not any(a.get("platform") == alias["platform"] and a.get("ref") == alias.get("ref")
                       for a in aliases):
                aliases.append(alias)
                upd["origin_aliases"] = json.dumps(aliases)
        if upd:
            with _LOCK:
                sets = ", ".join(f"{k}=?" for k in upd)
                self.conn.execute(f"UPDATE cards SET {sets} WHERE id=?",
                                  (*upd.values(), row["id"]))
                self.conn.commit()
        return row["id"]

    # ---------------------------------------------------------- ingest ledger
    def ledger_add(self, batch_id, source, query, origin_ref, result, reason=None,
                   card_id=None, checkpoint_token=None):
        with _LOCK:
            self.conn.execute(
                "INSERT INTO ingest_ledger(batch_id,source,query,origin_ref,result,reason,"
                "card_id,checkpoint_token,ts) VALUES(?,?,?,?,?,?,?,?,?)",
                (batch_id, source, query, origin_ref, result, reason, card_id,
                 checkpoint_token, now_iso()))
            self.conn.commit()

    def ledger_batch(self, batch_id):
        return [dict(r) for r in self.conn.execute(
            "SELECT * FROM ingest_ledger WHERE batch_id=? ORDER BY id", (batch_id,))]

    def ledger_done_tokens(self, batch_id):
        """Checkpoint/resume: the set of checkpoint tokens already processed in
        this batch. Resume never restarts-and-refetches (spec §4.3)."""
        return {r["checkpoint_token"] for r in self.conn.execute(
            "SELECT checkpoint_token FROM ingest_ledger WHERE batch_id=? AND "
            "checkpoint_token IS NOT NULL", (batch_id,))}

    def ledger_last_token(self, batch_id):
        r = self.conn.execute("SELECT checkpoint_token FROM ingest_ledger WHERE batch_id=? "
                              "AND checkpoint_token IS NOT NULL ORDER BY id DESC LIMIT 1",
                              (batch_id,)).fetchone()
        return r["checkpoint_token"] if r else None

    # -------------------------------------------------------- curator history
    def history_add(self, session_id, event_kind, card_id=None, payload=None, lane=None,
                    wall_clock_s=None, tool_rounds=None):
        """Curator actions ONLY. Bulk ingest never writes here (§3): that is
        what ingest_ledger is for. Every row carries the made_with footer
        (gate 7 - never optional)."""
        with _LOCK:
            self.conn.execute(
                "INSERT INTO curator_history(ts,session_id,event_kind,card_id,payload_json,"
                "lane,wall_clock_s,tool_rounds,made_with) VALUES(?,?,?,?,?,?,?,?,?)",
                (now_iso(), session_id, event_kind, card_id,
                 json.dumps(payload, ensure_ascii=False) if payload is not None else None,
                 lane, wall_clock_s, tool_rounds, gates.MADE_WITH_FOOTER))
            self.conn.commit()

    def history(self, session_id=None, event_kind=None, limit=500):
        q, a = "SELECT * FROM curator_history", []
        wh = []
        if session_id:
            wh.append("session_id=?")
            a.append(session_id)
        if event_kind:
            wh.append("event_kind=?")
            a.append(event_kind)
        if wh:
            q += " WHERE " + " AND ".join(wh)
        q += " ORDER BY id LIMIT ?"
        a.append(int(limit))
        return [dict(r) for r in self.conn.execute(q, a)]

    # ------------------------------------------------- taste profile (§3.4)
    def add_taste_assertion(self, kind, text, author):
        """USER-authored assertions only. The curator must never call this with
        its own author - it may only append feedback rows (add_feedback)."""
        if author == gates.AGENT_TAGGER:
            raise gates.GateFailure("taste-profile/author",
                                    "the curator may never write the taste profile; "
                                    "only the user authors assertions (§3.4)")
        with _LOCK:
            cur = self.conn.execute(
                "INSERT INTO taste_profile(kind,text,author,created_ts) VALUES(?,?,?,?)",
                (kind, text, author, now_iso()))
            self.conn.commit()
            return cur.lastrowid

    def taste_assertions(self):
        return [dict(r) for r in self.conn.execute("SELECT * FROM taste_profile ORDER BY id")]

    def add_feedback(self, kind, text, context=None, author=None):
        """Feedback rows: the curator MAY append these, and the user can inspect
        and edit them (§3.4)."""
        with _LOCK:
            cur = self.conn.execute(
                "INSERT INTO feedback_log(ts,kind,text,context_json) VALUES(?,?,?,?)",
                (now_iso(), kind, text, json.dumps(context, ensure_ascii=False) if context else None))
            self.conn.commit()
            return cur.lastrowid

    def feedback(self, limit=100):
        return [dict(r) for r in self.conn.execute(
            "SELECT * FROM feedback_log ORDER BY id DESC LIMIT ?", (int(limit),))]

    def add_tag(self, tag, tagger, suggested_by=None, card_id=None):
        """Gate 7: tags name their tagger (S4)."""
        e = gates.tag_entry(tag, tagger, suggested_by)
        with _LOCK:
            cur = self.conn.execute(
                "INSERT INTO taste_tags(tag,tagger,suggested_by,card_id,ts) VALUES(?,?,?,?,?)",
                (e["tag"], e["tagger"], e["suggested_by"], card_id, now_iso()))
            self.conn.commit()
            return cur.lastrowid

    def tags(self, card_id=None):
        q, a = "SELECT * FROM taste_tags", []
        if card_id is not None:
            q += " WHERE card_id=?"
            a.append(int(card_id))
        return [dict(r) for r in self.conn.execute(q + " ORDER BY id", a)]

    # ------------------------------------------------------ collections (§3.3)
    def create_collection(self, name, created_by):
        with _LOCK:
            try:
                cur = self.conn.execute(
                    "INSERT INTO collection(name,created_ts,created_by,share_state) "
                    "VALUES(?,?,?,'local-only')", (name, now_iso(), created_by))
            except sqlite3.IntegrityError:
                raise ValueError(f"collection {name!r} already exists")
            self.conn.commit()
            return cur.lastrowid

    def add_to_collection(self, collection_id, card_id, added_by):
        card = self.get_card(card_id)
        if card is None:
            raise KeyError(f"card {card_id} does not exist - refusing to invent membership")
        if card["vet_state"] != "vetted":
            raise gates.GateFailure("vet", f"card {card_id} is {card['vet_state']}, not vetted - "
                                           f"quarantined/pending cards never enter a collection")
        with _LOCK:
            self.conn.execute("INSERT OR IGNORE INTO collection_item"
                              "(collection_id,card_id,added_ts,added_by) VALUES(?,?,?,?)",
                              (collection_id, card_id, now_iso(), added_by))
            self.conn.commit()

    def list_collection(self, collection_id):
        c = self.conn.execute("SELECT * FROM collection WHERE id=?", (collection_id,)).fetchone()
        if not c:
            return None
        items = [dict(r) for r in self.conn.execute(
            "SELECT ci.card_id, ci.added_ts, ci.added_by, c.name, c.origin_platform, c.vet_state "
            "FROM collection_item ci JOIN cards c ON c.id=ci.card_id "
            "WHERE ci.collection_id=? ORDER BY ci.card_id", (collection_id,))]
        d = dict(c)
        d["items"] = items
        return d

    def collections(self):
        return [dict(r) for r in self.conn.execute("SELECT * FROM collection ORDER BY id")]

    # ------------------------------------------------------------ digest log
    def digest_today_ids(self):
        r = self.conn.execute("SELECT card_ids FROM digest_log WHERE day=? ORDER BY id DESC LIMIT 1",
                              (today(),)).fetchone()
        return json.loads(r["card_ids"]) if r else []

    def digest_recent_ids(self, days=7):
        rows = self.conn.execute(
            "SELECT card_ids FROM digest_log ORDER BY id DESC LIMIT ?", (int(days),))
        out = []
        for r in rows:
            out += json.loads(r["card_ids"])
        return out

    def digest_add(self, card_ids, pool_size):
        with _LOCK:
            cur = self.conn.execute(
                "INSERT INTO digest_log(day,card_ids,pool_size,made_with,created_ts) "
                "VALUES(?,?,?,?,?)",
                (today(), json.dumps(card_ids), int(pool_size), gates.MADE_WITH_FOOTER, now_iso()))
            self.conn.commit()
            return cur.lastrowid
