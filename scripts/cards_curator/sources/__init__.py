"""Source adapters. Each source yields Candidate dicts with the SAME shape, so
the canonical hash, the gates, and the store see one path for both platforms
(spec §3: "computed identically for both sources").

Candidate = {
  platform, uri, ref, chara(dict), png(bytes|None),
  provider_token_count, revision, recommended_tier, card_style,
  nsfw(bool), nsfw_reasons(list), creator, name, content_hash_vendor, checkpoint
}

Checkpoint is the resume token for the ingest ledger (§4.3).
"""
import json

from .. import canon, net, pngtext, tokens  # noqa: F401  (re-export convenience)

FIELDS = ("platform", "uri", "ref", "chara", "png", "provider_token_count", "revision",
          "recommended_tier", "card_style", "nsfw", "nsfw_reasons", "creator", "name",
          "content_hash_vendor", "checkpoint")


def candidate(**kw):
    c = {k: kw.get(k) for k in FIELDS}
    c["nsfw_reasons"] = kw.get("nsfw_reasons") or []
    c["nsfw"] = bool(kw.get("nsfw"))
    return c


def from_png(platform, png_bytes, uri=None, ref=None, row=None, checkpoint=None):
    """Build a Candidate by decoding the card payload out of the PNG itself
    (the Chub path, and the CharaVault full-payload path)."""
    chara, chunk = pngtext.decode_card(png_bytes)
    row = row or {}
    return candidate(
        platform=platform, uri=uri, ref=ref or row.get("file"), png=png_bytes,
        chara=chara, provider_token_count=row.get("token_count"),
        revision=row.get("revision"), recommended_tier=row.get("recommended_tier"),
        card_style=row.get("card_style"), nsfw=bool(row.get("nsfw")),
        nsfw_reasons=row.get("nsfw_reasons") or [], creator=row.get("creator"),
        name=row.get("name"), content_hash_vendor=canon.content_hash_vendor(chara, row),
        checkpoint=checkpoint)
