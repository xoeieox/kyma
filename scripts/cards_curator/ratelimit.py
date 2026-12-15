"""Gate 3: the shared cross-process rate gate (spec §4.3).

ONE module, file-lock token bucket, so the ~1 call/4s etiquette the CharaVault
owner published (thread t/14) holds AGGREGATE across every process that talks
to a host: the curator chat loop, the ingest batch, and any CLI run. Chub gets
the same polite default - keyless is not unthrottled.

A 429 (or a Retry-After) parks the bucket: penalize() sets blocked_until and
every process that comes through waits, so nobody hammers.

State lives in a JSON file beside the store; the flock is the cross-process
serialization. stdlib only (fcntl + threading fallback).

Boot-epoch rule (cardcurator-ratelimit-boot-epoch-v0)
-----------------------------------------------------
`tokens` / `updated` / `blocked_until` are CLOCK_MONOTONIC readings. They mean
nothing outside the boot that produced them: after a reboot `now - persisted`
can be a huge negative number forever, which starves the bucket permanently
(the live failure: /data/agents/cards/rate_state.json frozen at
tokens=-106142 since the Dec 2 boot - every CharaVault call refused by a gate
that could never refill).

So persisted state is EPOCH-TAGGED under the top-level `_boot_epoch` key
(kernel boot id + wall-clock stamp of this boot). On load:

  * epoch missing / malformed / different from the live boot  -> DISCARD-AND-RESET
  * epoch matches but a bucket is dated in the future or holds out-of-range
    tokens (dead clock, hand-edited file)                      -> that bucket is dropped
  * monotonic tokens are NEVER trusted across a boot boundary

Discard-and-reset is fail-open toward the *caller* and fail-safe toward the
*upstream*: the fresh bucket starts at exactly `burst` tokens (default 1), so a
reset releases one polite request - never a storm (decision/charavault-
unban-ruling-2026-12-04: one call every few seconds, descriptive UA). The
discarded payload is preserved in `<state>.discarded` instead of being
deleted, so a boot-epoch incident stays diagnosable.

Ops: `python3 -m cards_curator.ratelimit repair <state.json>` is the
owning-lane repair act for a poisoned state file at deploy time (backs up, then
resets - never `rm`).
"""
import errno
import json
import os
import sys
import threading
import time

try:
    import fcntl
except ImportError:                                    # pragma: no cover (non-POSIX)
    fcntl = None

DEFAULT_INTERVAL_S = 4.0        # published etiquette: ~1 call / 4s (spec §4.3)
DEFAULT_BURST = 1               # bucket depth: no burst against a polite host
LOCK_TIMEOUT_S = 300.0          # a 100-card smoke is ~15 min - expect it, don't kill it

# How far apart the wall-clock-derived boot stamps may sit and still count as
# the same boot (NTP steps, suspend/resume, container restart weirdness).
BOOT_STAMP_TOLERANCE_S = 900.0
# How far the monotonic clock may appear to run *backwards* within one boot
# before a persisted reading is considered poison rather than jitter.
CLOCK_SKEW_TOLERANCE_S = 1.0
# A park is bounded: politeness has to stay diagnosable, and a poisoned
# blocked_until must not deadlock the shared gate forever.
MAX_BLOCK_S = 3600.0

BOOT_ID_PATH = "/proc/sys/kernel/random/boot_id"
_EPOCH_KEY = "_boot_epoch"
_DISCARD_SUFFIX = ".discarded"

_threads = threading.Lock()


# ------------------------------------------------------------- boot identity
def read_boot_id(path=BOOT_ID_PATH):
    """Kernel boot id (unique per boot), or None where /proc is unavailable."""
    try:
        with open(path, "r") as f:
            v = (f.read() or "").strip()
        return v or None
    except OSError:
        return None


def boot_epoch(boot_id_fn=read_boot_id, wall_clock=time.time,
               monotonic=time.monotonic):
    """The live boot's identity: boot id + wall-clock stamp of when it began.

    The stamp is wall_now - monotonic_now, so it is a wall-clock time and stays
    comparable across processes/boots even though the bucket itself runs on the
    monotonic clock. Real monotonic is used here on purpose: the RateGate's
    injectable `clock` is a test seam for *business* time and must not move the
    boot identity.
    """
    try:
        bid = boot_id_fn()
    except Exception:                                  # pragma: no cover
        bid = None
    try:
        stamp = float(wall_clock()) - float(monotonic())
    except Exception:                                  # pragma: no cover
        return None
    if bid is not None:
        bid = str(bid)
    return {"boot_id": bid, "boot_stamp": round(stamp, 3)}


def epoch_matches(persisted, live, tolerance=BOOT_STAMP_TOLERANCE_S):
    """True only when `persisted` provably came from the live boot.

    Anything we cannot attribute to this boot - legacy files with no tag,
    truncated writes, a different boot id, a wall-clock stamp that drifted past
    tolerance - counts as a different boot. Unknown is never trusted.
    """
    if not isinstance(persisted, dict) or not isinstance(live, dict):
        return False
    pid, lid = persisted.get("boot_id"), live.get("boot_id")
    if pid and lid and pid != lid:
        return False
    ps, ls = persisted.get("boot_stamp"), live.get("boot_stamp")
    if not _is_num(ps) or not _is_num(ls):
        return False
    return abs(float(ps) - float(ls)) <= float(tolerance)


def _is_num(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def _sane_bucket(b, now, burst):
    """Validate one persisted bucket against the live clock.

    Returns a clean bucket dict, or None when the bucket cannot be trusted
    (malformed, or dated by a dead clock that ran ahead of us).
    """
    if not isinstance(b, dict):
        return None
    updated = b.get("updated")
    if not _is_num(updated):
        return None
    if float(updated) - now > CLOCK_SKEW_TOLERANCE_S:      # future-dated => dead clock
        return None
    tokens = float(b.get("tokens", float(burst))) if _is_num(b.get("tokens", 0.0)) else float(burst)
    blocked = float(b.get("blocked_until", 0.0)) if _is_num(b.get("blocked_until", 0.0)) else 0.0
    return {"tokens": min(float(burst), max(0.0, tokens)),
            "updated": float(updated),
            "blocked_until": min(blocked, now + MAX_BLOCK_S)}


class RateGate:
    """File-locked token bucket per host key (charavault / chub / lane)."""

    def __init__(self, state_path, interval_s=DEFAULT_INTERVAL_S, burst=DEFAULT_BURST,
                 clock=time.monotonic, sleeper=time.sleep, lock_timeout=LOCK_TIMEOUT_S,
                 boot_id_fn=read_boot_id, wall_clock=time.time,
                 boot_stamp_tolerance_s=BOOT_STAMP_TOLERANCE_S):
        self.state_path = state_path
        self.interval_s = float(interval_s)
        self.burst = max(1, int(burst))
        self._clock = clock
        self._sleep = sleeper
        self.lock_timeout = lock_timeout
        self._boot_id_fn = boot_id_fn
        self._wall = wall_clock
        self.boot_stamp_tolerance_s = float(boot_stamp_tolerance_s)
        self.discards = []            # in-memory log of discarded stale epochs
        d = os.path.dirname(os.path.abspath(state_path))
        os.makedirs(d, exist_ok=True)
        if not os.path.exists(state_path):
            _write_json(state_path, {})

    # ---------------------------------------------------------- boot identity
    def boot_epoch(self):
        return boot_epoch(boot_id_fn=self._boot_id_fn, wall_clock=self._wall)

    def _epoch_matches(self, persisted):
        return epoch_matches(persisted, self.boot_epoch(), self.boot_stamp_tolerance_s)

    def _record_discard(self, reason, raw):
        rec = {"reason": reason, "at_wall": round(float(self._wall()), 3),
               "live_epoch": self.boot_epoch(),
               "persisted_epoch": raw.get(_EPOCH_KEY) if isinstance(raw, dict) else None,
               "hosts": sorted(k for k in (raw or {}) if k != _EPOCH_KEY)}
        self.discards.append(rec)
        return rec

    def _preserve_discarded(self, raw, rec):
        """Keep the poisoned payload for diagnosis - repair, never `rm`."""
        try:
            _write_json(self.state_path + _DISCARD_SUFFIX,
                        {"discarded_at_wall": rec["at_wall"],
                         "reason": rec["reason"],
                         "live_epoch": rec["live_epoch"],
                         "persisted": raw})
        except OSError:                                # pragma: no cover
            pass

    # ---------------------------------------------------------- state helpers
    def _load_validated(self, preserve=True):
        """(trusted_state, discard_record|None).

        Cross-boot / unattributable state is discarded wholesale; within the
        live boot each bucket is still sanity-checked, so a hand-edited or
        half-written file cannot poison the shared gate either.

        `preserve=False` is the read-only path (status()): it reports the
        incident without writing the .discarded sidecar.
        """
        try:
            with open(self.state_path, "r") as f:
                raw = json.load(f) or {}
        except (ValueError, OSError):
            return {}, None
        if isinstance(raw, dict) and not raw:
            return {}, None                       # fresh/empty file: nothing to poison
        if not isinstance(raw, dict):
            rec = self._record_discard("malformed-state-file", {})
            if preserve:
                self._preserve_discarded({"_raw": repr(raw)[:2000]}, rec)
            return {}, rec

        persisted_epoch = raw.get(_EPOCH_KEY)
        if not self._epoch_matches(persisted_epoch):
            reason = ("legacy-state-no-epoch-tag" if persisted_epoch is None
                      else "boot-epoch-mismatch")
            rec = self._record_discard(reason, raw)
            if preserve:
                self._preserve_discarded(raw, rec)
            return {}, rec

        now = self._clock()
        st, dropped = {}, []
        for host, b in raw.items():
            if host == _EPOCH_KEY:
                continue
            clean = _sane_bucket(b, now, self.burst)
            if clean is None:
                dropped.append(host)
                continue
            st[host] = clean
        rec = None
        if dropped:
            rec = self._record_discard("stale-monotonic-bucket", raw)
            rec["dropped_hosts"] = dropped
            if preserve:
                self._preserve_discarded({k: raw[k] for k in dropped}, rec)
        return st, rec

    def _load(self, preserve=True):
        return self._load_validated(preserve=preserve)[0]

    def _save(self, st):
        out = dict(st)
        out[_EPOCH_KEY] = self.boot_epoch()
        _write_json(self.state_path, out)

    def _with_lock(self, fn):
        """Serialize fn(state)->result across processes via flock (and a
        process-local lock for same-process callers)."""
        with _threads:
            fd = os.open(self.state_path + ".lock", os.O_CREAT | os.O_RDWR, 0o600)
            try:
                deadline = time.monotonic() + self.lock_timeout
                while True:
                    try:
                        if fcntl is None:
                            break
                        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
                        break
                    except OSError as e:
                        if e.errno not in (errno.EAGAIN, errno.EACCES):
                            raise
                        if time.monotonic() > deadline:
                            raise TimeoutError(f"rate gate lock held past {self.lock_timeout}s")
                        self._sleep(0.05)
                st, _discarded = self._load_validated()
                out = fn(st)
                self._save(st)
                return out
            finally:
                try:
                    if fcntl is not None:
                        fcntl.flock(fd, fcntl.LOCK_UN)
                finally:
                    os.close(fd)

    # ------------------------------------------------------------------- API
    def reserve(self, host, cost=1):
        """Block until a slot is free for `host`, then take it.
        Returns the wall time actually waited (for ledger rows / logs)."""
        t0 = time.monotonic()
        while True:
            def _try(st):
                now = self._clock()
                b = st.get(host) or {"tokens": float(self.burst), "updated": now,
                                     "blocked_until": 0.0}
                b["tokens"] = min(float(self.burst),
                                  b["tokens"] + (now - b["updated"]) / self.interval_s)
                b["updated"] = now
                st[host] = b
                if now < b.get("blocked_until", 0.0):
                    return ("wait", b["blocked_until"] - now)
                if b["tokens"] >= cost:
                    b["tokens"] -= cost
                    return ("ok", 0.0)
                need = (cost - b["tokens"]) * self.interval_s
                return ("wait", need)
            kind, nap = self._with_lock(_try)
            if kind == "ok":
                return time.monotonic() - t0
            nap = min(max(nap, 0.02), 5.0)
            self._sleep(nap)
            if time.monotonic() - t0 > self.lock_timeout:
                raise TimeoutError(f"rate gate: no slot for {host} within {self.lock_timeout}s")

    def penalize(self, host, retry_after_s=8.0):
        """429/Retry-After => park the bucket for everyone, not just us."""
        ra = min(max(float(retry_after_s or 0), self.interval_s), MAX_BLOCK_S)

        def _p(st):
            b = st.get(host) or {"tokens": 0.0, "updated": self._clock(), "blocked_until": 0.0}
            b["blocked_until"] = max(b.get("blocked_until", 0.0), self._clock() + ra)
            b["tokens"] = 0.0
            st[host] = b
            return ra
        return self._with_lock(_p)

    def status(self, host):
        b = self._load(preserve=False).get(host) or {}
        return {"host": host, "tokens": round(float(b.get("tokens", self.burst)), 3),
                "blocked_for_s": round(max(0.0, float(b.get("blocked_until", 0.0)) - self._clock()), 2),
                "interval_s": self.interval_s, "burst": self.burst,
                "boot_epoch": self.boot_epoch(),
                "discarded_resets": len(self.discards)}


# ------------------------------------------------------------- ops / repair
def repair_state_file(path, boot_id_fn=read_boot_id, wall_clock=time.time,
                      boot_stamp_tolerance_s=BOOT_STAMP_TOLERANCE_S):
    """Owning-lane repair of a rate-state file (the deploy-time act; not `rm`).

    Loads the file under the gate's flock, applies the boot-epoch rules, and
    writes back only the buckets that are attributable to the live boot. The
    discarded payload is preserved at `<path>.discarded`. Returns a JSON-safe
    report - no credentials, rate state carries none by design.
    """
    if not os.path.exists(path):
        _write_json(path, {})
        return {"path": path, "action": "created", "hosts": [], "backup": None}

    probe = RateGate(path, boot_id_fn=boot_id_fn, wall_clock=wall_clock,
                     boot_stamp_tolerance_s=boot_stamp_tolerance_s)
    before = len(probe.discards)

    def _fix(st):
        # _with_lock already applied the boot-epoch rules to the loaded state;
        # saving it back re-tags the file with the live epoch and drops poison.
        return sorted(st.keys())

    hosts = probe._with_lock(_fix)
    fresh = probe.discards[before:]
    return {"path": path, "action": "reset" if fresh else "clean", "hosts": hosts,
            "epoch": probe.boot_epoch(),
            "discarded": fresh,
            "backup": (path + _DISCARD_SUFFIX) if fresh else None}


def _write_json(path, obj):
    tmp = f"{path}.tmp.{os.getpid()}"
    with open(tmp, "w") as f:
        json.dump(obj, f)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, path)


def main(argv=None):                                    # pragma: no cover - CLI
    argv = list(sys.argv[1:] if argv is None else argv)
    if len(argv) >= 2 and argv[0] == "repair":
        print(json.dumps(repair_state_file(argv[1]), indent=2, sort_keys=True))
        return 0
    if len(argv) >= 2 and argv[0] == "status":
        g = RateGate(argv[1])
        print(json.dumps({h: g.status(h) for h in ("charavault", "chub", "lane")},
                         indent=2, sort_keys=True))
        return 0
    print("usage: python3 -m cards_curator.ratelimit repair <state.json>\n"
          "       python3 -m cards_curator.ratelimit status <state.json>",
          file=sys.stderr)
    return 2


if __name__ == "__main__":                              # pragma: no cover
    raise SystemExit(main())
