"""HTTP for the curator lane: honest UA, the rate gate on every call, and
429/Retry-After => backoff + pause (spec §4.3).

Doctrine (spec §2, standing): sanctioned auth paths only, published rate
limits, App Passwords, honest self-identifying UA. The UA literal is exactly
the spec's, with the contact-line slot left as Erah's pen - never filled by us.

Every request goes through the shared RateGate keyed by host, so the aggregate
across processes (ingest batch + curator chat loop + CLI) stays ~1 call/4s.
"""
import json
import time
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode, urlparse
from urllib.request import Request, urlopen

from .ratelimit import RateGate

# spec §4.3: honest UA literal, [... Erah] contact-line slot left visibly empty.
USER_AGENT = ("cards-curator/0.0 (personal curator; respectful use) "
              "[contact: ... Erah]")

CHARAVAULT_HOSTS = ("charavault.net", "www.charavault.net")
CHUB_HOSTS = ("api.chub.ai", "app.chub.ai", "avatars.charhub.io")

# module-level shared gate: one bucket per host, file-locked, cross-process.
_GATE = None
_GATE_PATH_DEFAULT = "/data/agents/cards/rate_state.json"


def gate(env=None):
    global _GATE
    import os
    env = os.environ if env is None else env
    path = env.get("CARDS_RATE_STATE") or _GATE_PATH_DEFAULT
    if _GATE is None or _GATE.state_path != path:
        _GATE = RateGate(path)
    return _GATE


def set_gate(g):
    """Test seam: swap in a RateGate (e.g. one with a fake clock)."""
    global _GATE
    _GATE = g


def host_key(url):
    h = (urlparse(url).hostname or "").lower()
    if any(h.endswith(c) for c in CHARAVAULT_HOSTS):
        return "charavault"
    if any(h.endswith(c) for c in CHUB_HOSTS):
        return "chub"
    return h or "other"


def _headers(extra=None):
    h = {"User-Agent": USER_AGENT, "Accept": "application/json"}
    if extra:
        h.update(extra)
    return h


class HttpError(Exception):
    def __init__(self, status, body="", url=None):
        super().__init__(f"HTTP {status} for {url}")
        self.status, self.body, self.url = status, body, url


def _retry_after(err):
    v = (err.headers.get("Retry-After") if err.headers else None) or ""
    try:
        return float(v)
    except ValueError:
        return None


def _open(url, data=None, headers=None, timeout=60, method="GET", host=None,
          max_429=3, gate_obj=None):
    """The single door. Rate-gated, 429-aware, honest-UA. Returns
    (status, bytes, headers-dict)."""
    g = gate_obj or gate()
    key = host or host_key(url)
    attempts = 0
    while True:
        g.reserve(key)
        req = Request(url, data=data, headers=_headers(headers), method=method)
        try:
            with urlopen(req, timeout=timeout) as r:
                return r.status, r.read(), dict(r.headers)
        except HTTPError as e:
            if e.code == 429:
                attempts += 1
                if attempts > max_429:
                    raise HttpError(429, "rate-limited past backoff budget", url)
                g.penalize(key, _retry_after(e) or (8.0 * attempts))
                continue
            body = e.read()[:4000] if hasattr(e, "read") else b""
            raise HttpError(e.code, body.decode("utf-8", "replace"), url)
        except URLError as e:
            raise HttpError(0, f"{type(e).__name__}: {e.reason}", url)


def http_get(url, params=None, token=None, timeout=60, headers=None, host=None,
             gate_obj=None):
    """GET with optional ?token= (sanctioned CharaVault path) - the token rides
    the query per the owner's thread t/14 and is NEVER logged."""
    if params is None:
        params = {}
    if token:
        params = dict(params, token=token)
    url = f"{url}?{urlencode(params)}" if params else url
    status, body, hdrs = _open(url, timeout=timeout, headers=headers, host=host,
                               gate_obj=gate_obj)
    return status, _maybe_json(body), hdrs


def http_get_bytes(url, token=None, timeout=90, host=None, gate_obj=None):
    params = {"token": token} if token else None
    u = f"{url}?{urlencode(params)}" if params else url
    status, body, hdrs = _open(u, timeout=timeout, host=host, gate_obj=gate_obj)
    return status, body, hdrs


def http_post_json(url, obj, host=None, timeout=60, gate_obj=None):
    data = json.dumps(obj).encode()
    status, body, hdrs = _open(url, data=data, method="POST", host=host,
                               headers={"Content-Type": "application/json"},
                               timeout=timeout, gate_obj=gate_obj)
    return status, _maybe_json(body), hdrs


def _maybe_json(body):
    try:
        return json.loads(body.decode("utf-8"))
    except Exception:
        return body.decode("utf-8", "replace") if isinstance(body, bytes) else body


def lane_chat(base_url, model, system, user, temperature=0.2, max_tokens=1200,
              timeout=180, extra=None):
    """call_lane_chat, curator-side (same shape as the DJ sidecar's).
    The lane is a *tester* lane (GW 27B slot1 / Inkling / whichever is serving);
    it is NOT subject to the polite-host gate, so it bypasses the bucket."""
    url = base_url.rstrip("/") + "/chat/completions"
    payload = {"model": model, "temperature": temperature, "max_tokens": max_tokens,
               "chat_template_kwargs": {"enable_thinking": False},
               "messages": [{"role": "system", "content": system},
                            {"role": "user", "content": user}]}
    if extra:
        payload.update(extra)
    status, data, _ = http_post_json(url, payload, host="lane", timeout=timeout)
    if status != 200 or not isinstance(data, dict) or "choices" not in data:
        raise HttpError(status, f"lane reply malformed: {type(data).__name__}", url)
    return data["choices"][0]["message"]["content"] or "", data.get("usage") or {}


def probe_lane(base_url, timeout=8):
    """Probe /v1/models for whichever GW tester lane is serving (spec §6
    DoD-3 / first-testers directive). Returns list of model ids, or None."""
    url = base_url.rstrip("/") + "/models"
    if url.endswith("/v1/models"):
        url = base_url.rstrip("/") + "/v1/models"
    try:
        status, data, _ = http_get(url, timeout=timeout, host="lane")
    except HttpError:
        return None
    if status != 200 or not isinstance(data, dict):
        return None
    return [m.get("id") for m in (data.get("data") or []) if isinstance(m, dict)]
