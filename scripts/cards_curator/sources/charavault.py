"""CharaVault adapter (spec §2, sanctioned path per owner Starkka15, thread t/14).

  * GET /api/cards*, /api/lorebooks*, /cards/* with ?token=<App Password token>
  * token from POST /api/auth/login (email + App Password) - per PROCESS RUN,
    never persisted (gate 4, creds.CharaVaultSession)
  * etiquette ~1 call/4s - enforced by the shared rate gate, not by politeness
  * UA is the honest literal from net.py; never a default-curl UA
  * nsfw=false is passed explicitly: v0 draws the SFW slice only (gate 5)

Host note (verified live 2026-12-02 from BRIX): the API answers on
charavault.net; charavault.com does not resolve from this network. Both are
tried in order and the working origin is remembered per process run.
"""
from .. import net
from . import candidate

ORIGINS = ("https://charavault.net", "https://charavault.com")


class CharaVault:
    def __init__(self, session, origin=None, page_size=25):
        """session: a creds.CharaVaultSession (token per process run)."""
        self.s = session
        self.origin = (origin or ORIGINS[0]).rstrip("/")
        self.page_size = page_size

    # ---------------------------------------------------------------- helpers
    def _get(self, path, params, timeout=45):
        """GET with token, one re-login on 401 (max 1 per run, with backoff)."""
        for attempt in (0, 1):
            tok = self.s.token()
            try:
                status, data, _ = net.http_get(f"{self.origin}{path}",
                                               dict(params, token=tok), timeout=timeout)
                return status, data
            except net.HttpError as e:
                if e.status == 401 and attempt == 0:
                    self.s.on_unauthorized()          # gate 4: one re-login, backoff
                    continue
                raise
        raise net.HttpError(401, "token rejected twice", path)

    # ------------------------------------------------------------------- API
    def total(self, nsfw=False):
        st, d = self._get("/api/cards", {"limit": 1, "nsfw": "false" if not nsfw else "true"})
        if st != 200 or not isinstance(d, dict) or "total" not in d:
            raise net.HttpError(st, "cards total malformed", "/api/cards")
        return int(d["total"])

    def page(self, offset=0, limit=None, nsfw=False, tags=None, sort=None):
        """One catalog page. Gate 5: nsfw=false unless explicitly overridden by
        a caller that has an opt-in ruling (v0 has none)."""
        p = {"limit": int(limit or self.page_size), "offset": int(offset),
             "nsfw": "false" if not nsfw else "true"}
        if tags:
            p["tags"] = tags
        if sort:
            p["sort"] = sort
        st, d = self._get("/api/cards", p)
        if st != 200 or not isinstance(d, dict) or "results" not in d:
            raise net.HttpError(st, "cards page malformed", "/api/cards")
        return d["results"], int(d.get("total") or 0)

    def download(self, row):
        """Fetch the card PNG: GET /cards/<folder>/<file>?token=... ."""
        url = f"{self.origin}/cards/{row['folder']}/{row['file']}"
        st, body, _ = net.http_get_bytes(url, token=self.s.token(), timeout=120)
        if st != 200 or not body:
            raise net.HttpError(st, "png download failed", url)
        return body

    def candidates(self, rows):
        """Decode the FULL payload from the PNG (the list rows only carry
        *_preview fields, so the PNG is the canonical source for both
        platforms - which is exactly why the canonical hash is computed
        identically from the decoded payload)."""
        out = []
        for r in rows:
            png = self.download(r)
            uri = f"{self.origin}/cards/{r.get('folder', 'cards')}/{r.get('file')}"
            out.append(candidate(platform="charavault", uri=uri, ref=r.get("file"),
                                 png=png, row=r,
                                 checkpoint=f"cv:{r.get('folder','cards')}:{r.get('file')}",
                                 nsfw=bool(r.get("nsfw")),
                                 nsfw_reasons=r.get("nsfw_reasons") or [],
                                 creator=r.get("creator"), name=r.get("name"),
                                 provider_token_count=r.get("token_count"),
                                 revision=r.get("revision"),
                                 recommended_tier=r.get("recommended_tier"),
                                 card_style=r.get("card_style"),
                                 content_hash_vendor=r.get("content_hash")))
        return out

    def lorebooks_page(self, offset=0, limit=25):
        """Schema-ready only: lorebooks ingest is v0.1 (spec §1). Present so the
        table has a real feeder when the ruling lands."""
        st, d = self._get("/api/lorebooks", {"limit": int(limit), "offset": int(offset)})
        if st != 200 or not isinstance(d, dict):
            raise net.HttpError(st, "lorebooks malformed", "/api/lorebooks")
        return d.get("results") or [], int(d.get("total") or 0)
