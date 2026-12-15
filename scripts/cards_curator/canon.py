"""Canonicalization + the hash keys (spec §3, the rev-2 core fix).

Three hashes, three jobs - never interchangeable:

  content_hash_canonical  sha256 over the canonicalized decoded chara payload.
                          THE dedupe key, computed identically for Chub and
                          CharaVault (§3). Fields: name, description, first_mes,
                          personality, scenario, tags. Sorted-key JSON, strings
                          trimmed, whitespace-normalized.
  image_hash              sha256 of the raw PNG bytes. Same-file detection only,
                          never cross-platform identity (§3).
  content_hash_vendor     whatever the platform calls its own content_hash.
                          Stored as display/vet-advisory data, NEVER the dedupe
                          key (§3: "vendor content_hash ... never trusted").
"""
import hashlib
import json
import re

# The six fields the canonical hash covers - pinned by spec §3, in this order.
CANONICAL_FIELDS = ("name", "description", "first_mes", "personality", "scenario", "tags")

_WS = re.compile(r"\s+")


def norm_str(s):
    """Trim + whitespace-normalize one string value (spec §3: 'strings trimmed,
    whitespace-normalized'). Tabs/newlines collapse to a single space so a
    re-hosted card that only differs in line-wrapping still dedupes."""
    if s is None:
        return ""
    if not isinstance(s, str):
        s = json.dumps(s, ensure_ascii=False, sort_keys=True)
    return _WS.sub(" ", s).strip()


def norm_tags(tags):
    """Tags normalize to a sorted list of normalized strings - order is not
    identity, so a mirrored catalog that shuffles tags dedupes to the same key."""
    if tags is None:
        return []
    if isinstance(tags, str):
        tags = [t for t in re.split(r"[,;|]", tags)]
    if not isinstance(tags, (list, tuple)):
        return [norm_str(tags)]
    return sorted({norm_str(t).lower() for t in tags if norm_str(t)})


def canonical_payload(chara):
    """The canonicalized decoded chara payload over CANONICAL_FIELDS."""
    src = chara.get("data") if isinstance(chara.get("data"), dict) else chara
    out = {}
    for f in CANONICAL_FIELDS:
        out[f] = norm_tags(src.get(f)) if f == "tags" else norm_str(src.get(f))
    return out


def canonical_json(chara):
    """Sorted-key JSON of the canonical payload - the exact byte string the
    canonical hash is taken over (stable across sources AND across runs)."""
    return json.dumps(canonical_payload(chara), sort_keys=True, ensure_ascii=False,
                      separators=(",", ":"))


def content_hash_canonical(chara):
    return hashlib.sha256(canonical_json(chara).encode("utf-8")).hexdigest()


def image_hash(png_bytes):
    return hashlib.sha256(png_bytes).hexdigest()


def content_hash_vendor(chara, row=None):
    """Vendor-declared content hash (display/vet-advisory data only, §3).

    Preferred source is the platform's own list row (`row["content_hash"]`);
    a card-embedded metadata field is the fallback. Never used as an identity.
    """
    for src in (row, (chara.get("metadata") if isinstance(chara, dict) else None)):
        if isinstance(src, dict):
            v = src.get("content_hash")
            if isinstance(v, str) and v.strip():
                return v.strip()
    return None
