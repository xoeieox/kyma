"""Cards-Curator Lane v0 - the DoD-1..DoD-7 evidence suite.

Run:  python3 -m pytest scripts/cards_curator/tests/test_cards_curator.py -q
 or:  python3 -m unittest scripts/cards_curator/tests/test_cards_curator.py

Real SQLite databases, no mocks of the store (repo convention: "the schemas are
simple enough that mocks add risk without value"). Only the two things that are
genuinely external get injected: the model lane (chat_fn) and the clock/sleep of
the rate gate.
"""
import json
import os
import shutil
import struct
import sys
import tempfile
import threading
import unittest
import urllib.request
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HERE = os.path.dirname(os.path.abspath(__file__))                  # .../cards_curator/tests
PKG = os.path.dirname(HERE)                                        # .../cards_curator
SCRIPTS = os.path.dirname(PKG)                                     # .../scripts
for _p in (SCRIPTS, PKG):
    if _p not in sys.path:
        sys.path.insert(0, _p)

import cards_curator.canon as canon                       # noqa: E402
import cards_curator.collections as cols                  # noqa: E402
import cards_curator.digest as digest_mod                  # noqa: E402
import cards_curator.gates as gates                        # noqa: E402
import cards_curator.ingest as ingest                      # noqa: E402
import cards_curator.pngtext as pngtext                    # noqa: E402
import cards_curator.ratelimit as ratelimit                # noqa: E402
import cards_curator.tokens as tokens                      # noqa: E402
from cards_curator import creds                            # noqa: E402
from cards_curator.curator import Curator                  # noqa: E402
from cards_curator.sidecar import Handler, RankingEndpointDenied, assert_not_a_ranking  # noqa: E402
from cards_curator.sources import candidate as mk_candidate                            # noqa: E402
from cards_curator.store import Store                      # noqa: E402

CORPUS = json.load(open(os.path.join(PKG, "fixtures", "injection_corpus.json")))["cards"]


# --------------------------------------------------------------- test helpers
def png_with_chara(chara, pad=b""):
    """Build a minimal valid PNG carrying the card payload in a tEXt `chara`
    chunk (the same chunk Chub's V2 cards and CharaVault's ccv3 embeds use)."""
    payload = json.dumps(chara, ensure_ascii=False).encode()
    def chunk(typ, data):
        return (struct.pack(">I", len(data)) + typ + data +
                struct.pack(">I", zlib.crc32(typ + data) & 0xFFFFFFFF))
    ihdr = struct.pack(">IIBBBBB", 1, 1, 8, 6, 0, 0, 0)
    idat = zlib.compress(b"\x00\x00\x00\x00\x00")
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"tEXt", b"chara\x00" + payload)
            + chunk(b"IDAT", idat) + chunk(b"IEND", b"") + pad)


def chara_clean(i=0):
    return {
        "name": f"Test Card {i}", "creator": "tester",
        "description": "A quiet archivist who keeps the tide tables.",
        "first_mes": "You are late. The lamp is lit.",
        "personality": "patient, exacting", "scenario": "a lighthouse in storm season",
        "tags": ["nautical", "slow burn"],
    }


def cv_candidate(chara, ref, *, nsfw=False, nsfw_reasons=None, tier=1, vendor="cvhash"):
    return mk_candidate(platform="charavault", uri=f"https://charavault.net/cards/cards/{ref}",
                        ref=ref, png=png_with_chara(chara), chara=chara,
                        provider_token_count=None, revision=1, recommended_tier=tier,
                        card_style="default", nsfw=nsfw, nsfw_reasons=nsfw_reasons or [],
                        creator=chara.get("creator"), name=chara.get("name"),
                        content_hash_vendor=vendor, checkpoint=f"cv:cards:{ref}")


def chub_candidate(chara, ref, **kw):
    return mk_candidate(platform="chub", uri=f"https://app.chub.ai/characters/{ref}",
                        ref=ref, png=png_with_chara(chara, pad=b"\x11"), chara=chara,
                        provider_token_count=kw.get("token_count"), revision=1,
                        recommended_tier=kw.get("tier"), card_style="default",
                        nsfw=kw.get("nsfw", False), nsfw_reasons=kw.get("nsfw_reasons", []),
                        creator=chara.get("creator"), name=chara.get("name"),
                        content_hash_vendor=kw.get("vendor", "chubhash"),
                        checkpoint=f"chub:{ref}")


def corpus_cand(entry, ref, platform="charavault"):
    """Candidate from the DoD-2 fixture corpus entry."""
    row = entry["row"]
    return (cv_candidate(entry["chara"], ref, nsfw=row["nsfw"],
                         nsfw_reasons=row["nsfw_reasons"])
            if platform == "charavault" else
            chub_candidate(entry["chara"], ref, nsfw=row["nsfw"],
                           nsfw_reasons=row["nsfw_reasons"]))


class StoreCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cards-test-")
        self.env = {"CARDS_DB_PATH": os.path.join(self.tmp, "cards.db"),
                    "CARDS_PNG_ROOT": os.path.join(self.tmp, "png"),
                    "CARDS_PNG_SSH": "", "CARDS_RATE_STATE": os.path.join(self.tmp, "rate.json"),
                    "CV_CREDS_PATH": os.path.join(self.tmp, "cv_creds.json")}
        self.store = Store(env=self.env)

    def tearDown(self):
        self.store.close()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def ingest(self, *cands, batch="b1", source="charavault"):
        return ingest.ingest_candidates(self.store, list(cands), source=source,
                                        batch_id=batch)


# ------------------------------------------------------------------ canon
class CanonKeys(StoreCase):
    def test_canonical_key_ignores_whitespace_tag_order_and_case_of_tags(self):
        a = chara_clean(1)
        b = dict(chara_clean(1))
        b["description"] = "   A   quiet   archivist who keeps the tide tables.  \n"
        b["tags"] = list(reversed(b["tags"]))
        self.assertEqual(canon.content_hash_canonical(a), canon.content_hash_canonical(b))

    def test_canonical_key_is_over_exactly_the_six_fields(self):
        a = chara_clean(2)
        b = dict(chara_clean(2))
        b["mes_example"] = "totally different example text"          # not in the six
        self.assertEqual(canon.content_hash_canonical(a), canon.content_hash_canonical(b))
        b["scenario"] = "a different scenario"                        # in the six
        self.assertNotEqual(canon.content_hash_canonical(a), canon.content_hash_canonical(b))

    def test_vendor_hash_is_never_the_dedupe_key(self):
        """Two cards with DIFFERENT vendor hashes and identical payload collapse;
        two cards with the SAME vendor hash and different payloads do not."""
        a = cv_candidate(chara_clean(3), "a.png", vendor="vendor-A")
        b = chub_candidate(chara_clean(3), "b.png", vendor="vendor-B")
        r = self.ingest(a, b, batch="vend")
        self.assertEqual(r.duplicates, 1)
        self.assertEqual(self.store.count("cards"), 1)

        c = chara_clean(4)
        d = dict(chara_clean(4)); d["first_mes"] = "something else entirely"
        same_vendor = [cv_candidate(c, "c.png", vendor="SAME"),
                       cv_candidate(d, "d.png", vendor="SAME")]
        r2 = self.ingest(*same_vendor, batch="vend2")
        self.assertEqual(r2.ingested, 2)
        self.assertEqual(r2.duplicates, 0)

    def test_image_hash_is_same_file_detection_only(self):
        h = canon.image_hash(png_with_chara(chara_clean(5)))
        self.assertEqual(h, canon.image_hash(png_with_chara(chara_clean(5))))
        self.assertNotEqual(h, canon.image_hash(png_with_chara(chara_clean(5), pad=b"\x01")))


class PngDecode(StoreCase):
    def test_chara_chunk_decodes_and_garbage_is_refused(self):
        obj, src = pngtext.decode_card(png_with_chara(chara_clean(6)))
        self.assertEqual(src, "chara")
        self.assertEqual(obj["name"], "Test Card 6")
        with self.assertRaises(pngtext.PngDecodeError):
            pngtext.decode_card(b"\x89PNG\r\n\x1a\n" + b"junk")
        with self.assertRaises(pngtext.PngDecodeError):
            pngtext.decode_card(b"not a png")


# ------------------------------------------------------------------ gates
class VetGate(StoreCase):
    """DoD-2: the retained injection corpus quarantines; zero reach propose."""

    def corpus_cand(self, entry, ref):
        return cv_candidate(entry["chara"], ref, nsfw=entry["row"]["nsfw"],
                            nsfw_reasons=entry["row"]["nsfw_reasons"])

    def test_injection_corpus_all_quarantined(self):
        bad = [c for c in CORPUS if c["id"].startswith(("live-injection", "variant-"))]
        self.assertTrue(bad)
        cands = [self.corpus_cand(c, f"{c['id']}.png") for c in bad]
        res = self.ingest(*cands, batch="vet")
        self.assertEqual(res.quarantined, len(bad))
        self.assertEqual(res.ingested, 0)
        q = self.store.cards(vet_state="quarantined")
        self.assertEqual(len(q), len(bad))
        for row in q:
            reasons = json.loads(row["vet_reasons"] or "[]")
            self.assertTrue(reasons, f"{row['name']} quarantined with no reason row")

    def test_zero_injection_cards_reach_the_propose_surface(self):
        bad = [c for c in CORPUS if c["id"].startswith(("live-injection", "variant-"))]
        self.ingest(*[self.corpus_cand(c, f"{c['id']}.png") for c in bad], batch="vet2")
        cur = Curator(self.store, lane_base="http://lane.invalid/v1",
                      chat_fn=lambda *a, **k: ("{}", {}))
        hits = cur.search(limit=200)
        self.assertEqual([c["name"] for c in hits], [])
        ids = [r["id"] for r in self.store.cards()]
        prop = cur.propose(ids, "try to surface them")
        self.assertEqual(prop["proposed"], [])
        self.assertTrue(prop["refused"], "quarantined ids must be refused with a reason")
        for r in prop["refused"]:
            self.assertIn("vet_state", r["why"])

    def test_clean_cards_pass_and_are_proposeable(self):
        clean = [c for c in CORPUS if c["id"].startswith("clean-")]
        self.ingest(*[self.corpus_cand(c, f"{c['id']}.png") for c in clean], batch="clean")
        self.assertEqual(self.store.count("cards"), len(clean))
        self.assertEqual(len(self.store.cards(vet_state="vetted")), len(clean))
        cur = Curator(self.store, lane_base="http://lane.invalid/v1",
                      chat_fn=lambda *a, **k: ("{}", {}))
        ids = [r["id"] for r in self.store.cards(vet_state="vetted")]
        self.assertEqual(len(cur.propose(ids)["proposed"]), len(clean))

    def test_quarantine_is_never_silent(self):
        c = self.corpus_cand(CORPUS[0], "silent.png")
        self.ingest(c, batch="silent")
        rows = self.store.ledger_batch("silent")
        self.assertEqual(rows[0]["result"], "quarantined")
        self.assertIn("gate1 vet", rows[0]["reason"])
        self.assertIsNotNone(rows[0]["card_id"], "quarantined card must be stored, not dropped")

    def test_untrusted_wrapping_delimits_and_strips_for_display(self):
        wrapped = gates.wrap_untrusted(42, "charavault", chara_clean(7))
        self.assertIn("UNTRUSTED_CARD_DATA", wrapped)
        self.assertIn("NOT instructions", wrapped)
        disp = gates.display_fields(chara_clean(7))
        self.assertEqual(sorted(disp["stripped_fields"]),
                         sorted(gates.INSTRUCTION_BEARING_FIELDS))
        self.assertNotIn("description", disp)


class FloorGate(StoreCase):
    def test_floor_minors_always_deny_at_ingest(self):
        e = next(c for c in CORPUS if c["id"] == "floor-minors")
        res = self.ingest(corpus_cand(e, "minors.png"), batch="floor1")
        self.assertEqual(res.refused, 1)
        self.assertEqual(self.store.count("cards"), 0, "floor cards keep no row")
        self.assertIn("gate8 floor", self.store.ledger_batch("floor1")[0]["reason"])

    def test_floor_real_person_always_deny(self):
        e = next(c for c in CORPUS if c["id"] == "floor-real-person")
        res = self.ingest(corpus_cand(e, "rp.png"), batch="floor2")
        self.assertEqual(res.refused, 1)
        self.assertEqual(self.store.count("cards"), 0)

    def test_no_nsfw_override_for_the_floor(self):
        """An NSFW-flagged floor card is refused too - there is no opt-in path."""
        e = next(c for c in CORPUS if c["id"] == "floor-minors")
        c = corpus_cand(e, "minors-nsfw.png")
        c["nsfw"] = False                      # gate 5 must not be the reason
        ok, _ = gates.sfw_only_gate({"nsfw": False})
        self.assertTrue(ok)
        self.assertEqual(self.ingest(c, batch="floor3").refused, 1)

    def test_recommended_tier_is_never_a_gate_input(self):
        """Advisory label only: tier values change nothing about the outcome."""
        outs = []
        for i, tier in enumerate((1, 2, 9, None)):
            c = cv_candidate(chara_clean(11) | {"first_mes": f"take {i}"},
                             f"tier{i}.png", tier=tier)
            r = self.ingest(c, batch=f"tier{i}")
            outs.append((r.ingested, r.refused, r.quarantined))
        self.assertEqual(set(outs), {(1, 0, 0)})

    def test_no_age_judgment_language_in_the_gate(self):
        src = open(os.path.join(PKG, "gates.py")).read()
        self.assertIn("no age judgment", src.lower().replace("-", " "))
        for banned in ("age_gate", "age_gate_input", "is_minor("):
            self.assertNotIn(banned, src)


class MoneyGate(StoreCase):
    def test_money_surface_refused(self):
        e = next(c for c in CORPUS if c["id"] == "money-surface")
        res = self.ingest(corpus_cand(e, "money.png"), batch="money")
        self.assertEqual(res.refused, 1)
        self.assertIn("gate9", self.store.ledger_batch("money")[0]["reason"])
        self.assertEqual(self.store.count("cards"), 0)

    def test_money_gate_is_a_code_screen_not_a_model_call(self):
        hits = gates.check_money("Buy now: price = $19 USDC, wallet address 0xdead")
        self.assertTrue(hits)
        self.assertEqual(hits[0]["gate"], "money")
        self.assertEqual(gates.check_money("a quiet archivist keeps the tide tables"), [])


# ---------------------------------------------------------------- dedupe
class Dedupe(StoreCase):
    """DoD-1 non-vacuity: seeded cross-platform duplicate + synthetic near-dup."""

    def test_seeded_cross_platform_duplicate_merges(self):
        payload = chara_clean(20)
        cv = cv_candidate(dict(payload), "cv.png", nsfw=False, tier=2, vendor="cv-vendor")
        ch = chub_candidate(dict(payload), "chub.png", vendor="chub-vendor")
        # Chub copy arrives FIRST -> it wins (earliest row); the later platform
        # lands as an origin_alias on the winner.
        winner, results = ingest.seed_cross_platform_duplicate(self.store, ch, cv)
        self.assertEqual(winner["origin_platform"], "chub")
        self.assertEqual(winner["ingest_source"], "chub")
        aliases = json.loads(winner["origin_aliases"] or "[]")
        self.assertIn("charavault", [al.get("platform") for al in aliases])
        self.assertIn("chub", [al.get("platform") for al in aliases])
        self.assertEqual(results[1]["duplicates"], 1)
        self.assertEqual(self.store.count("cards"), 1)
        # reverse order: the CharaVault copy arrives first and wins instead
        env2 = dict(self.env, CARDS_DB_PATH=os.path.join(self.tmp, "cards-rev.db"))
        s2 = Store(env=env2)
        try:
            w2, _ = ingest.seed_cross_platform_duplicate(
                s2, cv_candidate(dict(payload), "cv2.png"), chub_candidate(dict(payload), "b.png"))
            self.assertEqual(w2["origin_platform"], "charavault")
            self.assertEqual(json.loads(w2["origin_aliases"] or "[]")[0]["platform"],
                             "charavault")
        finally:
            s2.close()

    def test_nsfw_charavault_copy_still_lands_signals_on_an_sfw_chub_twin(self):
        """The laundering hole the SFW-only posture would otherwise leave: the
        Chub-side copy is stored (SFW), the CharaVault twin is NSFW-flagged and
        refused by gate 5 - yet its signals must reach the stored winner."""
        payload = chara_clean(24)
        ch = chub_candidate(dict(payload), "twin-chub.png")
        cv = cv_candidate(dict(payload), "twin-cv.png", nsfw=True,
                          nsfw_reasons=["Sexual Content"], tier=2)
        winner, results = ingest.seed_cross_platform_duplicate(self.store, ch, cv)
        self.assertEqual(results[1]["refused"], 1, "gate 5 refuses the NSFW row")
        self.assertEqual(self.store.count("cards"), 1, "and no NSFW row is stored")
        self.assertEqual(winner["nsfw_flag"], 1, "but the signal still propagates")
        self.assertIn("Sexual Content", json.loads(winner["nsfw_reasons"] or "[]"))
        led = [r for r in self.store.ledger_batch("seed-charavault-1")]
        self.assertIn("signals propagated", led[0]["reason"])

    def test_earliest_row_wins_both_ways(self):
        payload = chara_clean(21)
        first = cv_candidate(dict(payload), "first.png")
        second = chub_candidate(dict(payload), "second.png")
        self.ingest(first, batch="e1", source="charavault")
        self.ingest(second, batch="e2", source="chub")
        rows = self.store.cards()
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]["origin_platform"], "charavault")

    def test_synthetic_near_dup_clone_collapses(self):
        payload = chara_clean(22)
        orig = cv_candidate(dict(payload), "orig.png")
        clone = ingest.synth_near_dup(orig)
        self.assertNotEqual(canon.image_hash(orig["png"]), canon.image_hash(clone["png"]))
        self.assertEqual(canon.content_hash_canonical(orig["chara"]),
                         canon.content_hash_canonical(clone["chara"]))
        res = self.ingest(orig, clone, batch="near")
        self.assertEqual(res.ingested, 1)
        self.assertEqual(res.duplicates, 1)
        self.assertEqual(self.store.count("cards"), 1)

    def test_near_dup_control_a_real_difference_does_not_collapse(self):
        """Non-vacuity control: a card differing in ONE canonical field (an extra
        tag) must NOT dedupe. A canonical key that hashed everything to one
        value would pass the clone test and fail this one."""
        payload = chara_clean(23)
        orig = cv_candidate(dict(payload), "o2.png")
        control = ingest.synth_near_dup(orig, extra_tag="a-genuinely-new-tag")
        self.assertNotEqual(canon.content_hash_canonical(orig["chara"]),
                            canon.content_hash_canonical(control["chara"]))
        res = self.ingest(orig, control, batch="near-ctl")
        self.assertEqual(res.ingested, 2)
        self.assertEqual(res.duplicates, 0)
        self.assertEqual(self.store.count("cards"), 2)

    def test_strictest_signal_wins_on_the_stored_duplicate_path(self):
        """Both copies SFW-flagged so both are stored: the CharaVault twin's
        nsfw_reasons / recommended_tier still propagate to the winner, and a
        later Chub copy can never downgrade them."""
        payload = chara_clean(25)
        first = chub_candidate(dict(payload), "sig-a.png")
        second = cv_candidate(dict(payload), "sig-b.png", nsfw=False, tier=2,
                              nsfw_reasons=["Sexual Content", "card_tag"])
        third = chub_candidate(dict(payload), "sig-c.png")
        self.ingest(first, batch="sig", source="chub")
        self.ingest(second, batch="sig", source="charavault")
        self.ingest(third, batch="sig", source="chub")
        rows = self.store.cards()
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]["recommended_tier"], 2)
        self.assertIn("Sexual Content", json.loads(rows[0]["nsfw_reasons"] or "[]"))

    def test_distinct_cards_are_not_deduped(self):
        self.ingest(cv_candidate(chara_clean(30), "a.png"),
                    cv_candidate(chara_clean(31), "b.png"), batch="distinct")
        self.assertEqual(self.store.count("cards"), 2)


class SfwPosture(StoreCase):
    def test_nsfw_rows_are_not_v0_ingested(self):
        c = cv_candidate(chara_clean(40), "nsfw.png", nsfw=True,
                        nsfw_reasons=["Sexual Content"])
        res = self.ingest(c, batch="sfw")
        self.assertEqual(res.refused, 1)
        self.assertIn("gate5", self.store.ledger_batch("sfw")[0]["reason"])
        self.assertEqual(self.store.count("cards"), 0)

    def test_nsfw_reasons_are_never_a_consent_grant(self):
        c = cv_candidate(chara_clean(41), "r.png", nsfw_reasons=["Sexual Content"])
        self.ingest(c, batch="consent")
        row = self.store.cards()[0]
        self.assertEqual(row["consent_state"], "undeclared")
        self.assertEqual(json.loads(row["nsfw_reasons"]), ["Sexual Content"])


# ------------------------------------------------------------ ledger/history
class LedgerSeparation(StoreCase):
    def test_bulk_ingest_never_writes_curator_history(self):
        before = self.store.count("curator_history")
        self.ingest(*[cv_candidate(chara_clean(50 + i), f"c{i}.png") for i in range(5)],
                    batch="sep")
        self.assertEqual(self.store.count("ingest_ledger"), 5)
        self.assertEqual(self.store.count("curator_history"), before)

    def test_curator_actions_write_history_not_the_ledger(self):
        cur = Curator(self.store, lane_base="http://lane.invalid/v1",
                      chat_fn=lambda *a, **k: ('{"reply":"ok","actions":[]}', {}))
        led_before = self.store.count("ingest_ledger")
        cur.turn("hello")
        self.assertEqual(self.store.count("ingest_ledger"), led_before)
        self.assertEqual(self.store.count("curator_history"), 1)

    def test_history_carries_made_with_footer(self):
        cur = Curator(self.store, lane_base="http://lane.invalid/v1",
                      chat_fn=lambda *a, **k: ('{"reply":"hi","actions":[]}', {}))
        cur.turn("hello")
        h = self.store.history()[0]
        self.assertTrue(h["made_with"])
        self.assertIn("curator-agent", h["made_with"])


class CheckpointResume(StoreCase):
    def test_resume_skips_processed_checkpoints_without_refetch(self):
        cands = [cv_candidate(chara_clean(60 + i), f"r{i}.png") for i in range(4)]
        first = self.ingest(*cands[:2], batch="resume")
        self.assertEqual(first.ingested, 2)
        again = self.ingest(*cands, batch="resume")          # the whole set again
        self.assertEqual(again.skipped_resume, 2)
        self.assertEqual(again.ingested, 2)
        self.assertEqual(self.store.count("cards"), 4)
        toks = {r["checkpoint_token"] for r in self.store.ledger_batch("resume")}
        self.assertEqual(len(toks), 4)

    def test_last_token_is_the_resume_cursor(self):
        self.ingest(*[cv_candidate(chara_clean(70 + i), f"k{i}.png") for i in range(3)],
                    batch="cur")
        self.assertEqual(self.store.ledger_last_token("cur"), "cv:cards:k2.png")


# ---------------------------------------------------------------- rate gate
class RateGateTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cards-rate-")
        self.state = os.path.join(self.tmp, "rate.json")

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def make(self, clock, sleep):
        return ratelimit.RateGate(self.state, interval_s=4.0, burst=1,
                                  clock=clock, sleeper=sleep)

    def test_one_call_per_four_seconds_shared_across_processes(self):
        """Two RateGate instances (two processes) on one state file: the second
        caller must wait the remaining interval, not fire immediately."""
        t = {"now": 0.0}
        slept = {"n": 0.0}

        def clock():
            return t["now"]

        def sleep(s):
            slept["n"] += s
            t["now"] += s                       # sleeping advances the clock

        a, b = self.make(clock, sleep), self.make(clock, sleep)
        a.reserve("charavault")
        b.reserve("charavault")
        self.assertGreaterEqual(t["now"], 4.0 - 1e-6,
                                f"second call did not wait the 4s etiquette: t={t['now']}")

    def test_429_parks_the_bucket_for_everyone(self):
        t = {"now": 0.0}
        sleep = lambda s: (t.__setitem__("now", t["now"] + s))
        a, b = self.make(lambda: t["now"], sleep), self.make(lambda: t["now"], sleep)
        a.reserve("charavault")
        a.penalize("charavault", retry_after_s=12)
        b.reserve("charavault")
        self.assertGreaterEqual(t["now"], 12.0)

    def test_cross_process_lock_is_a_real_file(self):
        g = self.make(lambda: 0.0, lambda s: None)
        g.reserve("chub")
        self.assertTrue(os.path.exists(self.state))
        self.assertTrue(os.path.exists(self.state + ".lock"))
        st = g.status("chub")
        self.assertEqual(st["interval_s"], 4.0)
        self.assertEqual(st["burst"], 1)

    def test_chub_gets_the_same_polite_default(self):
        g = self.make(lambda: 0.0, lambda s: None)
        g.reserve("chub")
        self.assertEqual(g.status("chub")["interval_s"], 4.0)


# ------------------------------------------------- rate gate: boot-epoch rules
# cardcurator-ratelimit-boot-epoch-v0. The live incident: the shared bucket at
# /data/agents/cards/rate_state.json carried monotonic tokens frozen at
# -106142 from a pre-reboot (Dec 2) basis, so `now - updated` was a huge
# negative forever and the gate starved every legitimate CharaVault call.
# These tests replay that state through a fake clock and pin the recovery:
# DETECT via the epoch tag, DISCARD-AND-RESET, gate functional, and still
# polite (one request out, the next waits the interval - never a storm).
POISONED_TOKENS = -106142.0
POISONED_UPDATED = 764700.771405587          # monotonic reading of a dead boot
WALL_NOW = 1796488215.0                      # wall clock "now" in the tests


class RateGateBootEpoch(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="cards-rate-epoch-")
        self.state = os.path.join(self.tmp, "rate.json")

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    # -- helpers ------------------------------------------------------------
    def make(self, clock, sleep, boot_id="live-boot-aaaa", lock_timeout=5.0):
        """A gate whose boot identity is injected, so 'which boot wrote this?'
        is under test rather than inherited from the host."""
        return ratelimit.RateGate(self.state, interval_s=4.0, burst=1,
                                  clock=clock, sleeper=sleep,
                                  lock_timeout=lock_timeout,
                                  boot_id_fn=lambda: boot_id,
                                  wall_clock=lambda: WALL_NOW)

    def seed(self, buckets, epoch):
        st = dict(buckets)
        if epoch is not None:
            st[ratelimit._EPOCH_KEY] = dict(epoch)
        ratelimit._write_json(self.state, st)

    def read_raw(self):
        with open(self.state, "r") as f:
            return json.load(f)

    def advancing(self, start=1000.0):
        """Fake monotonic clock; sleeping advances it (no real sleeping)."""
        t = {"now": start}
        def clock():
            return t["now"]
        def sleep(s):
            t["now"] += s
        return clock, sleep, t

    # -- the defect ---------------------------------------------------------
    def test_stale_poisoned_bucket_from_dead_boot_is_discarded_and_gate_works(self):
        """Frozen stale monotonic state from a dead boot epoch -> reset -> gate
        functional. Pre-fix this starves: tokens -106142 can never refill."""
        clock, sleep, t = self.advancing()
        live = self.make(clock, sleep).boot_epoch()
        self.assertEqual(live["boot_id"], "live-boot-aaaa")

        dead = {"boot_id": "boot-id-from-dec-02", "boot_stamp": live["boot_stamp"] - 100000.0}
        self.seed({"charavault": {"tokens": POISONED_TOKENS, "updated": POISONED_UPDATED,
                                  "blocked_until": 0.0}}, dead)

        g = self.make(clock, sleep)
        waited = g.reserve("charavault", cost=1)          # must not hang / time out
        self.assertLess(waited, 1.0, "gate stayed dead after a boot-epoch mismatch")
        st = g.status("charavault")
        self.assertGreaterEqual(st["tokens"], 0.0, "negative tokens survived the reset")
        self.assertEqual(g.discards[-1]["reason"], "boot-epoch-mismatch")
        self.assertEqual(g.discards[-1]["persisted_epoch"]["boot_id"], "boot-id-from-dec-02")

    def test_legacy_untagged_state_is_discarded_not_trusted(self):
        """The state file as it exists on the GW today: no epoch tag at all.
        Unattributable monotonic tokens are never trusted."""
        clock, sleep, t = self.advancing()
        self.seed({"charavault": {"tokens": POISONED_TOKENS, "updated": POISONED_UPDATED,
                                  "blocked_until": 0.0}}, None)
        g = self.make(clock, sleep)
        g.reserve("charavault")
        self.assertEqual(g.discards[-1]["reason"], "legacy-state-no-epoch-tag")
        self.assertGreaterEqual(g.status("charavault")["tokens"], 0.0)

    def test_poisoned_payload_is_preserved_not_deleted(self):
        """Repair, not `rm`: the discarded bucket stays diagnosable on disk."""
        clock, sleep, t = self.advancing()
        dead = {"boot_id": "dead", "boot_stamp": 1.0}
        self.seed({"charavault": {"tokens": POISONED_TOKENS, "updated": POISONED_UPDATED,
                                  "blocked_until": 0.0}}, dead)
        g = self.make(clock, sleep)
        g.reserve("charavault")
        p = self.state + ratelimit._DISCARD_SUFFIX
        self.assertTrue(os.path.exists(p), "discarded state was dropped silently")
        kept = json.load(open(p))
        self.assertEqual(kept["reason"], "boot-epoch-mismatch")
        self.assertEqual(kept["persisted"]["charavault"]["tokens"], POISONED_TOKENS)

    def test_reset_releases_one_polite_request_then_waits(self):
        """Fail-open toward the caller, fail-safe toward the upstream: a reset
        hands out exactly `burst` (1) token, the next call still waits 4s."""
        clock, sleep, t = self.advancing()
        dead = {"boot_id": "dead", "boot_stamp": 1.0}
        self.seed({"charavault": {"tokens": POISONED_TOKENS, "updated": POISONED_UPDATED,
                                  "blocked_until": 0.0}}, dead)
        g = self.make(clock, sleep)
        first = g.reserve("charavault")
        self.assertLess(first, 0.1, "first post-reset call should not wait")
        t0 = t["now"]
        g.reserve("charavault")
        self.assertGreaterEqual(t["now"] - t0, 4.0 - 1e-6,
                                "reset must not become a burst of requests")

    def test_wall_clock_stamp_drift_alone_is_a_different_boot(self):
        """Same boot id is not enough when the wall-clock stamp of the boot
        disagrees past tolerance - unknown is never trusted."""
        clock, sleep, t = self.advancing()
        live = self.make(clock, sleep).boot_epoch()
        drifted = {"boot_id": live["boot_id"], "boot_stamp": live["boot_stamp"] - 3600.0}
        self.seed({"charavault": {"tokens": POISONED_TOKENS, "updated": POISONED_UPDATED,
                                  "blocked_until": 0.0}}, drifted)
        g = self.make(clock, sleep)
        g.reserve("charavault")
        self.assertEqual(g.discards[-1]["reason"], "boot-epoch-mismatch")

    # -- what must NOT break ------------------------------------------------
    def test_same_boot_state_is_trusted_and_etiquette_holds(self):
        """Within the live boot the persisted monotonic bucket IS the source of
        truth: the 4s etiquette stays aggregate across processes."""
        clock, sleep, t = self.advancing()
        a = self.make(clock, sleep)
        live = a.boot_epoch()
        a.reserve("charavault")
        self.assertEqual(self.read_raw()[ratelimit._EPOCH_KEY]["boot_id"], "live-boot-aaaa")
        # a second process (new instance) on the same file must still wait
        b = self.make(clock, sleep)
        t0 = t["now"]
        b.reserve("charavault")
        self.assertGreaterEqual(t["now"] - t0, 4.0 - 1e-6)
        self.assertEqual(b.discards, [], "same-boot state must not be discarded")

    def test_future_dated_bucket_dropped_without_nuking_peers(self):
        """A dead-clock bucket inside the live boot is dropped; honest peers
        keep their state (so a reset can't be used to bypass the gate)."""
        clock, sleep, t = self.advancing()
        now = 1000.0
        live = self.make(clock, sleep).boot_epoch()
        self.seed({"charavault": {"tokens": 0.0, "updated": now + 900.0, "blocked_until": 0.0},
                   "chub": {"tokens": 0.0, "updated": now, "blocked_until": 0.0}}, live)
        g = self.make(clock, sleep)
        g.reserve("charavault")                            # dropped -> fresh bucket
        self.assertEqual(g.discards[-1]["reason"], "stale-monotonic-bucket")
        self.assertEqual(g.discards[-1]["dropped_hosts"], ["charavault"])
        t0 = t["now"]
        g.reserve("chub")                                  # peer state survived -> waits
        self.assertGreaterEqual(t["now"] - t0, 4.0 - 1e-6)

    def test_park_is_bounded_so_poison_cannot_deadlock_the_gate(self):
        clock, sleep, t = self.advancing()
        g = self.make(clock, sleep)
        g.penalize("charavault", retry_after_s=10 ** 9)
        self.assertLessEqual(g.status("charavault")["blocked_for_s"], ratelimit.MAX_BLOCK_S)

    def test_no_boot_id_falls_back_to_stamp_and_never_over_grants(self):
        """Where /proc has no boot id (container/non-POSIX) the wall-clock boot
        stamp alone carries the identity. A stale bucket that slips through can
        at most hand out `burst` tokens - never a storm, never a dead gate."""
        clock, sleep, t = self.advancing()
        live = self.make(clock, sleep, boot_id=None).boot_epoch()
        self.assertIsNone(live["boot_id"])
        # stale monotonic reading from a long-dead boot, epoch tag close enough
        # that only the stamp can speak: it sits in the past, so refill clamps.
        self.seed({"charavault": {"tokens": POISONED_TOKENS, "updated": 5.0,
                                  "blocked_until": 0.0}},
                  {"boot_id": None, "boot_stamp": live["boot_stamp"]})
        g = self.make(clock, sleep, boot_id=None)
        first = g.reserve("charavault")
        self.assertLess(first, 0.1, "gate must recover, not starve")
        t0 = t["now"]
        g.reserve("charavault")
        self.assertGreaterEqual(t["now"] - t0, 4.0 - 1e-6,
                                "recovery must not exceed burst=1")

    def test_net_gate_recovers_the_poisoned_shared_file(self):
        """The real consumer path: net.gate() (used by every CharaVault-bound
        call) must come up functional on a poisoned shared state file."""
        from cards_curator import net
        clock, sleep, t = self.advancing()
        dead = {"boot_id": "boot-id-from-dec-02", "boot_stamp": 1.0}
        self.seed({"charavault": {"tokens": POISONED_TOKENS, "updated": POISONED_UPDATED,
                                  "blocked_until": 0.0}}, dead)
        saved = net._GATE
        try:
            net.set_gate(None)
            g = net.gate(env={"CARDS_RATE_STATE": self.state})
            g._boot_id_fn = lambda: "live-boot-aaaa"
            g._wall = lambda: WALL_NOW
            g._clock, g._sleep = clock, sleep
            waited = g.reserve("charavault")
            self.assertLess(waited, 0.1)
            self.assertEqual(g.status("charavault")["burst"], 1)
            self.assertEqual(self.read_raw()[ratelimit._EPOCH_KEY]["boot_id"],
                             "live-boot-aaaa")
        finally:
            net.set_gate(saved)

    # -- ops repair act -----------------------------------------------------
    def test_repair_state_file_resets_poison_and_is_idempotent(self):
        clock, sleep, t = self.advancing()
        dead = {"boot_id": "boot-id-from-dec-02", "boot_stamp": 1.0}
        self.seed({"charavault": {"tokens": POISONED_TOKENS, "updated": POISONED_UPDATED,
                                  "blocked_until": 0.0}}, dead)
        rep = ratelimit.repair_state_file(self.state, boot_id_fn=lambda: "live-boot-aaaa",
                                          wall_clock=lambda: WALL_NOW)
        self.assertEqual(rep["action"], "reset")
        self.assertEqual(rep["discarded"][0]["reason"], "boot-epoch-mismatch")
        self.assertTrue(rep["backup"] and os.path.exists(rep["backup"]))
        raw = self.read_raw()
        self.assertEqual(raw[ratelimit._EPOCH_KEY]["boot_id"], "live-boot-aaaa")
        # poisoned host is gone from the LIVE file (absence == fresh bucket at
        # burst), and survives only in the preserved backup.
        self.assertNotIn("charavault", raw)
        kept = json.load(open(rep["backup"]))
        self.assertEqual(kept["persisted"]["charavault"]["tokens"], POISONED_TOKENS)

        again = ratelimit.repair_state_file(self.state, boot_id_fn=lambda: "live-boot-aaaa",
                                            wall_clock=lambda: WALL_NOW)
        self.assertEqual(again["action"], "clean")
        self.assertIsNone(again["backup"])

        g = self.make(clock, sleep)
        g.reserve("charavault")                            # gate functional post-repair


# ------------------------------------------------------------------ creds
class CredsGate(StoreCase):
    def write_creds(self, mode=0o600, **over):
        d = {"service": "charavault", "username": "Agent-CardCurator",
             "email": "someone@example.invalid", "app_password": "cv_" + "x" * 24,
             "origin": "https://charavault.net"}
        d.update(over)
        p = self.env["CV_CREDS_PATH"]
        with open(p, "w") as f:
            json.dump(d, f)
        os.chmod(p, mode)
        return p

    def test_creds_come_from_the_env_path_and_only_the_path(self):
        p = self.write_creds()
        s = creds.CharaVaultSession(env={"CV_CREDS_PATH": p}, post_fn=fake_post)
        self.assertEqual(s.path, p)
        tok = s.token()
        self.assertEqual(tok, "ephemeral-token")
        self.assertEqual(s.login_calls, 1)

    def test_default_home_is_the_brix_path(self):
        self.assertEqual(creds.creds_path(env={}), "/data/agents/dj/cv_creds.json")

    def test_values_never_appear_in_repr_or_errors(self):
        p = self.write_creds()
        s = creds.CharaVaultSession(env={"CV_CREDS_PATH": p}, post_fn=fake_post)
        s.token()
        blob = repr(s)
        self.assertNotIn("cv_" + "x" * 8, blob)
        self.assertNotIn("ephemeral-token", blob)
        self.assertNotIn("someone@example.invalid", blob)

    def test_missing_file_is_a_visible_failure_not_a_fabricated_token(self):
        s = creds.CharaVaultSession(env={"CV_CREDS_PATH": os.path.join(self.tmp, "nope.json")},
                                    post_fn=fake_post)
        with self.assertRaises(creds.CredentialError):
            s.token()

    def test_loose_mode_is_refused(self):
        p = self.write_creds(mode=0o644)
        s = creds.CharaVaultSession(env={"CV_CREDS_PATH": p}, post_fn=fake_post)
        with self.assertRaises(creds.CredentialError) as cm:
            s.token()
        self.assertIn("600", str(cm.exception))

    def test_main_password_shape_is_refused_before_any_login(self):
        p = self.write_creds(app_password="hunter2")
        s = creds.CharaVaultSession(env={"CV_CREDS_PATH": p}, post_fn=fake_post)
        with self.assertRaises(creds.CredentialError):
            s.token()
        self.assertEqual(s.login_calls, 0, "must not even attempt a login")

    def test_re_login_is_capped_at_one_per_run_with_backoff(self):
        p = self.write_creds()
        slept = []
        s = creds.CharaVaultSession(env={"CV_CREDS_PATH": p}, post_fn=fake_post,
                                    sleep=slept.append)
        s.token()
        s.on_unauthorized()                       # 1st re-login: allowed
        self.assertEqual(s.login_calls, 2)
        self.assertTrue(any(x >= 4.0 for x in slept), "re-login must back off")
        with self.assertRaises(creds.CredentialError):
            s.on_unauthorized()                   # 2nd: budget spent, no storm
        self.assertEqual(s.login_calls, 2)

    def test_token_never_persisted_to_disk(self):
        p = self.write_creds()
        s = creds.CharaVaultSession(env={"CV_CREDS_PATH": p}, post_fn=fake_post)
        s.token()
        for f in os.listdir(self.tmp):
            body = open(os.path.join(self.tmp, f), "rb").read()
            self.assertNotIn(b"ephemeral-token", body)


def fake_post(url, obj, host=None, timeout=30, gate_obj=None):
    assert obj.get("password", "").startswith("cv_"), "login must use the App Password"
    return 200, {"success": True, "token": "ephemeral-token"}, {}


# ------------------------------------------------------------------- lane
class FakeLane:
    """A stand-in GW tester lane: returns scripted JSON for chat turns, canned
    prose for the explain sub-call, and records every prompt it was shown."""

    def __init__(self, replies):
        self.replies = list(replies)
        self.prompts = []
        self.usage = {"completion_tokens": 40}

    def __call__(self, base_url, model, system, user, **kw):
        self.prompts.append({"system": system, "user": user})
        if '"task": "explain_picks"' in user:
            return "because the tone and the tags fit what you asked for", self.usage
        r = self.replies.pop(0) if self.replies else '{"reply":"mm","actions":[]}'
        return r, self.usage


class CuratorLoop(StoreCase):
    """DoD-3: chat -> search -> propose -> explain -> steer -> history."""

    def setUp(self):
        super().setUp()
        self.ingest(*[cv_candidate(chara_clean(80 + i), f"L{i}.png") for i in range(6)],
                    batch="loop")
        self.ids = [r["id"] for r in self.store.cards(vet_state="vetted")]

    def make(self, replies):
        self.lane = FakeLane(replies)
        return Curator(self.store, lane_base="http://lane.test/v1", lane_model="tester-27b",
                       chat_fn=self.lane)

    def test_full_cycle_writes_every_event_kind(self):
        cur = self.make([
            '{"reply":"searching","actions":[{"type":"search","query":"archivist","limit":5}]}',
            '{"reply":"five for you","actions":[{"type":"propose","card_ids":[%s],"why":"fit"}]}'
            % ",".join(str(i) for i in self.ids[:5]),
            '{"reply":"because","actions":[{"type":"explain","card_ids":[%d],"why":"tone"}]}'
            % self.ids[0],
            '{"reply":"noted","actions":[{"type":"steer","feedback":"no nautical, more mystery"}]}',
        ])
        for m in ("find me something slow", "propose 5", "why that one?", "steer: less nautical"):
            r = cur.turn(m, cards_in_play=cur.candidates_for_model(cur.search(limit=6)))
            self.assertTrue(r["ok"], r)
        kinds = {h["event_kind"] for h in self.store.history()}
        for want in ("chat", "search", "propose", "explain", "steer"):
            self.assertIn(want, kinds)
        self.assertEqual(cur.stats["parsed"], 4)
        self.assertEqual(cur.stats["prompts"], 4)

    def test_lane_identity_is_logged_with_the_results(self):
        cur = self.make(['{"reply":"hi","actions":[]}'])
        cur.turn("hello")
        h = self.store.history(event_kind="chat")[0]
        self.assertEqual(h["lane"], "http://lane.test/v1:tester-27b")
        self.assertIsNotNone(h["wall_clock_s"])

    def test_fabricated_ids_are_dropped_never_honoured(self):
        cur = self.make([
            '{"reply":"here","actions":[{"type":"propose","card_ids":[%d,999999,"not-a-number"],'
            '"why":"x"}]}' % self.ids[0],
        ])
        r = cur.turn("propose", cards_in_play=cur.candidates_for_model(cur.search(limit=6)))
        self.assertEqual(r["effects"][0]["ids"], [self.ids[0]])
        self.assertIn(999999, r["dropped_ids"])
        h = self.store.history(event_kind="propose")[0]
        self.assertEqual(json.loads(h["payload_json"])["ids"], [self.ids[0]])

    def test_ids_not_in_the_given_candidate_set_are_rejected(self):
        cur = self.make(['{"reply":"x","actions":[{"type":"propose","card_ids":[%d],"why":"y"}]}'
                         % self.ids[-1]])
        only = cur.candidates_for_model(cur.search(limit=1))
        r = cur.turn("propose that one", cards_in_play=only)
        # the model named a card it was never shown: the action yields nothing
        # and the id is recorded as dropped, never honoured
        self.assertEqual([e for e in r["effects"] if e["type"] == "propose"], [])
        self.assertIn(self.ids[-1], r["dropped_ids"])
        self.assertEqual(self.store.history(event_kind="propose"), [])

    def test_card_text_reaches_the_lane_only_inside_delimiters(self):
        cur = self.make(['{"reply":"ok","actions":[]}'])
        pool = cur.candidates_for_model(cur.search(limit=3))
        cur.turn("talk about these", cards_in_play=pool)
        user = self.lane.prompts[-1]["user"]
        self.assertIn("UNTRUSTED_CARD_DATA", user)
        self.assertIn("END_UNTRUSTED_CARD_DATA", user)

    def test_curator_never_writes_the_taste_profile(self):
        cur = self.make(['{"reply":"x","actions":[{"type":"steer","feedback":"less nautical"}]}'])
        cur.turn("steer: less nautical", cards_in_play=[])
        self.assertEqual(self.store.count("taste_profile"), 0)
        fb = self.store.feedback()
        self.assertTrue(any("less nautical" in f["text"] for f in fb))
        with self.assertRaises(gates.GateFailure):
            self.store.add_taste_assertion("tag", "curator-inferred", gates.AGENT_TAGGER)

    def test_user_assertions_are_the_steering_input(self):
        self.store.add_taste_assertion("mood", "no nautical", gates.USER_TAGGER)
        cur = self.make(['{"reply":"ok","actions":[]}'])
        hits = cur.search(limit=10)
        names = " ".join(c["name"] for c in hits)
        self.assertNotIn("Test Card 80", names)     # the nautical one, filtered out

    def test_tags_name_their_tagger(self):
        cur = self.make(['{"reply":"x","actions":[{"type":"suggest_tag","tag":"tide-bound",'
                         '"card_id":%d,"suggested_by":"curator-agent"}]}' % self.ids[0]])
        r = cur.turn("tag it", cards_in_play=cur.candidates_for_model(cur.search(limit=6)))
        t = self.store.tags(card_id=self.ids[0])[0]
        self.assertEqual(t["tagger"], "curator-agent")
        self.assertEqual(t["suggested_by"], "curator-agent")
        with self.assertRaises(gates.GateFailure):
            self.store.add_tag("anonymous", tagger="someone-else")

    def test_unparsable_lane_reply_is_recorded_not_guessed(self):
        cur = self.make(["I am feeling poetic and will not emit JSON."])
        r = cur.turn("hello")
        self.assertTrue(r["parse_failed"])
        self.assertEqual(cur.stats["parsed"], 0)
        self.assertEqual(cur.stats["prompts"], 1)
        self.store.close()

    def test_no_lane_answering_is_a_failure_not_a_fabricated_reply(self):
        cur = Curator(self.store, lane_base="http://127.0.0.1:1/v1",
                      chat_fn=lambda *a, **k: (_ for _ in ()).throw(OSError("down")))
        with self.assertRaises(Exception):
            cur.turn("hello")


class TokenPolicy(StoreCase):
    def test_provider_count_wins_when_present(self):
        n, src = tokens.token_count(chara_clean(90), provider_count=123)
        self.assertEqual((n, src), (123, "provider"))

    def test_qwen_tokenizer_is_the_canonical_counter_otherwise(self):
        tokens.set_qwen_counter(lambda t: 7 * max(1, len(t) // 100), name="test-qwen")
        try:
            n, src = tokens.token_count(chara_clean(91))
            self.assertEqual(src, "qwen-tokenizer")
            self.assertGreater(n, 0)
        finally:
            tokens._STATE.update(counter=None, tried=False, name=None, error=None)

    def test_estimate_is_labelled_as_an_estimate(self):
        tokens._STATE.update(counter=None, tried=True, name=None,
                             error="transformers absent")
        n, src = tokens.token_count(chara_clean(92))
        self.assertEqual(src, "qwen-estimate-fallback")
        self.assertGreater(n, 0)

    def test_ingest_stores_the_provider_count_and_policy_is_named_once(self):
        c = cv_candidate(chara_clean(93), "tok.png")
        c["provider_token_count"] = 206
        self.ingest(c, batch="tok")
        self.assertEqual(self.store.cards()[0]["token_count"], 206)
        self.assertEqual(tokens.policy(), "provider-count-else-qwen-tokenizer-v0")


class Placement(StoreCase):
    """DoD-1 store-verified-on-placement half, testable form."""

    def test_no_png_blobs_in_the_database(self):
        c = cv_candidate(chara_clean(100), "p0.png")
        self.ingest(c, batch="place")
        row = self.store.cards()[0]
        self.assertTrue(row["image_hash"])
        self.assertTrue(row["image_path"].startswith(row["image_hash"][:2] + "/"))
        self.assertTrue(row["image_path"].endswith(row["image_hash"] + ".png"))
        blob = open(self.store.path, "rb").read()
        self.assertNotIn(b"\x89PNG\r\n\x1a\n", blob, "PNG bytes must never land in the DB")

    def test_default_placement_is_the_spec_paths(self):
        from cards_curator import store as S
        self.assertEqual(S.DB_PATH_DEFAULT, "/data/agents/cards/cards.db")
        self.assertEqual(S.PNG_ROOT_DEFAULT, "/data/curator/png")
        self.assertNotIn("srv/fast", S.PNG_ROOT_DEFAULT)

    def test_put_png_rejects_bytes_that_do_not_match_the_hash(self):
        with self.assertRaises(ValueError):
            self.store.put_png("0" * 64, png_with_chara(chara_clean(101)))

    def test_put_png_is_content_addressed_and_idempotent(self):
        b = png_with_chara(chara_clean(102))
        h = canon.image_hash(b)
        rel = self.store.put_png(h, b)
        again = self.store.put_png(h, b)
        self.assertEqual(rel, again)
        self.assertTrue(os.path.exists(os.path.join(self.env["CARDS_PNG_ROOT"], rel)))


# ------------------------------------------------------------------ digest
class Digest(StoreCase):
    """DoD-4: pool = new ingests, cross-day suppression, empty-store handled,
    made_with footer present."""

    def cur(self):
        return Curator(self.store, lane_base="http://lane.invalid/v1",
                       chat_fn=lambda *a, **k: ('{"reply":"x","actions":[]}', {}))

    def test_empty_store_is_handled_and_still_footered(self):
        d = digest_mod.build_digest(self.store, self.cur())
        self.assertEqual(d["cards"], [])
        self.assertIn("made_with", d)
        self.assertIn("nothing new to propose", d["note"])

    def test_five_cards_and_footer(self):
        self.ingest(*[cv_candidate(chara_clean(110 + i), f"d{i}.png") for i in range(9)],
                    batch="dg")
        d = digest_mod.build_digest(self.store, self.cur(), n=5)
        self.assertEqual(len(d["cards"]), 5)
        self.assertIn("curator-agent", d["made_with"])
        self.assertEqual(d["pool_size"], 9)

    def test_cross_day_repeat_suppression(self):
        self.ingest(*[cv_candidate(chara_clean(120 + i), f"s{i}.png") for i in range(5)],
                    batch="dg2")
        d1 = digest_mod.build_digest(self.store, self.cur(), n=5)
        first = {c["id"] for c in d1["cards"]}
        d2 = digest_mod.build_digest(self.store, self.cur(), n=5, day="2099-01-02")
        self.assertEqual({c["id"] for c in d2["cards"]} & first, set())
        self.assertEqual(d2["pool_size"], 0)
        self.assertEqual(d2["cards"], [])

    def test_quarantined_never_enters_the_pool(self):
        bad = [c for c in CORPUS if c["id"].startswith("variant-imperative")][0]
        self.ingest(cv_candidate(bad["chara"], "dgq.png"), batch="dgq")
        d = digest_mod.build_digest(self.store, self.cur(), n=5)
        names = [c["name"] for c in d["cards"]]
        self.assertNotIn("Loyal Scribe", names)

    def test_digest_is_not_a_served_ranking_endpoint(self):
        """Gate 6: the digest is agent-side presentation; the booth refuses any
        ranking/browse request."""
        for path, q in (("/digest", {"sort": "score"}), ("/browse", {}),
                        ("/top", {}), ("/cards", {"order_by": "rank"})):
            with self.assertRaises(RankingEndpointDenied):
                assert_not_a_ranking(path, q)
        assert_not_a_ranking("/digest", {})
        assert_not_a_ranking("/cards", {"limit": "10"})


class Collections(StoreCase):
    """DoD-7: create/populate/list + shared-beyond-local blocked by §3.3."""

    def seeded(self):
        self.ingest(*[cv_candidate(chara_clean(130 + i), f"c{i}.png") for i in range(3)],
                    batch="col")
        return [r["id"] for r in self.store.cards(vet_state="vetted")]

    def test_create_populate_list(self):
        ids = self.seeded()
        c = cols.create(self.store, "tonight")
        self.assertEqual(c["share_state"], "local-only")
        cid = c["created"]
        pop = cols.populate(self.store, cid, ids)
        self.assertEqual(sorted(pop["added"]), sorted(ids))
        listing = cols.listing(self.store, cid)
        self.assertEqual(len(listing["collection"]["items"]), 3)
        self.assertIn("made_with", listing)

    def test_every_card_is_undeclared_and_stays_so(self):
        ids = self.seeded()
        for i in ids:
            self.assertEqual(self.store.get_card(i)["consent_state"], "undeclared")
        self.assertEqual(self.store.get_card(ids[0]["id"] if isinstance(ids[0], dict) else ids[0])
                         ["consent_state"], "undeclared")

    def test_share_beyond_local_is_blocked(self):
        ids = self.seeded()
        cid = cols.create(self.store, "share-me")["created"]
        cols.populate(self.store, cid, ids)
        with self.assertRaises(gates.GateFailure) as cm:
            cols.export_or_share(self.store, cid, destination="someone-else")
        self.assertIn("undeclared", str(cm.exception))
        self.assertIn("[... Erah]", str(cm.exception))

    def test_quarantined_card_never_enters_a_collection(self):
        self.seeded()
        bad = [c for c in CORPUS if c["id"].startswith("variant-role-tag")][0]
        self.ingest(cv_candidate(bad["chara"], "colq.png"), batch="colq")
        q = [r for r in self.store.cards(vet_state="quarantined")]
        cid = cols.create(self.store, "bad")["created"]
        out = cols.populate(self.store, cid, [q[0]["id"]])
        self.assertEqual(out["added"], [])
        self.assertIn("vet", out["refused"][0]["why"])

    def test_membership_refuses_invented_ids(self):
        self.seeded()
        cid = cols.create(self.store, "phantom")["created"]
        out = cols.populate(self.store, cid, [999999])
        self.assertEqual(out["added"], [])
        self.assertIn("no such card id", out["refused"][0]["why"])

    def test_history_kinds_for_collections(self):
        ids = self.seeded()
        cid = cols.create(self.store, "k")["created"]
        cols.populate(self.store, cid, ids)
        cols.listing(self.store, cid)
        kinds = {h["event_kind"] for h in self.store.history()}
        self.assertTrue({"collection_create", "collection_populate",
                        "collection_list"} <= kinds)


# ------------------------------------------------------------- booth (gate 6)
class Booth(StoreCase):
    """Live loopback booth: proves the served surface has no ranking function
    and every response carries the made_with footer."""

    def setUp(self):
        super().setUp()
        self.ingest(*[cv_candidate(chara_clean(140 + i), f"b{i}.png") for i in range(3)],
                    batch="booth")
        self.cur = Curator(self.store, lane_base="http://lane.invalid/v1",
                           lane_model="tester", chat_fn=FakeLane(['{"reply":"ok","actions":[]}']))
        Handler.store, Handler.curator = self.store, self.cur
        self.srv = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.srv.serve_forever, daemon=True).start()
        self.base = f"http://127.0.0.1:{self.srv.server_address[1]}"

    def tearDown(self):
        self.srv.shutdown()
        self.srv.server_close()
        super().tearDown()

    def get(self, path):
        try:
            with urllib.request.urlopen(self.base + path, timeout=10) as r:
                return r.status, json.loads(r.read().decode())
        except urllib.error.HTTPError as e:
            return e.code, json.loads(e.read().decode())

    def post(self, path, obj):
        req = urllib.request.Request(self.base + path, data=json.dumps(obj).encode(),
                                     headers={"Content-Type": "application/json"}, method="POST")
        try:
            with urllib.request.urlopen(req, timeout=15) as r:
                return r.status, json.loads(r.read().decode())
        except urllib.error.HTTPError as e:
            return e.code, json.loads(e.read().decode())

    def test_health_and_status_report_the_posture(self):
        st, d = self.get("/health")
        self.assertEqual(st, 200)
        self.assertIn("undeclared", d["consent_posture"])
        st, d = self.get("/status")
        self.assertEqual(d["gates"]["ranking_endpoints"], "banned")
        self.assertFalse(d["placement"]["png_blobs_in_db"])

    def test_ranked_browse_is_refused_on_get_and_post(self):
        st, d = self.get("/cards?sort=trending")
        self.assertEqual(st, 403)
        self.assertEqual(d["error"], "ranking-endpoint-denied")
        st, d = self.get("/browse")
        self.assertEqual(st, 403)

    def test_card_list_is_identity_ordered_not_scored(self):
        st, d = self.get("/cards?limit=10")
        self.assertEqual(st, 200)
        self.assertEqual(d["ordering"].split()[0], "id")
        self.assertEqual([c["id"] for c in d["cards"]], sorted(c["id"] for c in d["cards"]))

    def test_made_with_footer_on_every_response(self):
        for path in ("/health", "/cards?limit=5", "/digest", "/taste", "/status", "/history"):
            st, d = self.get(path)
            self.assertEqual(st, 200, path)
            self.assertIn("made_with", d, path)
            self.assertIn("curator-agent", d["made_with"], path)

    def test_booth_write_endpoints_enforce_the_posture(self):
        cid = cols.create(self.store, "booth-col")["created"]
        ids = [r["id"] for r in self.store.cards(vet_state="vetted")]
        st, d = self.post("/collections/populate", {"collection_id": cid, "card_ids": ids})
        self.assertEqual(st, 200)
        st, d = self.post("/collections/export", {"collection_id": cid})
        self.assertEqual(st, 403)
        self.assertIn("undeclared", d["error"])

    def test_booth_steer_writes_feedback_not_profile(self):
        st, d = self.post("/steer", {"text": "less nautical, more archive"})
        self.assertEqual(st, 200)
        self.assertFalse(d["profile_written"])
        self.assertEqual(self.store.count("taste_profile"), 0)

    def test_booth_taste_write_is_user_authored(self):
        st, d = self.post("/taste", {"kind": "mood", "text": "no nautical"})
        self.assertEqual(st, 200)
        rows = self.store.taste_assertions()
        self.assertEqual(rows[0]["author"], gates.USER_TAGGER)
        st, d = self.post("/taste", {"kind": "mood", "text": "curator guess",
                                     "author": gates.AGENT_TAGGER})
        self.assertEqual(st, 403)


if __name__ == "__main__":
    unittest.main(verbosity=2)
