"""Gate 4: credentials (spec §4.4).

Email + App Password live ONLY in the creds file (home: BRIX
/data/agents/dj/cv_creds.json, 0600, already there from the 2026-12-01 probes).
The builder/tester receives the PATH through env CV_CREDS_PATH - never the
values. Nothing here prints, logs, or persists a secret:

  * the token is derived per PROCESS RUN ("session" = one process run);
  * on 401 we re-login ONCE per run, with backoff - no login storms;
  * the token is never written to disk, never put in a ledger row, never
    included in an error message.

The URL shape follows the sanctioned path the CharaVault owner published
(thread t/14): POST /api/auth/login (email + App Password), then ?token=<t> on
GET /api/cards*, /api/lorebooks*, /cards/*. botbooru is NOT agent-open
(robots disallows /api/) and is never contacted by this lane.
"""
import json
import os
import time

DEFAULT_CREDS_PATH = "/data/agents/dj/cv_creds.json"
CHARAVAULT_ORIGIN = "https://charavault.net"
MAX_RELOGIN_PER_RUN = 1


class CredentialError(Exception):
    """Anything about creds that must fail visibly without ever leaking a value."""


def creds_path(env=None):
    """The PATH only (gate 4). Env CV_CREDS_PATH overrides the BRIX home."""
    env = os.environ if env is None else env
    return env.get("CV_CREDS_PATH") or DEFAULT_CREDS_PATH


def _load(path):
    if not os.path.exists(path):
        raise CredentialError(f"creds file missing at {path} (path-only contract; "
                              f"never inline the values)")
    st = os.stat(path)
    if st.st_mode & 0o077:
        # spec: 0600. Group/other-readable creds is a bug we refuse to run with.
        raise CredentialError(f"creds file {path} is mode {oct(st.st_mode & 0o777)}; "
                              f"chmod 600 before running")
    try:
        with open(path, "r") as f:
            d = json.load(f)
    except Exception as e:
        raise CredentialError(f"creds file {path} unreadable: {type(e).__name__}")
    email = (d.get("email") or "").strip()
    pw = (d.get("app_password") or "").strip()
    if not email or not pw:
        raise CredentialError(f"creds file {path} lacks email/app_password "
                              f"(App Password only - never a main password)")
    if not pw.startswith("cv_") and len(pw) < 16:
        # The probes recorded App Passwords as cv_-prefixed; a short value reads
        # like a main password, which the doctrine forbids.
        raise CredentialError(f"creds file {path}: app_password does not look like an "
                              f"App Password (refusing to attempt a main-password login)")
    return {"email": email, "app_password": pw,
            "origin": (d.get("origin") or CHARAVAULT_ORIGIN).rstrip("/")}


class CharaVaultSession:
    """Token for ONE process run, never persisted, max 1 re-login per run.

    post_fn / get_fn are injectable for tests (net.py supplies the real ones so
    every call still passes the rate gate).
    """

    def __init__(self, env=None, post_fn=None, now=time.monotonic, sleep=time.sleep,
                 path=None):
        self.path = path or creds_path(env)
        self._creds = None
        self._token = None
        self._relogins = 0
        self._post = post_fn
        self._now = now
        self._sleep = sleep
        self.login_calls = 0

    # -- secrets never leave the object: __repr__ stays redacted -------------
    def __repr__(self):
        return f"<CharaVaultSession path={self.path} token={'set' if self._token else 'none'} " \
               f"relogins={self._relogins}>"

    @property
    def origin(self):
        return self._load_creds()["origin"]

    def _load_creds(self):
        if self._creds is None:
            self._creds = _load(self.path)
        return self._creds

    def login(self, reason="initial"):
        """POST /api/auth/login -> ephemeral token. Backoff before re-login;
        MAX_RELOGIN_PER_RUN caps storms (spec §4.4)."""
        if self._post is None:
            from .net import http_post_json as _p
            self._post = _p
        c = self._load_creds()
        if reason == "relogin":
            if self._relogins >= MAX_RELOGIN_PER_RUN:
                raise CredentialError("re-login budget for this process run is spent "
                                      f"({MAX_RELOGIN_PER_RUN}); stopping rather than storming login")
            self._relogins += 1
            self._sleep(4.0)                       # etiquette + backoff
        body = {"email": c["email"], "password": c["app_password"]}
        self.login_calls += 1
        status, data, _hdrs = self._post(f"{c['origin']}/api/auth/login", body,
                                         host="charavault", timeout=30)
        if status != 200 or not isinstance(data, dict) or not data.get("token"):
            # never echo the body - it could carry the token
            raise CredentialError(f"login rejected (HTTP {status}, token={'absent'})")
        self._token = data["token"]
        return self._token

    def token(self):
        if self._token is None:
            self.login("initial")
        return self._token

    def on_unauthorized(self):
        """Called by net layer on a 401 for a tokened call: re-login once with
        backoff, or raise. Never storms."""
        self._token = None
        return self.login("relogin")
