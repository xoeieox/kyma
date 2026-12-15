"""Tokenization policy (spec §3, pinned once so it cannot drift).

    token_count = provider token-count when present,
                  else the Qwen tokenizer as the canonical counter.

The counter is injectable: `set_qwen_counter(fn)` lets a test (or a host with
transformers installed) supply the real Qwen tokenizer. When no tokenizer is
loadable we fall back to a DETERMINISTIC estimate and label it honestly in
`token_count_source` - we never let an estimate masquerade as a tokenizer count.

Sources recorded: 'provider' | 'qwen-tokenizer' | 'qwen-estimate-fallback'.
"""
import math
import re

_POLICY = "provider-count-else-qwen-tokenizer-v0"

_STATE = {"counter": None, "tried": False, "name": None, "error": None}

_TEXT_FIELDS = ("name", "description", "first_mes", "personality", "scenario", "mes_example")


def set_qwen_counter(fn, name="injected"):
    """Test/deployment seam: fn(text) -> int token count."""
    _STATE.update(counter=fn, tried=True, name=name, error=None)


def _load_qwen():
    """Try to load the canonical Qwen tokenizer once per process."""
    if _STATE["tried"]:
        return _STATE["counter"]
    _STATE["tried"] = True
    try:
        import os
        from transformers import AutoTokenizer        # noqa: F401
        name = os.environ.get("CARDS_QWEN_TOKENIZER", "Qwen/Qwen2.5-7B-Instruct")
        tok = AutoTokenizer.from_pretrained(name)
        _STATE["counter"] = lambda t, _t=tok: len(_t.encode(t, add_special_tokens=False))
        _STATE["name"] = name
    except Exception as e:                             # pragma: no cover
        _STATE["error"] = f"{type(e).__name__}: {e}"
        _STATE["counter"] = None
    return _STATE["counter"]


def _estimate(text):
    """Deterministic fallback: ~4 chars/token for latin text, with CJK counted
    per character. Deliberately boring and reproducible - it is labelled as an
    estimate wherever it is stored."""
    if not text:
        return 0
    cjk = sum(1 for ch in text if ord(ch) > 0x2E7F)
    other = len(text) - cjk
    return cjk + math.ceil(other / 4)


def policy():
    return _POLICY


def counter_status():
    _load_qwen()
    return {"policy": _POLICY, "qwen_tokenizer": _STATE["name"],
            "qwen_available": _STATE["counter"] is not None,
            "error": _STATE["error"]}


def card_text(chara):
    src = chara.get("data") if isinstance(chara.get("data"), dict) else chara
    parts = [str(src.get(f) or "") for f in _TEXT_FIELDS]
    tags = src.get("tags") or []
    if isinstance(tags, (list, tuple)):
        parts.append(" ".join(str(t) for t in tags))
    return "\n".join(p for p in parts if p)


def token_count(chara, provider_count=None):
    """Returns (count, source) per the pinned policy."""
    if provider_count is not None:
        try:
            n = int(provider_count)
        except (TypeError, ValueError):
            n = None
        if n is not None and n >= 0:
            return n, "provider"
    counter = _load_qwen()
    if counter is not None:
        try:
            return int(counter(card_text(chara))), "qwen-tokenizer"
        except Exception:
            pass
    return _estimate(card_text(chara)), "qwen-estimate-fallback"
