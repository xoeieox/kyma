"""Tests for the starting compiler. Run: python3 -m unittest scripts/agent_compile/test_compile.py"""
import json
import shutil
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import compile as c  # noqa: E402

FIX = HERE / "fixtures"


def files(d: Path) -> dict:
    return {p.name: p.read_bytes() for p in sorted(d.iterdir())}


class Compile(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def run_it(self, *args):
        out = self.tmp / f"out{len(list(self.tmp.iterdir()))}"
        c.main([*map(str, args), "-o", str(out)])
        return out

    def test_both_sources_match_the_fixtures_byte_for_byte(self):
        self.assertEqual(files(self.run_it("folder", FIX / "plain-agent")), files(FIX / "expected" / "plain-agent"))
        self.assertEqual(files(self.run_it("letta", FIX / "sample.af", "--with-history")), files(FIX / "expected" / "letta"))

    def test_the_same_stores_compile_to_the_same_bytes(self):
        a, b = self.run_it("folder", FIX / "plain-agent"), self.run_it("folder", FIX / "plain-agent")
        self.assertEqual(files(a), files(b))

    def test_notes_about_the_person_never_reach_the_package(self):
        src = self.tmp / "agent"
        shutil.copytree(FIX / "plain-agent", src)
        before = json.loads((self.run_it("folder", src) / "package.json").read_text())["rev"]
        (src / "user" / "notes.md").write_text("Changed, and still private.")
        after_dir = self.run_it("folder", src)
        self.assertEqual(json.loads((after_dir / "package.json").read_text())["rev"], before)
        blob = b"".join(files(after_dir).values())
        self.assertNotIn(b"private", blob)
        letta = b"".join(files(self.run_it("letta", FIX / "sample.af", "--with-history")).values())
        for secret in (b"stays here", b"API_KEY", b"source_code", b"helpful agent"):
            self.assertNotIn(secret, letta)

    def test_a_changed_memory_is_a_new_rev(self):
        src = self.tmp / "agent"
        shutil.copytree(FIX / "plain-agent", src)
        r1 = json.loads((self.run_it("folder", src) / "package.json").read_text())["rev"]
        (src / "memory" / "the-north-road.md").write_text("The north road is open again.")
        r2 = json.loads((self.run_it("folder", src) / "package.json").read_text())["rev"]
        self.assertNotEqual(r1, r2)

    def test_the_card_carries_the_stamp_the_hold_and_loop_back_ids(self):
        card = json.loads((FIX / "expected" / "plain-agent" / "wren-calder.card.json").read_text())["data"]
        k = card["extensions"]["kyma"]
        self.assertEqual(k["source"]["agent_id"], "example-wren-01")
        self.assertEqual(card["character_version"], k["source"]["rev"])
        self.assertTrue(k["retained_state"].startswith("Sitting cross-legged"))
        duel = [e for e in card["character_book"]["entries"] if e["comment"] == "The duel at the ford"][0]
        self.assertEqual(duel["extensions"]["kyma"]["from"]["session"], "7f0c1d2e-0000-4000-8000-000000000001")
        self.assertEqual(len(card["alternate_greetings"]), 1)
        self.assertNotIn("compiled_at", k["source"])

    def test_history_only_when_asked(self):
        self.assertFalse(any(n.endswith(".jsonl") for n in files(self.run_it("folder", FIX / "plain-agent"))))
        self.assertTrue(any(n.endswith(".jsonl") for n in files(self.run_it("folder", FIX / "plain-agent", "--with-history"))))


if __name__ == "__main__":
    unittest.main()
