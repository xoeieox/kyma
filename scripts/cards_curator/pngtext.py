"""PNG tEXt decode - the card payload that rides on the wire (spec §2: Chub
"V2 chara chunk decode"; CharaVault PNGs carry the same `chara`/`ccv3` chunks).

stdlib only. Reads tEXt / iTXt / zTXt chunks; `chara` (V2/V3 base64 JSON) and
`ccv3` (CharaVault's base64 JSON) are the payloads we care about.
"""
import base64
import json
import struct
import zlib

PNG_MAGIC = b"\x89PNG\r\n\x1a\n"
CARD_CHUNKS = ("chara", "ccv3")


class PngDecodeError(Exception):
    pass


def _chunks(data):
    if not data.startswith(PNG_MAGIC):
        raise PngDecodeError("not a PNG (bad magic)")
    i = len(PNG_MAGIC)
    while i + 8 <= len(data):
        (ln,) = struct.unpack(">I", data[i:i + 4])
        typ = data[i + 4:i + 8]
        if ln < 0 or i + 12 + ln > len(data):
            break
        payload = data[i + 8:i + 8 + ln]
        yield typ.decode("latin1", "replace"), payload
        if typ == b"IEND":
            return
        i += 12 + ln


def _text_keyword_value(payload):
    """tEXt: keyword \0 value. iTXt: keyword \0 compflag \0 languagetag \0
    translated \0 text (compressed flag may apply)."""
    kw, _, rest = payload.partition(b"\0")
    return kw.decode("latin1", "replace"), rest


def text_chunks(data):
    """{keyword: value_bytes} for every text chunk we can read."""
    out = {}
    for typ, payload in _chunks(data):
        if typ == "tEXt":
            kw, val = _text_keyword_value(payload)
            out[kw] = val
        elif typ == "iTXt":
            kw, rest = _text_keyword_value(payload)
            parts = rest.split(b"\0")
            try:
                compflag = int(parts[0] or b"0")
            except ValueError:
                compflag = 0
            val = parts[-1] if len(parts) >= 3 else b""
            if compflag == 1:
                try:
                    val = zlib.decompress(val)
                except zlib.error:
                    pass
            out[kw] = val
        elif typ == "zTXt":
            kw, rest = _text_keyword_value(payload)
            try:
                out[kw] = zlib.decompress(rest[1:])
            except zlib.error:
                out[kw] = b""
    return out


def decode_card(data):
    """Return (chara_dict, source_chunk) from PNG bytes, or raise.

    `chara` is the Character Card V2/V3 chunk; `ccv3` is CharaVault's embed
    (verified live 2026-12-01: ccv3 tEXt parsed OK on the tokened download).
    """
    if isinstance(data, str):
        data = data.encode("latin1", "ignore")
    chunks = text_chunks(data)
    for name in CARD_CHUNKS:
        raw = chunks.get(name)
        if not raw:
            continue
        txt = raw.decode("utf-8", "replace").strip()
        try:
            obj = json.loads(txt)
        except Exception:
            try:
                obj = json.loads(base64.b64decode(txt).decode("utf-8", "replace"))
            except Exception as e:
                raise PngDecodeError(f"{name} chunk present but undecodable: {type(e).__name__}")
        if isinstance(obj, dict):
            return obj, name
    raise PngDecodeError(f"no card payload in PNG (text chunks: {sorted(chunks) or 'none'})")
