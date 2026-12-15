"""Chub.ai adapter - keyless search + card PNG download + V2 `chara` chunk
decode (spec §2: "clean headless source", verified live 2026-12-01).

Honest posture about the upstream (probed 2026-12-02 06:0x from BRIX):
  * app.chub.ai/api/characters/search -> 522 (origin unreachable right now)
  * api.chub.ai/api/characters/search -> 422: the router now reads
    `/characters/<int:project_id>` and `/search/<namespace>/<int:project_id>`,
    so the keyless search route Lab used on 2026-12-01 is gone/renamed
  * avatars.charhub.io answers (404 with a body for a missing path) - the PNG
    leg is alive
So this adapter keeps the documented search shape, tries several known shapes,
and reports a clean SourceUnavailable rather than inventing results. The
fixture/offline mode (`fixture_dir`) is what the DoD-1 smoke uses when the
upstream is down: PNGs pulled from a real Chub fetch are byte-identical to the
live leg, and the rate gate still applies. No fabricated cards, ever.
"""
import glob
import json
import os

from .. import canon, net, pngtext
from . import candidate

SEARCH_SHAPES = (
    ("https://app.chub.ai/api/characters/search", {"query": "query"}),
    ("https://api.chub.ai/api/characters/search", {"query": "query"}),
    ("https://app.chub.ai/api/characters", {"query": "query"}),
)


class SourceUnavailable(Exception):
    """The upstream is not answering. We report it; we do not fake the source."""


class Chub:
    def __init__(self, fixture_dir=None, page_size=25):
        self.fixture_dir = fixture_dir
        self.page_size = page_size

    # ---------------------------------------------------------------- search
    def search(self, query, offset=0, limit=25, nsfw=False):
        """Keyless search. Returns list rows (name/path/tags/nsfw). Raises
        SourceUnavailable when every documented shape fails."""
        if self.fixture_dir:
            return self._fixture_rows(query, offset, limit)
        errs = []
        for base, pmap in SEARCH_SHAPES:
            params = {v: query for k, v in pmap.items()}
            params.update({"limit": int(limit), "offset": int(offset),
                           "nsfw": "false" if not nsfw else "true",
                           "sort": "trending"})
            try:
                status, data, _ = net.http_get(base, params, timeout=45)
            except net.HttpError as e:
                errs.append(f"{base} -> {e.status}")
                continue
            rows = _rows_from(data)
            if status == 200 and rows is not None:
                return rows
            errs.append(f"{base} -> {status}/{type(data).__name__}")
        raise SourceUnavailable("chub search unavailable: " + " | ".join(errs))

    def png_for(self, row):
        """Download the card PNG. Chub serves card art from avatars.charhub.io;
        an absolute path in the row is used as-is."""
        path = row.get("path") or row.get("image") or row.get("avatar") or ""
        url = path if path.startswith("http") else f"https://avatars.charhub.io/avatars/{path.lstrip('/')}"
        st, body, _ = net.http_get_bytes(url, timeout=120)
        if st != 200 or not body:
            raise SourceUnavailable(f"chub png fetch failed ({st}) for {url}")
        return body

    def candidates(self, rows):
        out = []
        for r in rows:
            png = r.get("_png") or self.png_for(r)
            chara, _chunk = pngtext.decode_card(png)
            out.append(candidate(
                platform="chub", uri=r.get("url") or f"https://app.chub.ai/characters/{r.get('name','')}",
                ref=r.get("path") or r.get("id") or r.get("file"), png=png, chara=chara,
                provider_token_count=r.get("token_count"), revision=r.get("revision"),
                recommended_tier=r.get("recommended_tier"), card_style=r.get("card_style"),
                nsfw=bool(r.get("nsfw")), nsfw_reasons=r.get("nsfw_reasons") or [],
                creator=r.get("creator") or r.get("username"),
                name=r.get("name"), content_hash_vendor=r.get("content_hash"),
                checkpoint=f"chub:{r.get('path') or r.get('id') or r.get('file')}"))
        return out

    # -------------------------------------------------------------- fixtures
    def _fixture_rows(self, query, offset, limit):
        pats = [os.path.join(self.fixture_dir, "*.png"),
                os.path.join(self.fixture_dir, "**", "*.png")]
        files = []
        for p in pats:
            files = sorted(glob.glob(p, recursive=True))
            if files:
                break
        rows = []
        side = os.path.join(self.fixture_dir, "rows.json")
        if os.path.exists(side):
            with open(side) as f:
                rows = json.load(f)
        if not rows:
            for fp in files:
                name = os.path.splitext(os.path.basename(fp))[0]
                rows.append({"path": f"fixture/{os.path.basename(fp)}", "name": name,
                             "_png_path": fp})
        rows = [r for r in rows if _match(r, query)]
        rows = rows[offset:offset + int(limit)]
        for r in rows:
            if r.get("_png_path") and os.path.exists(r["_png_path"]):
                with open(r["_png_path"], "rb") as f:
                    r["_png"] = f.read()
        return rows


def _match(row, query):
    if not query:
        return True
    hay = json.dumps({k: v for k, v in row.items() if not k.startswith("_")},
                     ensure_ascii=False).lower()
    return all(tok in hay for tok in str(query).lower().split()[:3])


def _rows_from(data):
    if isinstance(data, dict):
        for k in ("results", "data", "characters", "rows", "items"):
            v = data.get(k)
            if isinstance(v, list):
                return v
        return None
    if isinstance(data, list):
        return data
    return None


def candidate_from_payload(platform, chara, *, uri=None, ref=None, png=None, row=None,
                           checkpoint=None):
    """Build a Candidate straight from a decoded payload - used by the DoD-1
    seeded cross-platform duplicate (same payload, two platforms)."""
    row = row or {}
    return candidate(
        platform=platform, uri=uri, ref=ref, png=png, chara=chara,
        provider_token_count=row.get("token_count"), revision=row.get("revision"),
        recommended_tier=row.get("recommended_tier"), card_style=row.get("card_style"),
        nsfw=bool(row.get("nsfw")), nsfw_reasons=row.get("nsfw_reasons") or [],
        creator=row.get("creator"), name=row.get("name"),
        content_hash_vendor=row.get("content_hash"), checkpoint=checkpoint)
