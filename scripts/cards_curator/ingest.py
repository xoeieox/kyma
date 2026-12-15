"""Batched ingest: gates -> canonical hash -> dedupe merge -> placed store, with
per-card ledger rows, checkpoint + resume (spec §3, §4.2, §4.3, DoD-1).

Order of checks for every candidate (all in code, all pre-model):

  1. gate 5  SFW slice only            -> ledger 'refused', no row
  2. gate 8  floor-tag always-deny      -> ledger 'refused', NO row kept
  3. gate 1  vet (injection screen)     -> row stored as 'quarantined' + reasons
  4. gate 2  canonical dedupe           -> 'duplicate' + origin_alias / signal merge
  5. PNG leg content-addressed on GW    -> image_hash + image_path only

Bulk ingest writes ingest_ledger ONLY. curator_history is for curator actions
and is never touched from here (§3).
"""
import time

from . import canon, gates, pngtext, tokens
from .sources import candidate  # noqa: F401  (shape documentation)


class IngestResult:
    def __init__(self, batch_id, source):
        self.batch_id, self.source = batch_id, source
        self.ingested = self.duplicates = self.quarantined = self.refused = self.errors = 0
        self.skipped_resume = 0
        self.waited_s = 0.0

    def as_dict(self):
        return {"batch_id": self.batch_id, "source": self.source,
                "ingested": self.ingested, "duplicates": self.duplicates,
                "quarantined": self.quarantined, "refused": self.refused,
                "errors": self.errors, "skipped_resume": self.skipped_resume,
                "rate_gate_wait_s": round(self.waited_s, 1)}


def ingest_candidates(store, candidates, *, source, batch_id, query=None,
                      vet=True, on_error=None):
    """Process already-fetched Candidate dicts. Returns IngestResult.

    Resume: a candidate whose checkpoint token already has a ledger row in this
    batch is SKIPPED, never re-fetched (§4.3 "checkpoint and resume, never
    restart-and-refetch").
    """
    res = IngestResult(batch_id, source)
    done = store.ledger_done_tokens(batch_id)
    for cand in candidates:
        ref, token = cand.get("ref"), cand.get("checkpoint")
        if token and token in done:
            res.skipped_resume += 1
            continue
        try:
            _ingest_one(store, cand, source, batch_id, query, res, vet=vet)
        except pngtext.PngDecodeError as e:
            res.errors += 1
            store.ledger_add(batch_id, source, query, ref, "error", f"png: {e}",
                             checkpoint_token=token)
            if on_error:
                on_error(cand, e)
        except Exception as e:                                   # noqa: BLE001
            res.errors += 1
            store.ledger_add(batch_id, source, query, ref, "error",
                             f"{type(e).__name__}: {str(e)[:200]}", checkpoint_token=token)
            if on_error:
                on_error(cand, e)
    return res


def _ingest_one(store, cand, source, batch_id, query, res, vet=True):
    ref, token = cand.get("ref"), cand.get("checkpoint")
    chara = cand.get("chara") or {}
    row_hint = {"name": cand.get("name"), "creator": cand.get("creator"),
                "nsfw_reasons": cand.get("nsfw_reasons"), "card_style": cand.get("card_style")}

    # -- gate 5: SFW slice only ---------------------------------------------
    ok, why = gates.sfw_only_gate({"nsfw": cand.get("nsfw")})
    if not ok:
        res.refused += 1
        note, win_id = f"gate5: {why}", None
        # Anti-laundering leg: a CharaVault NSFW row is not stored, but if its
        # payload is already in the store as a Chub-side copy, its signals must
        # still reach that winner (strictest-signal-wins, §3).
        if (cand.get("platform") or source) == "charavault":
            try:
                chash = canon.content_hash_canonical(chara)
                win = store.propagate_nsfw_signals(
                    chash, nsfw_flag=True, nsfw_reasons=cand.get("nsfw_reasons") or [],
                    recommended_tier=cand.get("recommended_tier"),
                    alias={"platform": "charavault", "uri": cand.get("uri"), "ref": ref})
                if win:
                    win_id = win
                    note += f"; signals propagated to card {win}"
            except Exception:                                # never blocks the refusal
                pass
        store.ledger_add(batch_id, source, query, ref, "refused", note, card_id=win_id,
                         checkpoint_token=token)
        return

    # -- gate 8: floor-tag always-deny (ingest leg; runs again at vet) ------
    fl = gates.floor_reasons(chara, row_hint)
    if fl:
        res.refused += 1
        store.ledger_add(batch_id, source, query, ref, "refused",
                         "gate8 floor: " + ";".join(sorted({r.get("floor", "?") for r in fl})),
                         checkpoint_token=token)
        return

    # -- gate 9 tripwire: no money path in anything we ingest ----------------
    money = gates.check_money(_all_text(chara, row_hint))
    if money:
        res.refused += 1
        store.ledger_add(batch_id, source, query, ref, "refused",
                         "gate9 money-surface: " + money[0]["excerpt"][:80],
                         checkpoint_token=token)
        return

    # -- canonical identity (gate 2 key) --------------------------------------
    chash = canon.content_hash_canonical(chara)
    png = cand.get("png")
    ihash = canon.image_hash(png) if png else None

    # -- gate 1: vet ---------------------------------------------------------
    vet_state, vet_reasons = "vetted", []
    if vet:
        passed, reasons = gates.vet(chara, row_hint)
        if not passed:
            vet_state, vet_reasons = "quarantined", reasons

    # -- token policy (§3): provider count when present, else Qwen ----------
    tcount, tsource = tokens.token_count(chara, cand.get("provider_token_count"))

    # -- PNG leg first so the row can carry image_path (content-addressed) --
    image_path = None
    if png and ihash:
        image_path = store.put_png(ihash, png)

    card_id, outcome = store.upsert_card(
        canonical=chash, chara=chara, image_hash=ihash, image_path=image_path,
        origin_platform=cand.get("platform") or source, origin_uri=cand.get("uri"),
        origin_ref=ref, name=cand.get("name") or _name_of(chara),
        creator=cand.get("creator") or (chara.get("data") or chara).get("creator"),
        token_count=tcount, revision=cand.get("revision"),
        recommended_tier=cand.get("recommended_tier"),
        card_style=cand.get("card_style"), nsfw_flag=cand.get("nsfw"),
        nsfw_reasons=cand.get("nsfw_reasons"),
        content_hash_vendor=cand.get("content_hash_vendor") or canon.content_hash_vendor(chara),
        ingest_source=source, vet_state=vet_state, vet_reasons=vet_reasons)

    result = "quarantined" if vet_state == "quarantined" else outcome
    if result == "quarantined":
        res.quarantined += 1
    elif outcome == "duplicate":
        res.duplicates += 1
    else:
        res.ingested += 1
    reason = None
    if result == "quarantined":
        reason = "gate1 vet: " + ";".join(sorted({r.get("gate", "?") for r in vet_reasons}))
    elif outcome == "duplicate":
        reason = f"canonical match -> card {card_id} (alias merged)"
    store.ledger_add(batch_id, source, query, ref, result, reason, card_id=card_id,
                     checkpoint_token=token)


def _name_of(chara):
    src = chara.get("data") if isinstance(chara.get("data"), dict) else chara
    return src.get("name")


def _all_text(chara, row_hint):
    src = chara.get("data") if isinstance(chara.get("data"), dict) else chara
    bits = [str(src.get(f) or "") for f in
            ("name", "description", "first_mes", "personality", "scenario", "mes_example")]
    bits += [str(x) for x in (row_hint.get("nsfw_reasons") or [])]
    return "\n".join(bits)


def ingest_charavault(store, session, *, count=100, batch_id=None, tags=None,
                      sort=None, page_size=25, budget_s=None, nsfw=False):
    """Live CharaVault ingest: pages the SFW slice, downloads each PNG, runs the
    chain. Checkpoint/resume is per-card (ledger), so a re-run with the same
    batch_id continues where it stopped (spec §4.3).

    Wall-clock budget: ~15 min per 100 cards is EXPECTED (1 call/4s), not a
    timeout condition - pass budget_s only to yield the process politely.
    """
    from .sources.charavault import CharaVault
    src = CharaVault(session)
    batch_id = batch_id or f"cv-{int(time.time())}"
    res = IngestResult(batch_id, "charavault")
    t0 = time.monotonic()
    offset, fetched = 0, 0
    while fetched < count:
        if budget_s and time.monotonic() - t0 > budget_s:
            res.as_dict()["yielded_at_offset"] = offset
            break
        limit = min(page_size, count - fetched)
        rows, total = src.page(offset=offset, limit=limit, nsfw=nsfw, tags=tags, sort=sort)
        if not rows:
            break
        cands = src.candidates(rows)
        sub = ingest_candidates(store, cands, source="charavault", batch_id=batch_id,
                                query=f"offset={offset}&tags={tags or ''}")
        _merge(res, sub)
        fetched += len(rows)
        offset += len(rows)
        res.as_dict()  # keep shape stable
        if total and offset >= total:
            break
    return res


def ingest_chub(store, client, *, count=100, batch_id=None, query="tension slow burn",
                nsfw=False, budget_s=None):
    """Live Chub ingest (keyless search + PNG download + V2 chara chunk decode)."""
    batch_id = batch_id or f"chub-{int(time.time())}"
    res = IngestResult(batch_id, "chub")
    t0 = time.monotonic()
    offset, fetched = 0, 0
    while fetched < count:
        if budget_s and time.monotonic() - t0 > budget_s:
            break
        limit = min(25, count - fetched)
        rows = client.search(query=query, offset=offset, limit=limit, nsfw=nsfw)
        if not rows:
            break
        cands = client.candidates(rows)
        sub = ingest_candidates(store, cands, source="chub", batch_id=batch_id,
                                query=f"{query}@{offset}")
        _merge(res, sub)
        fetched += len(rows)
        offset += len(rows)
    return res


def _merge(dst, src):
    dst.ingested += src.ingested
    dst.duplicates += src.duplicates
    dst.quarantined += src.quarantined
    dst.refused += src.refused
    dst.errors += src.errors
    dst.skipped_resume += src.skipped_resume
    dst.waited_s += src.waited_s


def seed_cross_platform_duplicate(store, *cands):
    """DoD-1 non-vacuity: ingest a KNOWN cross-platform duplicate (same decoded
    payload arriving from two platforms, each with its own vendor hash) in the
    given order and return the winner row plus per-batch results, so the test
    can assert earliest-wins + alias merge + strictest-signal propagation."""
    results = []
    for i, c in enumerate(cands):
        plat = c.get("platform") or "unknown"
        batch = f"seed-{plat}-{i}"
        results.append(ingest_candidates(store, [c], source=plat, batch_id=batch).as_dict())
    last = cands[-1].get("platform") or "unknown"
    rows = store.ledger_batch(f"seed-{last}-{len(cands) - 1}")
    cid = next((r["card_id"] for r in rows if r["card_id"]), None)
    return store.get_card(cid), results


def synth_near_dup(cand, *, pad="  \n\t   ", extra_tag=None):
    """DoD-1 non-duplicate control / near-duplicate clone helper.

    Default (near-dup clone): the same card as a re-hosted mirror copy -
    whitespace-only text drift, shuffled tag order, different file bytes,
    different vendor hash. Must still dedupe to the SAME canonical key, because
    that normalization is exactly what collapses mirrored catalogs.

    extra_tag: pass a string to build the NON-duplicate control instead - a card
    that differs in a canonical field and must NOT collapse. Proves the dedupe
    assertion is non-vacuous (a key that hashed everything to one value would
    pass the clone test and fail this one)."""
    import copy
    c = copy.deepcopy(cand)
    chara = c["chara"]
    src = chara["data"] if isinstance(chara.get("data"), dict) else chara
    src["description"] = pad + (src.get("description") or "") + pad
    src["first_mes"] = pad + (src.get("first_mes") or "")
    if isinstance(src.get("tags"), list):
        src["tags"] = list(reversed(src["tags"]))
        if extra_tag:
            src["tags"] = src["tags"] + [extra_tag]
    c["content_hash_vendor"] = "vendor-hash-differs-on-purpose"
    c["ref"] = (c.get("ref") or "card") + ".clone.png"
    c["checkpoint"] = (c.get("checkpoint") or "ck") + ".clone"
    c["png"] = _bump_png(c.get("png"))
    return c


def _bump_png(png):
    """Clone PNG bytes so image_hash differs while content stays identical:
    proves image_hash is same-file detection only, never cross-platform identity."""
    if not png or png[:8] != b"\x89PNG\r\n\x1a\n":
        import zlib
        png = b"\x89PNG\r\n\x1a\n" + zlib.compress(b"synthetic")
    return png + b"\x00"          # trailing byte: different file, same card
