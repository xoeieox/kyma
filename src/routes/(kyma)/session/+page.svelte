<script lang="ts">
  // Session · Converse (handoff screen 5). A muted top bar with the model
  // picker, Aa (reading menu), Journal and ⋯; Party pill on the left edge and
  // the stage panel (Scene · Canon · Beats) on the right; the log centred at
  // the reading measure; the proximity strip; the composer. Your line shows
  // the moment you send it, then "X is replying", then the reply types itself
  // in. Clicking a line selects it: its row holds Write that down, Retry,
  // Rewind (hides later lines, keeps them), Branch here (a new session up to
  // this line; D-250) and Edit. Nothing reveals on hover.
  import { draft as keep, clearDraft } from '$lib/kyma/drafts';
  import { onMount, tick, untrack } from 'svelte';
  import { page } from '$app/state';
  import { goto } from '$app/navigation';
  import Portrait from '$lib/kyma/components/Portrait.svelte';
  import ReadingMenu from '$lib/kyma/components/ReadingMenu.svelte';
  import ProximityStrip from '$lib/kyma/components/ProximityStrip.svelte';
  import KymaNote from '$lib/kyma/components/KymaNote.svelte';
  import RollingDie from '$lib/kyma/components/RollingDie.svelte';
  import PartyColumn from '$lib/kyma/components/PartyColumn.svelte';
  import OppositionColumn from '$lib/kyma/components/OppositionColumn.svelte';
  import { Fight } from '$lib/kyma/fight.svelte';
  import { conditionWord, isAside, SOCIAL } from '$lib/kyma/encounter';
  import Limits from '$lib/kyma/components/Limits.svelte';
  import StagePanel from '$lib/kyma/components/stage/StagePanel.svelte';
  import Journal from '$lib/kyma/components/stage/Journal.svelte';
  import HighlightBar from '$lib/kyma/components/stage/HighlightBar.svelte';
  import Backstage from '$lib/kyma/components/stage/Backstage.svelte';
  import SessionSettings from '$lib/kyma/components/stage/SessionSettings.svelte';
  import { playOptions, settingsGet, settingsSet, type Setting } from '$lib/kyma/settings';
  import { waitingOf } from '$lib/kyma/stage';
  import { combatOf, consentFor, type Holds } from '$lib/kyma/encounter';
  import ConnectOverlay from '$lib/kyma/components/ConnectOverlay.svelte';
  import { library } from '$lib/kyma/library-store.svelte';
  import { listVersions, type VersionRef } from '$lib/kyma/library';
  import { connectLead, firstName } from '$lib/kyma/connect';
  import {
    assistantEnsure,
    continueReply,
    trashSessions,
    starSessions,
    branchSession,
    getSession,
    guideNoteDiscard,
    guideNoteFile,
    guideReport,
    guideTestTable,
    guideTestsWaiting,
    laneBind,
    llmCheck,
    llmStatus,
    editMessage,
    readingOf,
    setTurn,
    switchMemberVersion,
    switchPlayerVersion,
    turnBeats,
    type Beat,
    message,
    retry,
    nextSpeaker,
    onChatLine,
    canonGet,
    onCanonChanged,
    contextGet,
    onContextChanged,
    onReadingDone,
    type ContextView,
    rewind,
    send,
    setupList,
    checkOf,
    type ChatMessage,
    type Check,
    type Difficulty,
    type LaneStatus,
    type ModelSetup,
    type SessionView,
    type TestNote,
    type Turn
  } from '$lib/kyma/chat';
  import { sessionNow, type SceneNow } from '$lib/kyma/scenes/api';
  import { exportDigest, exportDigestMarkdown, exportStoryBook, loreKnown, type Known } from '$lib/kyma/lore';
  import { markKnown, matcher } from '$lib/kyma/known';
  import {
    journalGet,
    journalKeep,
    journalUse,
    sittingEnd,
    sittingGet,
    sittingNext,
    sittingReopen,
    type JournalEntry,
    type JournalMark,
    type JournalRange,
    type JournalView,
    type Sitting,
    type UseAs
  } from '$lib/kyma/journal';
  import {
    flowHtml,
    oocHtml,
    oocOf,
    paragraphs,
    proseHtml,
    readTime,
    resolveMacros,
    withThoughts,
    wordCount
  } from '$lib/kyma/prose';
  import {
    canonControlOf,
    loadDraft,
    loadSessionPrefs,
    prefs,
    saveDraft,
    saveSessionPrefs,
    testerOn,
    type SessionPrefs
  } from '$lib/kyma/prefs.svelte';

  /** A stretch of one line's text, as the Journal keeps it (offsets into the line's rendered text). */
  interface Piece {
    mid: string;
    speaker: string;
    start: number;
    end: number;
    text: string;
  }

  const id = $derived(page.url.searchParams.get('id') ?? '');

  let session = $state<SessionView | null>(null);
  // In-session version switch (F3): the stage cast-member and player-character
  // affordances gain "Switch to version N", listing the same family the Reader
  // dropdown serves. History carries; earlier lines keep their attribution.
  let switchFor = $state<string | null>(null);
  let switchVersions = $state<VersionRef[]>([]);
  let switchError = $state('');
  let switching = $state(false);
  /** The scene this session plays, as it stands (S5). */
  let sceneNow = $state<SceneNow | null>(null);
  $effect(() => {
    const s = session;
    if (!s?.scene_id) {
      sceneNow = null;
      return;
    }
    void s.messages.length;
    sessionNow(s.id)
      .then((n) => (sceneNow = n))
      .catch(() => {});
  });
  let lane = $state<LaneStatus | null>(null);
  let sp = $state<SessionPrefs>({ model: null, length: prefs.replyLength, recording: 'keep', backstage: 'auto', designer: false });
  let loadError = $state('');
  let draft = $state('');
  /** Pending save of the composer draft. */
  let draftTimer: ReturnType<typeof setTimeout> | undefined;
  let target = $state<string | null>(null);
  let waitingFor = $state<{ id: string | null; name: string } | null>(null);
  let failure = $state('');
  let cutOff = $state<string | null>(null);
  /** The line whose Rewind is waiting for a second click. */
  let armed = $state<string | null>(null);
  /** The line being edited, and its draft text. */
  let editingId = $state<string | null>(null);
  let editText = $state('');
  /** "Read as": the line whose reading is open, and its beats as you set them (D-121). */
  let readingId = $state<string | null>(null);
  let readingBeats = $state<Beat[]>([]);
  let typing = $state<{ id: string; html: string } | null>(null);
  let expanded = $state<Record<string, boolean>>({});
  let overflowing = $state<Record<string, boolean>>({});
  let limitsOpen = $state(false);
  let holds = $state<Holds[]>([]);
  $effect(() => {
    if (!limitsOpen || !session) return;
    consentFor([...(session.pc ? [session.pc.id] : []), ...session.cast.map((c) => c.id)])
      .then((h) => (holds = h))
      .catch(() => (holds = []));
  });
  // The fight (handoff §6): the screen morphs, party left and opposition
  // right; the log keeps its width. The engine rolls; the cast voices it.
  let fight = $state<Fight | null>(null);
  $effect(() => {
    const f = new Fight(id, {
      settled: async () => {
        session = await getSession(id).catch(() => session);
        noteBelow();
      },
      voice: () => {
        if (session && !busy) run(likelyResponder(''), () => send(session!.id, '', chatTarget(), opts));
      }
    });
    // A fight left mid-round (closed, restarted) carries on when it opens.
    f.load().then(() => {
      if (f.view?.state.active && f.view.phase !== 'choose') f.resume();
    });
    fight = f;
  });
  /** The move picked from the chips under the input, if any. */
  let move = $state<string | null>(null);
  const fighting = $derived(!!fight?.active);
  /** A roll you asked for is on its way (the ⚄ Roll toggle). */
  let rollPending = $state(false);
  const lastStart = $derived(session?.messages.findLast((m) => m.kind === 'combat' && m.content.includes('"start"'))?.id ?? null);
  const myMoves = $derived(fight?.mine ? (fight.actor?.entrant.sheet.actions ?? []) : []);
  /** Moves everyone has that do no damage, offered beside the sheet's own (r4 §2.2). */
  const socialMoves = $derived(fight?.mine ? SOCIAL.filter((m) => !myMoves.some((a) => a.name === m)) : []);
  let open = $state<'read' | 'model' | 'more' | 'party' | null>(null);
  /** The stage panel's tab, or null when it is closed (the pills show instead). */
  let panel = $state<'scene' | 'canon' | 'beats' | 'bodies' | 'trackers' | 'powers' | null>(null);
  /** Backstage: the stage slides off and the room behind it shows. Going there pauses the scene. */
  let backstage = $state(false);
  /** The backstage room stays mounted for its fade out, then goes. */
  let bsMounted = $state(false);
  let bsTimer: ReturnType<typeof setTimeout> | undefined;
  /** Facts set backstage and not in play yet: the pill's "+N set". */
  let setCount = $state(0);
  /** The room's look: auto follows the skin (Paper: work light, Graphite: wings). */
  const bsTheme = $derived<'worklight' | 'wings' | 'blackout' | 'plum'>(
    sp.backstage === 'auto' ? (prefs.skin === 'dark' ? 'wings' : 'worklight') : sp.backstage
  );
  /** "As canon" from a highlight or line: the Canon tab opens with these words. */
  let canonDraft = $state<{ text: string; messageId: string | null } | null>(null);
  /** The Canon count the pill shows: waiting facts plus open two-versions. */
  let canonCount = $state(0);
  /** The line selected by click (or Enter); its row shows the actions. */
  let selected = $state<string | null>(null);
  /** The highlight bar's place, while words are selected in the log. */
  let hl = $state<{ rect: { left: number; top: number; width: number; height: number } } | null>(null);
  /** The journal: 0 closed, 1 a third (beside the panel), 2 full width. */
  let journal = $state<0 | 1 | 2>(0);
  /** The size the Journal reopens at. */
  let journalLast = $state<1 | 2>(1);
  /** A quote and link for the Journal's note composer. */
  let noteDraft = $state<{ quote: string; messageIds: string[] } | null>(null);
  /** The Journal's kept phrases for this story: the underlines in the log. */
  let jv = $state<JournalView | null>(null);
  /** This session's number and whether it has ended. */
  let sitting = $state<Sitting | null>(null);
  /** The line just kept, for "in your journal ✓" (three seconds). */
  let justKept = $state<string | null>(null);
  let keptTimer: ReturnType<typeof setTimeout> | undefined;
  /** A write that did not go through (a keep, a session end). */
  let notice = $state('');
  let settingsOpen = $state(false);
  let stageEl = $state<HTMLDivElement>();
  let models = $state<{ status: 'idle' | 'loading' | 'ok' | 'fail'; list: string[]; error: string }>({
    status: 'idle',
    list: [],
    error: ''
  });
  /** Saved setups, listed at the top of the model picker. */
  let setups = $state<ModelSetup[]>([]);
  /** Shown in the model picker when a setup could not be chosen. */
  let setupError = $state('');
  /** The first-run Connect card is open. */
  let connecting = $state(false);
  let log = $state<HTMLDivElement>();
  let input = $state<HTMLTextAreaElement>();
  let showJump = $state(false);

  onMount(async () => {
    if (!library.loaded) library.load();
    sp = loadSessionPrefs(id);
    loadResolved();
    sittingGet(id)
      .then((s) => {
        sitting = s;
        // An ended session opens on its wrap card, which lives at the top of the panel.
        if (s.ended) panel = 'canon';
      })
      .catch(() => {});
    refreshJournal();
    llmStatus()
      .then((s) => (lane = s.chat))
      .catch(() => {});
    try {
      session = await getSession(id);
      await tick();
      if (log) {
        log.scrollTo({ top: log.scrollHeight });
        intent = log.scrollTop;
        look();
      }
      input?.focus();
    } catch (e) {
      loadError = message(e);
    }
  });

  // ── the log holds where the reader put it ──
  // Only the reader (wheel, drag, touch, keys) or their own send moves it.
  // `intent` is where they left it. A scroll nobody asked for (the browser
  // clamping when something below shrinks, a re-wrap above) is put back, and
  // new material only ever lands below. Erah, 10-15: "never moves off where
  // the user has it positioned".
  let intent = 0;
  let userT = -1e9;
  let smoothUntil = 0;
  let seen = { H: 0, ch: 0 };
  const stamp = () => performance.now();
  /** Remember the log's size as the reader last saw it. */
  function look() {
    if (log) seen = { H: log.scrollHeight, ch: log.clientHeight };
  }
  /** The reader is at the end of everything they've been shown. */
  const atEnd = () => seen.H - intent - seen.ch < 4;
  const reading = () => stamp() - userT < 400 || stamp() < smoothUntil;
  function restore() {
    if (!log || reading()) return;
    const max = log.scrollHeight - log.clientHeight;
    const want = Math.min(intent, max);
    if (Math.abs(log.scrollTop - want) > 1) log.scrollTop = want;
  }
  $effect(() => {
    if (!log) return;
    const el = log;
    const touch = () => (userT = stamp());
    const events = ['wheel', 'touchstart', 'touchmove', 'pointerdown', 'keydown'] as const;
    events.forEach((e) => el.addEventListener(e, touch, { passive: true }));
    // The log's own size changes (the composer grows, a column opens): keep
    // what the reader sees, and don't chase material that arrived since.
    const ro = new ResizeObserver(() => {
      const d = seen.ch - el.clientHeight;
      if (d !== 0 && atEnd()) {
        intent = Math.max(0, intent + d);
        el.scrollTop = intent;
      } else restore();
      look();
    });
    ro.observe(el);
    // Content changes: settle after layout, then restore the reader's place.
    let raf = 0;
    const mo = new MutationObserver(() => {
      cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        restore();
        look();
      });
    });
    mo.observe(el, { childList: true, subtree: true, characterData: true });
    return () => {
      events.forEach((e) => el.removeEventListener(e, touch));
      ro.disconnect();
      mo.disconnect();
      cancelAnimationFrame(raf);
    };
  });

  const cardOf = (cid: string | null) => library.cards.find((c) => c.id === cid);
  const nameOf = (cid: string | null) => session?.cast.find((c) => c.id === cid)?.name ?? 'Someone';
  const busy = $derived(waitingFor !== null || typing !== null);
  const lastNpc = $derived.by(() => {
    const m = session?.messages.at(-1);
    return m?.kind === 'npc' ? m : null;
  });
  const lastSpeaker = $derived(
    [...(session?.messages ?? [])].reverse().find((m) => m.kind === 'npc')?.character_id ?? null
  );
  const pcIndent = $derived(prefs.measure === 'narrow' ? '6%' : '12%');
  const foldLines = $derived(prefs.longReplies === 'short' ? 4 : prefs.longReplies === 'preview' ? 7 : 0);
  const modelLabel = $derived(sp.model ?? lane?.model ?? (lane?.configured ? 'server default' : 'no model'));
  // The play settings come from the registry for this session: its own choice, else its
  // world's, else yours (engine/registry.rs). Until they load, the window's own values.
  let resolved = $state<Setting[]>([]);
  const play = $derived(
    resolved.length
      ? playOptions(resolved)
      : {
          who: prefs.whoSpeaks,
          rolls: prefs.rolls,
          thoughts: prefs.thoughts,
          readTurns: prefs.readTurns,
          canon: prefs.canon,
          ctxLines: prefs.ctxLines,
          ctxTokens: prefs.ctxTokens,
          compaction: prefs.compaction,
          compactMin: prefs.compactMin,
          compactMax: prefs.compactMax,
          summaryTokens: prefs.summaryTokens,
          // Speed (slice 6) lives in the registry only; until it loads, the engine's own defaults.
          speedReading: 'after' as const,
          speedOverlap: true,
          speedLean: true,
          speedLoreChars: null
        }
  );
  async function loadResolved() {
    try {
      resolved = await settingsGet({ sessionId: id });
      // Canon recording follows the setting live (Erah 11-04): the session's own value, else its
      // world's, else yours. "Just keep notes" is a display flavour of keep and stays while it holds.
      const c = playOptions(resolved).canon;
      const mode = c === 'strict' ? 'ask' : c === 'off' ? 'sandbox' : sp.recording === 'quiet' ? 'quiet' : 'keep';
      if (sp.recording !== mode) sp = { ...sp, recording: mode };
    } catch {
      resolved = [];
    }
  }
  const opts = $derived({
    model: sp.model,
    length: sp.length,
    max_tokens: prefs.maxTokens,
    who: play.who,
    rolls: play.rolls,
    canon: canonControlOf(sp.recording),
    thoughts: play.thoughts,
    read_turns: play.readTurns,
    context: {
      history_entries: play.ctxLines,
      char_budget: play.ctxTokens === null ? null : play.ctxTokens * 4,
      compaction: play.compaction,
      min_lines: play.compactMin,
      max_lines: play.compactMax,
      summary_chars: play.summaryTokens === null ? null : play.summaryTokens * 4
    },
    speed: {
      reply_reading: play.speedReading,
      overlap: play.speedOverlap,
      lean: play.speedLean,
      lore_chars: play.speedLoreChars
    }
  });
  // A reply is read for claims after it is shown (Speed › reply reading); the stage panel reads
  // the bodies and trackers again when that ends.
  let readRev = $state(0);
  // ── the stage's Canon: what the story has established (D-070 to D-089) ──
  // The stage panel holds the Canon tab; this count is what its pill shows
  // while the panel is closed.
  const canonKey = $derived((session?.messages.length ?? 0) * 1_000_000 + (session?.messages.at(-1)?.seq ?? 0));
  // ── the meter: how much of the prompt the next reply uses ──
  // Tokens are estimated at four characters each, hence "about".
  let ctx = $state<ContextView | null>(null);
  const tok = (chars: number) => Math.round(chars / 4);
  const kfmt = (n: number) => (n >= 1000 ? `${(n / 1000).toFixed(n >= 10_000 ? 0 : 1)}k` : `${n}`);
  const ctxUsed = $derived(ctx ? ctx.frame + ctx.voice + ctx.state + ctx.lore + ctx.history : 0);
  const ctxSummarizing = $derived(!!ctx?.summarizing && !!ctx?.compaction && (ctx?.waiting ?? 0) >= (ctx?.summarize_after ?? 1));
  // What the meter adds after its numbers: summaries' state, once lines are out of view.
  const ctxNote = $derived(
    !ctx || !ctx.first_in_view || !ctx.compaction
      ? ''
      : ctx.summary_error
        ? 'summary failed'
        : ctxSummarizing
          ? 'summarizing…'
          : ctx.summarized
            ? `${ctx.summarized} summarized`
            : ''
  );
  const ctxTitle = $derived(
    ctx
      ? [
          `About ${kfmt(tok(ctxUsed))} of ${kfmt(tok(ctx.budget))} tokens for the next reply` +
            (ctx.window_tokens ? ` (the model's window is ${kfmt(ctx.window_tokens)})` : ''),
          `Card and setting ${kfmt(tok(ctx.frame + ctx.voice))} · scene and state ${kfmt(tok(ctx.state))} · story so far ${kfmt(tok(ctx.lore))} · lines ${kfmt(tok(ctx.history))}`,
          ctx.first_in_view
            ? `The characters see the last ${ctx.lines_in_view} of ${ctx.lines} lines.` +
              (!ctx.compaction
                ? ' Summaries are off, so the earlier lines are forgotten apart from the Recorder.'
                : (ctx.summarized ? ` ${ctx.summarized} earlier lines are summarized.` : '') +
                  (ctx.waiting
                    ? ` ${ctx.waiting} ${ctx.waiting === 1 ? 'waits' : 'wait'} for a summary (one is written once ${ctx.summarize_after} have fallen out of view).`
                    : ''))
            : `The characters see every line.`,
          ctx.first_in_view && ctxUsed >= ctx.budget * 0.9
            ? 'Once the story outgrows the budget the meter stays near full: the oldest lines move out of view and summaries stand in for them.'
            : '',
          ctxSummarizing ? 'Summarizing in the background now.' : '',
          ctx.summary_error ? `The last summary failed: ${ctx.summary_error}` : ''
        ]
          .filter(Boolean)
          .join('\n')
      : ''
  );
  function readContext() {
    const sid = session?.id;
    if (sid) contextGet(sid, opts).then((v) => (ctx = v)).catch(() => (ctx = null));
  }
  $effect(() => {
    void canonKey;
    void JSON.stringify(opts);
    readContext();
  });
  $effect(() => {
    const sid = session?.id;
    if (!sid) return;
    let off: (() => void) | undefined;
    let gone = false;
    const both = Promise.all([
      onContextChanged((s) => s === sid && readContext()),
      onReadingDone((s) => s === sid && readRev++),
      onCanonChanged((s) => s === sid && readContext())
    ]);
    both.then((fs) => (gone ? fs.forEach((f) => f()) : (off = () => fs.forEach((f) => f()))));
    return () => {
      gone = true;
      off?.();
    };
  });

  // ── hover knowledge (K1, D-236) ──
  // Words the story knows are marked in the log; hovering one shows what the
  // player's character knows of it. Only what they know comes back, so an
  // unmarked word gives nothing away.
  let known = $state<Known[]>([]);
  const knownRe = $derived(matcher(known));
  let hoverKnown = $state<{ i: number; x: number; y: number } | null>(null);
  function readKnown(sid: string) {
    loreKnown(sid)
      .then((k) => (known = k))
      .catch(() => (known = []));
  }
  $effect(() => {
    const sid = session?.id;
    void canonKey;
    if (sid) readKnown(sid);
  });
  $effect(() => {
    const sid = session?.id;
    if (!sid) return;
    let off: (() => void) | undefined;
    let gone = false;
    onCanonChanged((s) => {
      if (s === sid) readKnown(sid);
    }).then((f) => (gone ? f() : (off = f)));
    return () => {
      gone = true;
      off?.();
    };
  });
  const mark = (html: string) => markKnown(html, knownRe, known);
  function knownAt(ev: Event) {
    const el = (ev.target as HTMLElement | null)?.closest?.('.known') as HTMLElement | null;
    if (!el) return;
    const r = el.getBoundingClientRect();
    hoverKnown = { i: Number(el.dataset.known), x: r.left, y: r.bottom };
  }
  function knownOut(ev: Event) {
    if ((ev.target as HTMLElement | null)?.closest?.('.known')) hoverKnown = null;
  }

  // The Canon pill's count stays current, whether or not the panel is open.
  function readCanonCount(sid: string) {
    canonGet(sid)
      .then((v) => {
        canonCount = waitingOf(v);
        setCount = v.facts.filter((f) => f.unsaid && f.state === 'accepted').length;
      })
      .catch(() => {});
  }
  $effect(() => {
    const sid = session?.id;
    void canonKey;
    if (sid) readCanonCount(sid);
  });
  $effect(() => {
    const sid = session?.id;
    if (!sid) return;
    let off: (() => void) | undefined;
    let gone = false;
    onCanonChanged((s) => {
      if (s === sid) readCanonCount(sid);
    }).then((f) => (gone ? f() : (off = f)));
    return () => {
      gone = true;
      off?.();
    };
  });

  // ── the right-hand slot: the stage panel, or the Journal in its place ──
  // Opening one closes the other. The Journal's size is kept between openings.
  function openPanel(t: 'scene' | 'canon' | 'beats' | 'bodies' | 'trackers' | 'powers') {
    panel = t;
    hideJournal();
    open = null;
  }
  /** The Journal goes; a note drafted for it goes with it, so the next opening starts clean. */
  function hideJournal() {
    journal = 0;
    noteDraft = null;
  }
  function setJournal(size: 1 | 2) {
    journal = size;
    journalLast = size;
    open = null;
  }
  /** The Journal's kept phrases may have changed while it was open: read them again. */
  function refreshJournal() {
    const sid = id;
    if (sid) journalGet(sid).then((v) => (jv = v)).catch(() => {});
  }
  function closeJournal() {
    hideJournal();
    refreshJournal();
  }
  function toggleJournal() {
    if (journal) closeJournal();
    else setJournal(journalLast);
  }
  /** A source chip in the Journal: the full-width Journal gives way to the log. */
  function jumpFromJournal(mid: string) {
    if (journal === 2) hideJournal();
    tick().then(() => jumpToLine(mid));
  }
  function toggleDesigner() {
    sp.designer = !sp.designer;
    if (!sp.designer && panel === 'beats') panel = 'scene';
    open = null;
    keepPrefs();
  }
  function changeSession(patch: { recording?: SessionPrefs['recording']; backstage?: SessionPrefs['backstage'] }) {
    Object.assign(sp, patch);
    keepPrefs();
    // The recording choice is the session's level of the canon setting, so it shows its source and clears.
    if (patch.recording) {
      const canon = patch.recording === 'ask' ? 'strict' : patch.recording === 'sandbox' ? 'off' : 'hybrid';
      settingsSet('session', id, 'play.canon', canon).then(loadResolved).catch(() => {});
    }
  }

  // ── backstage: the stage slides off; going back reads the session again ──
  // The return is quiet: nothing is written to the log, and the reader's place
  // (`intent`) is left alone.
  function openBackstage() {
    clearTimeout(bsTimer);
    bsMounted = true;
    backstage = true;
    open = null;
  }
  function closeBackstage() {
    backstage = false;
    clearTimeout(bsTimer);
    bsTimer = setTimeout(() => (bsMounted = false), 800);
    const sid = id;
    getSession(sid)
      .then((v) => (session = v))
      .catch(() => {});
    tick().then(() => input?.focus({ preventScroll: true }));
  }
  /** A line in the backstage Canon: back to the stage, at that line. */
  function jumpFromBackstage(mid: string) {
    closeBackstage();
    tick().then(() => jumpToLine(mid));
  }

  // ── sessions within the story: end, start the next, reopen ──
  async function endSitting() {
    const sid = id;
    open = null;
    notice = '';
    try {
      sitting = await sittingEnd(sid);
      openPanel('canon');
    } catch (e) {
      notice = message(e);
    }
  }
  /** Write a digest of the session (R2): everything, or what one character perceived. */
  async function exportDigestAs(witness: { id: string; name: string } | null) {
    const sid = id;
    open = null;
    notice = '';
    try {
      const { save } = await import('@tauri-apps/plugin-dialog');
      const safe = (s: string) => s.replace(/[\\/:*?"<>|]+/g, ' ').trim() || 'story';
      const title = safe(session?.title ?? 'story');
      const path = await save({
        defaultPath: witness ? `${title} - ${safe(witness.name)} saw.json` : `${title} digest.json`,
        filters: [
          { name: 'Session digest', extensions: ['json'] },
          { name: 'Markdown note (read-only)', extensions: ['md'] }
        ]
      });
      if (!path) return;
      const kind = witness ? 'witnessed' : 'full';
      const send = /\.md$/i.test(path) ? exportDigestMarkdown : exportDigest;
      let sha: string;
      try {
        sha = await send(sid, kind, witness?.id ?? null, false, path);
      } catch (e) {
        // Gated content goes out only when asked for (D-315).
        if (!String(e).includes('explicitly')) throw e;
        if (!window.confirm('Gated content is on, so this session may hold some. Include it in the digest?')) return;
        sha = await send(sid, kind, witness?.id ?? null, true, path);
      }
      notice = `Wrote the digest to ${path.split(/[\\/]/).pop()} (sha256 ${sha.slice(0, 12)}).`;
    } catch (e) {
      notice = message(e);
    }
  }
  /** Who the "leave holding" panel is open for (REVIEW-D 2b): asked inside the
   *  page, in Kyma's own voice — the browser prompt spoke in another app's voice. */
  let leaveFor = $state<{ id: string; name: string; text: string } | null>(null);
  async function openHoldFor(c: { id: string; name: string }) {
    open = null;
    notice = '';
    let text = '';
    try {
      const { held } = await import('$lib/kyma/create/api');
      text = (await held(c.id))?.text ?? '';
    } catch {
      // A missing ledger line is not a reason not to ask what they hold.
    }
    leaveFor = { id: c.id, name: c.name, text };
  }
  /** Leave a cast member holding a state into their next session (R6), verbatim. */
  async function confirmHoldFor() {
    if (!leaveFor) return;
    const { id: cid, name, text } = leaveFor;
    leaveFor = null;
    if (!text.trim()) return;
    try {
      const { hold } = await import('$lib/kyma/create/api');
      await hold(cid, text, id);
      notice = `${name} is left holding: ${text.trim()}`;
    } catch (e) {
      notice = message(e);
    }
  }
  /** Write the story's accepted canon out as a SillyTavern chat lorebook (B1c). */
  async function exportCanon() {
    const sid = id;
    open = null;
    notice = '';
    try {
      const { save } = await import('@tauri-apps/plugin-dialog');
      const safe = (session?.title ?? 'story').replace(/[\\/:*?"<>|]+/g, ' ').trim() || 'story';
      const path = await save({ defaultPath: `${safe} canon.json`, filters: [{ name: 'SillyTavern lorebook', extensions: ['json'] }] });
      if (!path) return;
      const n = await exportStoryBook(sid, path);
      notice = `Wrote ${n} ${n === 1 ? 'fact' : 'facts'} to ${path.split(/[\\/]/).pop()}.`;
    } catch (e) {
      notice = message(e);
    }
  }
  async function reopenSitting() {
    const sid = id;
    notice = '';
    try {
      sitting = await sittingReopen(sid);
    } catch (e) {
      notice = message(e);
    }
  }
  async function startNext() {
    const sid = id;
    notice = '';
    try {
      sitting = await sittingNext(sid);
    } catch (e) {
      notice = message(e);
    }
  }

  // ── writing it down: a line, or words selected in the log ──
  /** Who says a line, for the journal: the NPC, the player, or the narrator. */
  function speakerOf(m: ChatMessage): string {
    if (m.kind === 'npc') return nameOf(m.character_id);
    if (m.kind === 'scene') return 'narrator';
    return session?.user_name ?? 'you';
  }
  function speakerOfId(mid: string): string {
    const m = session?.messages.find((x) => x.id === mid);
    return m ? speakerOf(m) : (session?.user_name ?? 'you');
  }
  /** The rendered text of one line, where its offsets count from. */
  function lineText(mid: string): HTMLElement | null {
    return log?.querySelector<HTMLElement>(`[data-mid="${CSS.escape(mid)}"] .text`) ?? null;
  }
  /** Characters from the start of a line's text to a point inside it. */
  function offsetIn(el: HTMLElement, node: Node, at: number): number {
    const pre = document.createRange();
    pre.setStart(el, 0);
    pre.setEnd(node, at);
    return pre.toString().length;
  }
  /** One piece per line the range touches: the words of that line that it covers. */
  function piecesIn(r: Range): Piece[] {
    if (!log) return [];
    const out: Piece[] = [];
    for (const el of log.querySelectorAll<HTMLElement>('[data-mid] .text')) {
      if (!r.intersectsNode(el)) continue;
      const mid = el.closest<HTMLElement>('[data-mid]')?.dataset.mid;
      if (!mid) continue;
      const full = el.textContent ?? '';
      let start = el.contains(r.startContainer) ? offsetIn(el, r.startContainer, r.startOffset) : 0;
      let end = el.contains(r.endContainer) ? offsetIn(el, r.endContainer, r.endOffset) : full.length;
      // Whole words: a drag that starts or stops mid-word keeps that word, and no space round it.
      const word = /[\p{L}\p{N}'’-]/u;
      while (start > 0 && word.test(full[start - 1]) && word.test(full[start])) start--;
      while (end < full.length && word.test(full[end]) && word.test(full[end - 1])) end++;
      while (start < end && /\s/.test(full[start])) start++;
      while (end > start && /\s/.test(full[end - 1])) end--;
      if (end <= start) continue;
      out.push({ mid, speaker: speakerOfId(mid), start, end, text: full.slice(start, end) });
    }
    return out;
  }
  function currentPieces(): Piece[] {
    const s = window.getSelection();
    if (!s || s.isCollapsed || s.rangeCount === 0) return [];
    return piecesIn(s.getRangeAt(0));
  }
  /** A whole line, as the journal keeps it: its text without the spaces round it. */
  function wholeLine(m: ChatMessage): Piece | null {
    const full = lineText(m.id)?.textContent ?? '';
    const start = full.length - full.trimStart().length;
    const end = full.trimEnd().length;
    if (end <= start) return null;
    return { mid: m.id, speaker: speakerOf(m), start, end, text: full.slice(start, end) };
  }
  /** After a selection in the log, the highlight bar sits centred above it. */
  function readSelection() {
    const s = window.getSelection();
    if (!s || s.isCollapsed || s.rangeCount === 0 || !stageEl) {
      hl = null;
      return;
    }
    const r = s.getRangeAt(0);
    if (!piecesIn(r).length) {
      hl = null;
      return;
    }
    const box = r.getBoundingClientRect();
    const at = stageEl.getBoundingClientRect();
    hl = { rect: { left: box.left - at.left, top: box.top - at.top, width: box.width, height: box.height } };
  }
  function clearSelection() {
    window.getSelection()?.removeAllRanges();
    hl = null;
  }
  function flashKept(mid: string) {
    justKept = mid;
    clearTimeout(keptTimer);
    keptTimer = setTimeout(() => (justKept = null), 3000);
  }
  /** Keep words, or a whole line, in the journal. The reply replaces the Journal's view. */
  async function keepPieces(ps: Piece[], mark: JournalMark) {
    const sid = session?.id;
    if (!sid || !ps.length) return;
    const mids = [...new Set(ps.map((p) => p.mid))];
    const ranges: JournalRange[] = ps.map((p) => ({ message_id: p.mid, start: p.start, end: p.end }));
    const quote = ps
      .map((p) => p.text)
      .join(' ')
      .trim();
    notice = '';
    try {
      jv = await journalKeep(sid, mids, ps[0].speaker, quote, ranges, mark);
      flashKept(mids[0]);
      clearSelection();
    } catch (e) {
      notice = message(e);
    }
  }
  function keepLine(m: ChatMessage, mark: JournalMark) {
    const w = wholeLine(m);
    if (w) keepPieces([w], mark);
  }
  function noteLine(m: ChatMessage) {
    const w = wholeLine(m);
    if (!w) return;
    noteDraft = { quote: w.text, messageIds: [m.id] };
    setJournal(1);
  }
  function canonLine(m: ChatMessage) {
    const w = wholeLine(m);
    if (!w) return;
    canonDraft = { text: w.text, messageId: m.id };
    openPanel('canon');
  }
  /** The highlight bar's choices, for the words selected now. */
  function pickHighlight(kind: 'clue' | 'liked' | 'note' | 'canon') {
    const ps = currentPieces();
    hl = null;
    if (!ps.length) return;
    const quote = ps
      .map((p) => p.text)
      .join(' ')
      .trim();
    const mids = [...new Set(ps.map((p) => p.mid))];
    if (kind === 'note') {
      noteDraft = { quote, messageIds: mids };
      setJournal(1);
      clearSelection();
    } else if (kind === 'canon') {
      canonDraft = { text: quote, messageId: mids[0] };
      openPanel('canon');
      clearSelection();
    } else {
      keepPieces(ps, kind);
    }
  }
  /** Use in Create: the phrase is recorded as sent. Create's own side is not built yet, so the target is empty. */
  async function useInCreate(e: JournalEntry, as: UseAs) {
    const sid = session?.id;
    if (!sid) return;
    jv = await journalUse(sid, e.id, as, '');
  }
  /** Click or Enter selects a line; again deselects it. */
  function pickLine(mid: string) {
    selected = selected === mid ? null : mid;
    armed = null;
  }
  /** Esc drops the selection, the highlight and an armed Rewind. */
  function onEsc(e: KeyboardEvent) {
    if (e.key !== 'Escape') return;
    open = null;
    selected = null;
    armed = null;
    hl = null;
    switchFor = null;
  }

  // The log's pointer and key handling, attached here so the lines carry no
  // handlers of their own. A click selects a line unless words are selected or
  // the click was on a control; a press in the log clears the highlight bar.
  $effect(() => {
    const el = log;
    if (!el) return;
    const onClick = (e: MouseEvent) => {
      const t = e.target as Element;
      if (t.closest('button, a, textarea, input, .editor, .row')) return;
      const line = t.closest<HTMLElement>('[data-pick]');
      if (!line?.dataset.mid) return;
      const s = window.getSelection();
      if (s && !s.isCollapsed) return;
      pickLine(line.dataset.mid);
    };
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      if (e.key === 'Enter' && t.hasAttribute('data-pick') && t.dataset.mid) {
        e.preventDefault();
        pickLine(t.dataset.mid);
      }
    };
    const onDown = () => (hl = null);
    const onUp = () => readSelection();
    el.addEventListener('click', onClick);
    el.addEventListener('keydown', onKey);
    el.addEventListener('mousedown', onDown);
    el.addEventListener('mouseup', onUp);
    el.addEventListener('keyup', onUp);
    return () => {
      el.removeEventListener('click', onClick);
      el.removeEventListener('keydown', onKey);
      el.removeEventListener('mousedown', onDown);
      el.removeEventListener('mouseup', onUp);
      el.removeEventListener('keyup', onUp);
    };
  });

  // The underlines: wrap each kept range in the lines on show. A re-render of a
  // line (a reply, an edit, a new view of the journal) clears them, so this runs
  // again after every change to the log or the journal.
  $effect(() => {
    void jv;
    void session;
    void typing;
    tick().then(paintKept);
  });
  function paintKept() {
    if (!log || !jv) return;
    for (const e of jv.entries) {
      for (const r of e.ranges) {
        const el = lineText(r.message_id);
        if (el) wrapKept(el, r.start, r.end);
      }
    }
  }
  /** Wrap the characters [start, end) of an element's text in span.kept, text node by text node. */
  function wrapKept(root: HTMLElement, start: number, end: number) {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const hits: { node: Text; s: number; e: number }[] = [];
    let pos = 0;
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      const t = n as Text;
      const s = pos;
      const e = pos + t.data.length;
      pos = e;
      if (e > start && s < end && !t.parentElement?.classList.contains('kept')) hits.push({ node: t, s, e });
    }
    for (const { node, s, e } of hits) {
      const a = Math.max(start, s) - s;
      const b = Math.min(end, e) - s;
      let part = node;
      if (b < node.data.length) part.splitText(b);
      if (a > 0) part = part.splitText(a);
      const span = document.createElement('span');
      span.className = 'kept';
      part.parentNode?.insertBefore(span, part);
      span.appendChild(part);
    }
  }

  const pickable = (m: ChatMessage) => !m.id.startsWith('pending-');

  /** In a chat with Kyma alone: tests waiting, so the test table is one tap away. */
  let testsWaiting = $state(0);
  const onlyCharacter = $derived(session?.cast.length === 1 ? session.cast[0].id : null);
  $effect(() => {
    const only = onlyCharacter;
    testsWaiting = 0;
    if (!testerOn() || !only) return;
    assistantEnsure()
      .then((guide) => (guide === only ? guideTestsWaiting() : 0))
      .then((n) => (testsWaiting = n))
      .catch(() => {});
  });
  async function openTestTable() {
    try {
      const s = await guideTestTable(session?.user_name ?? '');
      // This page loads its session once, on mount: a fresh load opens the new one.
      location.assign(`/session?id=${encodeURIComponent(s.id)}`);
    } catch (e) {
      noteError = message(e);
    }
  }

  // ── Tester tools: bug notes Kyma drafts, and ⚑ Report on a line ──
  /** Notes Kyma drafted in a guide line. */
  const notesFrom = (gid: string) => session?.notes.filter((n) => n.guide_message_id === gid) ?? [];
  /** Notes reported straight from a line. */
  const reportsOn = (mid: string) => session?.notes.filter((n) => n.message_id === mid && !n.guide_message_id) ?? [];
  /** A draft's fields as you edit them, by note id. */
  let noteEdits = $state<Record<string, Pick<TestNote, 'title' | 'tried' | 'expected' | 'happened'>>>({});
  // A draft's fields start as Kyma wrote them.
  $effect(() => {
    for (const n of session?.notes ?? []) {
      if (n.status === 'draft' && !untrack(() => noteEdits[n.id])) {
        noteEdits[n.id] = { title: n.title, tried: n.tried, expected: n.expected, happened: n.happened };
      }
    }
  });
  const editsOf = (n: TestNote) => noteEdits[n.id] ?? { title: n.title, tried: n.tried, expected: n.expected, happened: n.happened };
  let noteError = $state('');
  /** A filed or set-aside note's edits are no longer drafts. */
  const forgetNote = (n: TestNote) => (['title', 'tried', 'expected', 'happened'] as const).forEach((f) => clearDraft(`bug-note:${n.id}:${f}`));
  async function fileNote(n: TestNote) {
    noteError = '';
    try {
      session = await guideNoteFile(n.id, editsOf(n), prefs.notesDir);
      delete noteEdits[n.id];
      forgetNote(n);
    } catch (e) {
      noteError = message(e);
    }
  }
  async function discardNote(n: TestNote) {
    try {
      session = await guideNoteDiscard(n.id);
      forgetNote(n);
    } catch (e) {
      noteError = message(e);
    }
  }
  /** The line whose Report box is open, and what you wrote. */
  let reportingId = $state<string | null>(null);
  let reportText = $state('');
  async function sendReport(m: ChatMessage) {
    if (!session || !reportText.trim()) return;
    noteError = '';
    try {
      session = await guideReport(session.id, m.id, reportText, opts, prefs.notesDir);
      reportingId = null;
      reportText = '';
      clearDraft(`report:${m.id}`);
    } catch (e) {
      noteError = message(e);
    }
  }
  const sessionN = $derived(sitting?.n ?? 1);
  /** The wrap card shows at the top of the panel once the session has ended. */
  const wrapCard = $derived(
    sitting?.ended
      ? { n: sitting.n, sandbox: sp.recording === 'sandbox', onreview: () => openPanel('canon'), onreopen: reopenSitting }
      : null
  );
  /** A source chip: bring that line into view and mark it for a moment. */
  function jumpToLine(id: string) {
    const m = log?.querySelector<HTMLElement>(`[data-mid="${CSS.escape(id)}"]`);
    if (!log || !m) return;
    smoothUntil = stamp() + 1200;
    intent = Math.max(0, m.offsetTop - log.clientHeight / 3);
    log.scrollTo({ top: intent, behavior: reduced() ? 'auto' : 'smooth' });
    m.classList.remove('found');
    void m.offsetWidth;
    m.classList.add('found');
    setTimeout(() => m.classList.remove('found'), 2200);
  }
  /** The composer's dice: your next line is an attempt at this difficulty. */
  let rollAs = $state<Difficulty | null>(null);
  const DIFFICULTIES: Difficulty[] = ['easy', 'moderate', 'hard'];
  const OUTCOME: Record<Check['outcome'], string> = {
    critical: 'Critical success',
    success: 'Success',
    cost: 'Success, at a cost',
    failure: 'Failure',
    fumble: 'Critical failure'
  };
  const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);
  const speaking = $derived(waitingFor ? waitingFor.id : typing ? (lastNpc?.character_id ?? null) : null);

  function keepPrefs() {
    saveSessionPrefs(id, $state.snapshot(sp));
  }

  // Each session keeps its own unsent line. Restore it whenever the session
  // changes; on the way out, save the last text at once so nothing is lost.
  $effect(() => {
    const sid = id;
    draft = sid ? loadDraft(sid) : '';
    tick().then(autosize);
    return () => {
      clearTimeout(draftTimer);
      if (sid) saveDraft(sid, untrack(() => draft));
    };
  });

  /** Save the draft shortly after the player stops typing. */
  function queueDraft() {
    const sid = id;
    clearTimeout(draftTimer);
    if (sid) draftTimer = setTimeout(() => saveDraft(sid, draft), 300);
  }

  /** Mirrors the backend responder rule, only to say who's replying. */
  function likelyResponder(text: string): { id: string | null; name: string } {
    if (!session || !session.cast.length) return { id: null, name: 'Someone' };
    const pick = (cid: string) => ({ id: cid, name: nameOf(cid) });
    const target = chatTarget();
    if (target) return pick(target);
    if (session.cast.length === 1) return pick(session.cast[0].id);
    const words = text.toLowerCase().split(/[^\p{L}\p{N}]+/u);
    const first = (n: string) => n.toLowerCase().split(/[^\p{L}\p{N}]+/u).find(Boolean) ?? '';
    const named = session.cast.find((c) => words.includes(first(c.name)));
    if (named) return pick(named.id);
    return pick(lastSpeaker ?? session.cast[0].id);
  }

  // ── scrolling: driven from the handlers that change the log ──
  function onScroll() {
    if (!log) return;
    if (reading()) intent = log.scrollTop;
    else if (Math.abs(log.scrollTop - intent) > 1) {
      // Nobody scrolled: put the reader back where they were.
      restore();
      return;
    }
    if (log.scrollHeight - log.scrollTop - log.clientHeight < 60) newBelow = false;
    const m = log.querySelector<HTMLElement>('[data-last-npc]');
    showJump = !!m && m.offsetTop < log.scrollTop - 8 && m.offsetTop + m.offsetHeight > log.scrollTop + 40;
    look();
  }
  /** Your own line is the one time the log moves: down to where you wrote. */
  async function toBottom(smooth = true) {
    await tick();
    if (!log) return;
    intent = Math.max(0, log.scrollHeight - log.clientHeight);
    smoothUntil = smooth ? stamp() + 1200 : 0;
    log.scrollTo({ top: log.scrollHeight, behavior: smooth ? 'smooth' : 'auto' });
    newBelow = false;
  }
  /** New lines arrived below the view: the log never scrolls itself while
   *  replies and rolls come in (Erah, 10-15); a pill offers to go down. */
  let newBelow = $state(false);
  async function noteBelow() {
    await tick();
    if (log && log.scrollHeight - log.scrollTop - log.clientHeight > 60) newBelow = true;
  }
  /** The combat log's line: scroll the chat to its roll card. */
  function jumpTo(mid: string) {
    const m = log?.querySelector<HTMLElement>(`[data-mid="${CSS.escape(mid)}"]`);
    if (log && m) {
      smoothUntil = stamp() + 1200;
      intent = Math.max(0, m.offsetTop - 40);
      log.scrollTo({ top: intent, behavior: 'smooth' });
      m.classList.add('flash');
      setTimeout(() => m.classList.remove('flash'), 1400);
    }
  }
  function jumpToStart() {
    const m = log?.querySelector<HTMLElement>('[data-last-npc]');
    if (log && m) {
      smoothUntil = stamp() + 1200;
      intent = Math.max(0, m.offsetTop - 20);
      log.scrollTo({ top: m.offsetTop - 20, behavior: 'smooth' });
    }
  }

  // ── a reply flowing in: words fade up in turn, top to bottom ──
  const reduced = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
  let flowTimer: ReturnType<typeof setTimeout> | undefined;
  async function flowIn(m: ChatMessage | undefined, skipWords = 0) {
    if (!m || m.kind !== 'npc' || reduced()) return;
    const flow = flowHtml(m.content, skipWords);
    typing = { id: m.id, html: flow.html };
    await tick();
    noteBelow();
    clearTimeout(flowTimer);
    flowTimer = setTimeout(finishTyping, flow.ms);
  }
  function finishTyping() {
    clearTimeout(flowTimer);
    typing = null;
    onScroll();
    input?.focus();
  }
  function skipTyping(m: ChatMessage) {
    if (typing?.id === m.id) finishTyping();
  }

  // ── lines arriving while a turn runs: the engine's rolls show at once ──
  // The backend announces each line as it is stored, so a roll Kyma made is
  // on screen the moment the engine settles it, apart from the model's
  // slower reply. The turn's final result then reconciles the whole log.
  const flowed = new Set<string>();
  /** Your own line is out and its turn is running. */
  let sending = false;
  $effect(() => {
    const sid = id;
    let stop = () => {};
    let gone = false;
    onChatLine((s, m) => lineIn(s, sid, m)).then((f) => (gone ? f() : (stop = f)));
    return () => {
      gone = true;
      stop();
    };
  });
  function lineIn(sid: string, mine: string, m: ChatMessage) {
    if (!session || sid !== mine || sid !== session.id || session.messages.some((x) => x.id === m.id)) return;
    // Your own line was shown as pending; the stored one takes its place.
    const rest = m.kind === 'pc' || m.kind === 'aside' ? session.messages.filter((x) => !(x.id.startsWith('pending-') && x.content === m.content)) : session.messages;
    session.messages = [...rest, m];
    if (m.kind === 'check') rollPending = false;
    // The roll you asked for with your own line is part of that send: bring
    // it into view with the line. Everything else lands below the view.
    if (m.kind === 'check' && !m.character_id && sending) toBottom(true);
    else noteBelow();
    if (m.kind === 'npc') {
      flowed.add(m.id);
      flowIn(m);
    }
  }

  async function run(who: { id: string | null; name: string }, go: () => Promise<Turn>, continueFrom = 0) {
    failure = '';
    open = null;
    cancelEdit();
    waitingFor = who;
    noteBelow();
    try {
      const t = await go();
      session = t.session;
      const last = t.session.messages.at(-1);
      cutOff = t.cut_off && last?.kind === 'npc' ? last.id : null;
      waitingFor = null;
      await tick();
      if (last && (continueFrom || !flowed.has(last.id))) flowIn(last, continueFrom);
    } catch (e) {
      failure = message(e);
      // The player's line was saved before the reply failed; show the log as stored.
      session = await getSession(id).catch(() => session);
    } finally {
      waitingFor = null;
      rollPending = false;
      sending = false;
      if (!typing) {
        noteBelow();
        input?.focus();
      }
    }
  }

  function submit(e?: Event) {
    e?.preventDefault();
    if (!session || busy) return;
    const text = draft.trim();
    // Out of character in a fight: to Kyma, not the cast, and allowed between turns (r4 §2.2).
    const toKyma = !!fight?.active && !!text && isAside(text);
    if (fight?.active && !toKyma && (!fight.mine || fight.busy || (!text && !move))) return;
    if (toKyma && fight?.busy) return;
    draft = '';
    // The sent line is no longer a draft.
    clearTimeout(draftTimer);
    saveDraft(id, '');
    // Measure after the cleared value reaches the box, or it keeps the
    // sent line's height.
    tick().then(autosize);
    cutOff = null;
    if (toKyma && fight) {
      toBottom(true);
      fight.aside(text).then(() => {
        if (fight?.error) draft = text;
      });
      return;
    }
    if (fight?.active) {
      // In a fight your words are your move: Kyma reads which move, on whom
      // and how well it's described; the engine rolls. Talk goes as a line.
      const picked = move;
      move = null;
      toBottom(true);
      fight.say(text, picked, target).then((r) => {
        if (r === 'talk') sendLine(text);
        else if (r === 'failed') draft = text;
      });
      return;
    }
    sendLine(text);
  }

  function sendLine(text: string) {
    if (!session) return;
    // Your own line is the one time the log moves: to where you just wrote.
    toBottom(true);
    const who = likelyResponder(text);
    if (text) {
      // Show the line now; the backend stores it before asking for a reply.
      const now = new Date().toISOString();
      session.messages = [
        ...session.messages,
        {
          id: `pending-${now}`,
          seq: -1,
          kind: 'pc',
          character_id: null,
          content: text,
          created_at: now,
          event_seq: null,
          edited: false,
          beat: null,
          test: false
        }
      ];
    }
    const attempt = text && rollAs ? { difficulty: rollAs } : null;
    rollPending = !!attempt;
    rollAs = null;
    sending = true;
    run(who, () => send(session!.id, text, chatTarget(), opts, attempt));
    confirmWho(text);
  }

  /** The guess above is instant; the backend knows readings, so ask it who
   *  the line actually stirs and correct "… is replying" if it differs. */
  function confirmWho(text: string) {
    if (!session || session.cast.length < 2 || target) return;
    const asked = waitingFor;
    nextSpeaker(session.id, text, null, play.who)
      .then((n) => {
        if (asked && waitingFor === asked && asked.id !== n.id) waitingFor = { id: n.id, name: n.name };
      })
      .catch(() => {});
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) submit(e);
  }

  function autosize() {
    if (!input) return;
    input.style.height = 'auto';
    input.style.height = `${Math.min(input.scrollHeight, window.innerHeight * 0.3)}px`;
    // Collapsing the box to measure it lets the log clamp for a moment; the
    // log puts the reader back (see `restore`).
  }

  function tryAgain() {
    if (!session) return;
    run(likelyResponder(''), () => send(session!.id, '', chatTarget(), opts));
    confirmWho('');
  }

  function retryLast() {
    if (!session || !lastNpc) return;
    const who = { id: lastNpc.character_id, name: nameOf(lastNpc.character_id) };
    session.messages = session.messages.slice(0, -1);
    cutOff = null;
    run(who, () => retry(session!.id, opts));
  }

  function continueLast() {
    if (!session || !lastNpc) return;
    const from = wordCount(lastNpc.content);
    cutOff = null;
    run({ id: lastNpc.character_id, name: nameOf(lastNpc.character_id) }, () => continueReply(session!.id, opts), from);
  }

  // ── Rewind, Retry and Edit: in the row of the selected line ──
  /** Dropping the armed Rewind when focus leaves its button. */
  function disarm(mid: string) {
    if (armed === mid) armed = null;
  }

  /** First click arms "Rewind here?"; the second rewinds. */
  function onRewind(m: ChatMessage) {
    if (armed !== m.id) {
      armed = m.id;
      return;
    }
    rewindTo(m);
  }

  async function rewindTo(m: ChatMessage) {
    const sid = session?.id;
    if (!sid || busy) return;
    armed = null;
    failure = '';
    try {
      session = await rewind(sid, m.id);
      cutOff = null;
      await toBottom(true);
    } catch (e) {
      failure = message(e);
    }
  }

  function startEdit(m: ChatMessage) {
    armed = null;
    editingId = m.id;
    editText = m.content;
  }

  // ── Read as: how Kyma read a line of yours, and your one-tap fix (D-121) ──
  const BEAT_WORD: Record<string, string> = { say: 'said', do: 'did', think: 'thought', ooc: 'aside', prose: 'narrated' };
  const NEXT_KIND: Record<string, Beat['kind']> = { do: 'say', say: 'think', think: 'do', prose: 'think' };

  /** Your line, as shown: thoughts marked with braces, or found by its reading. */
  const pcHtml = (m: ChatMessage) => mark(proseHtml(withThoughts(m.content, readingOf(m)?.beats ?? null), true));

  /** The reply below this line answered it, so a fix can ask again. */
  const answeredLast = (m: ChatMessage) => {
    const msgs = session?.messages ?? [];
    const lastPc = [...msgs].reverse().find((x) => x.kind === 'pc');
    return lastPc?.id === m.id && !!lastNpc;
  };

  async function openReading(m: ChatMessage) {
    const sid = session?.id;
    if (!sid) return;
    armed = null;
    try {
      readingBeats = await turnBeats(sid, m.id);
      readingId = m.id;
    } catch (e) {
      failure = message(e);
    }
  }

  function flipBeat(i: number) {
    const b = readingBeats[i];
    if (b.kind === 'ooc') return;
    readingBeats[i] = { ...b, kind: NEXT_KIND[b.kind] };
  }

  async function saveReading(andRetry: boolean) {
    const sid = session?.id;
    const mid = readingId;
    if (!sid || !mid) return;
    try {
      session = await setTurn(sid, mid, readingBeats.map((b) => (b.kind === 'prose' ? { ...b, kind: 'do' } : b)));
      readingId = null;
      if (andRetry) retryLast();
    } catch (e) {
      failure = message(e);
    }
  }

  function cancelEdit() {
    if (editingId) clearDraft(`line-edit:${editingId}`);
    editingId = null;
    editText = '';
  }

  async function saveEdit() {
    const sid = session?.id;
    const mid = editingId;
    if (!sid || !mid || !editText.trim()) return;
    try {
      session = await editMessage(sid, mid, editText);
      cancelEdit();
    } catch (e) {
      failure = message(e);
    }
  }

  function onEditKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      cancelEdit();
    } else if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && !e.isComposing) {
      e.preventDefault();
      saveEdit();
    }
  }

  /** Sizes the edit box to its text and puts the caret at the end. */
  function editor(node: HTMLTextAreaElement) {
    const fit = () => {
      node.style.height = 'auto';
      node.style.height = `${node.scrollHeight}px`;
    };
    node.addEventListener('input', fit);
    fit();
    node.focus();
    node.setSelectionRange(node.value.length, node.value.length);
    return { destroy: () => node.removeEventListener('input', fit) };
  }

  /** Move to Trash (D-249): no confirm, since Play offers Undo and the Trash keeps it 30 days. */
  async function remove() {
    if (!session) return;
    const id = session.id;
    try {
      await trashSessions([id], true);
      goto(`/play?trashed=${encodeURIComponent(id)}`);
    } catch (e) {
      failure = message(e);
    }
  }

  /** Branch (D-250): a new session copied up to this line (the last when
   * none) with what was true then; this one stays as it is. */
  async function branchAt(m: ChatMessage | null) {
    if (!session) return;
    open = null;
    try {
      const b = await branchSession(session.id, m?.id ?? null);
      // This page loads its session once, on mount: a fresh load opens the branch.
      location.assign(`/session?id=${encodeURIComponent(b.id)}`);
    } catch (e) {
      failure = message(e);
    }
  }

  /** Star: you like it and keep it; it doesn't move (D-251). */
  async function toggleStar() {
    if (!session) return;
    const on = !session.starred;
    open = null;
    try {
      await starSessions([session.id], on);
      session = { ...session, starred: on };
    } catch (e) {
      failure = message(e);
    }
  }

  function toggle(which: typeof open) {
    open = open === which ? null : which;
    if (open === 'model' && models.status !== 'loading') loadModels();
  }

  async function loadModels() {
    models = { status: 'loading', list: [], error: '' };
    setups = await setupList().catch(() => []);
    try {
      models = { status: 'ok', list: await llmCheck('chat'), error: '' };
    } catch (e) {
      models = { status: 'fail', list: [], error: message(e) };
    }
  }

  function pickModel(m: string | null) {
    sp.model = m;
    keepPrefs();
    open = null;
  }

  /** Bind the chat lane to a saved setup. The session's own model pick is cleared, since it named the old server's model. */
  async function pickSetup(s: ModelSetup) {
    setupError = '';
    try {
      await laneBind('chat', s.id);
      sp.model = null;
      keepPrefs();
      lane = (await llmStatus()).chat;
      models = { status: 'idle', list: [], error: '' };
      open = null;
    } catch (e) {
      setupError = message(e);
    }
  }

  /** The Connect card finished: bind the new setup to Chat and refresh the status. */
  async function chatConnected(s: ModelSetup) {
    connecting = false;
    setupError = '';
    try {
      await laneBind('chat', s.id);
      lane = (await llmStatus()).chat;
      models = { status: 'idle', list: [], error: '' };
    } catch (e) {
      setupError = message(e);
    }
  }

  function setLength(v: SessionPrefs['length']) {
    sp.length = v;
    keepPrefs();
  }

  function onWindowPointer(e: PointerEvent) {
    if (open && !(e.target as Element).closest('[data-pop]')) open = null;
  }

  /** A fight can target a foe; only a cast member can be spoken to. */
  function chatTarget(): string | null {
    return target && session?.cast.some((c) => c.id === target) ? target : null;
  }

  function setTarget(cid: string | null) {
    target = cid;
    switchFor = null;
    input?.focus();
  }

  // In-session version switch (F3). `who` is 'pc' for the player-character or a
  // cast member's id; the family listed is the same source the Reader dropdown
  // uses. Switching moves only the member row (or pc_id); history carries.
  async function toggleSwitch(who: string) {
    if (switchFor === who) {
      switchFor = null;
      return;
    }
    switchFor = who;
    switchError = '';
    const charId = who === 'pc' ? session?.pc?.id ?? null : who;
    if (!charId) {
      switchVersions = [];
      return;
    }
    try {
      switchVersions = await listVersions(charId);
    } catch (e) {
      switchError = String(e);
      switchVersions = [];
    }
  }
  async function pickSwitch(who: string, fromCharId: string, v: VersionRef) {
    if (!session || switching) return;
    switching = true;
    switchError = '';
    switchFor = null;
    try {
      session = who === 'pc' ? await switchPlayerVersion(session.id, v.id) : await switchMemberVersion(session.id, fromCharId, v.id);
    } catch (e) {
      switchError = String(e);
    } finally {
      switching = false;
    }
  }

  /** Fold long replies: reports whether a body overflows its clamp. */
  function measure(node: HTMLElement, mid: string) {
    const check = () => (overflowing[mid] = node.scrollHeight > node.clientHeight + 4);
    const ro = new ResizeObserver(check);
    ro.observe(node);
    check();
    return { destroy: () => ro.disconnect() };
  }

  const shown = (m: ChatMessage) => (typing?.id === m.id ? typing.html : mark(proseHtml(m.content)));
  // A reply folds while it arrives too: in preview modes the rest flows in
  // under the fold, out of sight.
  const folded = (m: ChatMessage) => foldLines > 0 && !expanded[m.id];
  const moreParas = (m: ChatMessage) => Math.max(1, paragraphs(m.content) - (foldLines === 4 ? 1 : 2));
  const stateOf = (cid: string) =>
    waitingFor?.id === cid ? 'replying' : target === cid ? 'talking to' : lastSpeaker === cid ? 'spoke last' : 'here';

  const scenario = $derived.by(() => {
    if (!session) return '';
    const c = session.cast.map((m) => cardOf(m.id)).find((c) => c?.scenario.trim());
    return c ? resolveMacros(c.scenario.trim(), c.name, session.user_name) : '';
  });
  /** As DM your line is a monster's move: name it by who acted on it. */
  const playedAs = (i: number): string | null => {
    const n = session?.messages[i + 1];
    const cl = n?.kind === 'combat' ? combatOf(n.content) : null;
    if (cl?.event !== 'act' || !cl.actor || cl.actor === fight?.view?.player_id) return null;
    return fight?.st?.fighters.find((f) => f.entrant.id === cl.actor)?.entrant.name ?? null;
  };
  const fighterName = (fid: string | null) => fight?.st?.fighters.find((f) => f.entrant.id === fid)?.entrant.name ?? (fid ? nameOf(fid) : '');
  const rollingLabel = $derived(
    fight?.resolving ? fight.working : rollPending ? 'Rolling for you' : null
  );
  const placeholder = $derived.by(() => {
    if (fight?.active) {
      if (fight.busy || !fight.mine) return fight.working || 'Waiting on the round… ((Kyma, …)) still reaches Kyma';
      const on = target ? ` to ${fighterName(target)}` : '';
      if (fight.view?.stale) return `${fight.view.stale} What now${on}?`;
      return fight.st?.dm
        ? `Round ${fight.st.round}: what does ${fight.actor?.entrant.name} mean to do${on}?`
        : `Round ${fight.st?.round}: what do you mean to do${on}? Everyone acts in initiative order.`;
    }
    return target ? `What do you do with ${nameOf(target)}?` : 'Say or do something…';
  });
  const draftHasOoc = $derived(/\(\([\s\S]*?\)\)/.test(draft));
  // Settings opens with a way straight back to this session.
  const settingsHref = $derived(`/settings?from=${encodeURIComponent(`/session?id=${id}`)}`);
  const castFaces = $derived((session?.cast ?? []).slice(0, 3));
</script>

<svelte:window onresize={autosize} onpointerdown={onWindowPointer} onkeydown={onEsc} />

{#snippet versionPop(charId: string, who: string)}
  <div class="k-popover switch-pop" role="listbox" aria-label="Versions">
    {#if switchError}<p class="switch-err" role="alert">✕ {switchError}</p>{/if}
    {#each switchVersions as v (v.id)}
      <button
        role="option"
        aria-selected={v.id === charId}
        aria-label="v{v.version} · {v.created_at.slice(0, 10)} · {v.source_name} · {v.hash8}{v.status === 'active' ? ' · head' : ''}"
        class="switch-opt"
        class:current={v.id === charId}
        disabled={v.id === charId || switching}
        onclick={() => pickSwitch(who, charId, v)}
      >
        <span class="switch-label">v{v.version} · {v.created_at.slice(0, 10)} · {v.source_name} · {v.hash8}</span>
        {#if v.status === 'active'}<span class="switch-now">head</span>{/if}
      </button>
    {/each}
    {#if !switchVersions.length && !switchError}<p class="switch-empty">No other versions of this character.</p>{/if}
  </div>
{/snippet}

<div class="room">
<div class="session" class:away={backstage} inert={backstage}>
  <header class="bar">
    <a aria-label="Kyma: back to Play" class="wordmark" href="/play" title="Back to Play">kyma</a>
    {#if session}<span class="title">{session.title}{#if session.starred}<span class="title-star" title="Starred"> ★</span>{/if}</span>{/if}
    {#if session && sp.designer}<span class="designer-chip">TESTING · DESIGNER VIEW</span>{/if}
    {#if fight?.active}<span class="enc-chip">⚔ Encounter · round {fight.st?.round}</span>{:else if fight?.setup}<span class="enc-chip">⚔ Setting up a fight</span>{/if}
    <span class="spacer"></span>
    {#if session}
      <div class="anchor" data-pop>
        <button aria-label="Model"
          class="model-btn"
          class:off={lane && !lane.configured}
          onclick={() => toggle('model')}
          aria-expanded={open === 'model'}
          aria-haspopup="dialog"
          title="Choose the model that voices this session"
        >
          <span class="diamond" aria-hidden="true"></span>{modelLabel} ▾
        </button>
        {#if ctx && prefs.showMeter}
          <span class="meter" class:over={ctxUsed > ctx.budget} title={ctxTitle} role="meter" aria-label="Context for the next reply"
            aria-valuemin={0} aria-valuemax={ctx.budget} aria-valuenow={ctxUsed}
            ><span class="meter-bar"><span style:width="{Math.min(100, (ctxUsed / ctx.budget) * 100)}%"></span></span
            >≈{kfmt(tok(ctxUsed))}/{kfmt(tok(ctx.budget))}{#if ctxNote}<span class="meter-note" class:failed={!!ctx.summary_error}
                >· {ctxNote}</span
              >{/if}</span
          >
        {/if}
        {#if open === 'model'}
          <div class="pop model-pop" role="dialog" aria-label="Voiced by">
            <span class="k-label">Voiced by</span>
            <span class="k-label">Your setups</span>
            {#if setups.length}
              {#each setups as s (s.id)}
                <button aria-label="Setup: {s.name}" class="opt" role="menuitemradio" aria-checked={lane?.setup_id === s.id} onclick={() => pickSetup(s)}>
                  <span class="tick">{lane?.setup_id === s.id ? '✓' : ''}</span>
                  <span class="opt-body"><b>{s.name}</b><span class="mono">{s.model}</span></span>
                </button>
              {/each}
            {:else}
              <span class="muted">No saved setups yet. Add one in Settings.</span>
            {/if}
            {#if setupError}<span class="fail">✕ {setupError}</span>{/if}
            <div class="sep" role="separator"></div>
            {#if lane && !lane.configured}
              <p class="kyma-line">
                No model is connected. Set <code>{lane.setup_hint}</code> in <code>.env</code>, then restart Kyma.
              </p>
            {:else}
              <button aria-label="Model: lane default" class="opt" role="menuitemradio" aria-checked={sp.model === null} onclick={() => pickModel(null)}>
                <span class="tick">{sp.model === null ? '✓' : ''}</span>
                <span class="opt-body"><b>Lane default</b><span class="mono">{lane?.model ?? 'whatever the server serves'}</span></span>
              </button>
              {#if models.status === 'loading'}
                <span class="muted">◌ Asking the server what it serves…</span>
              {:else if models.status === 'fail'}
                <span class="fail">✕ {models.error}</span>
              {:else}
                {#each models.list.filter((m) => m !== lane?.model) as m (m)}
                  <button aria-label="Model: {m}" class="opt" role="menuitemradio" aria-checked={sp.model === m} onclick={() => pickModel(m)}>
                    <span class="tick">{sp.model === m ? '✓' : ''}</span>
                    <span class="opt-body mono">{m}</span>
                  </button>
                {/each}
                {#if models.status === 'ok' && models.list.filter((m) => m !== lane?.model).length === 0}
                  <span class="muted">This server serves only the default model.</span>
                {/if}
              {/if}
              <span class="note">Saved for this session. The lane default is the setup or <code>.env</code> chosen in Settings.</span>
            {/if}
            <a aria-label="Connection settings" class="link" href={settingsHref}>Connection settings ▸</a>
          </div>
        {/if}
      </div>
      <div class="anchor" data-pop>
        <button class="aa" class:on={open === 'read'} onclick={() => toggle('read')} aria-expanded={open === 'read'} aria-label="Reading settings">Aa</button>
        {#if open === 'read'}
          <div class="pop read-pop" role="dialog" aria-label="Reading">
            <span class="k-label">Reading</span>
            <ReadingMenu length={sp.length} onlength={setLength} />
          </div>
        {/if}
      </div>
      <button aria-label="Journal" class="journal-word" class:on={journal !== 0} aria-pressed={journal !== 0} onclick={toggleJournal}>Journal</button>
      <div class="anchor" data-pop>
        <button class="more" onclick={() => toggle('more')} aria-expanded={open === 'more'} aria-label="More">⋯</button>
        {#if open === 'more'}
          <div class="pop more-pop" role="menu">
            <button aria-label="Session settings" class="item" role="menuitem" onclick={() => ((settingsOpen = true), (open = null))}>Session settings…</button>
            <button aria-label="Designer view" class="item" role="menuitemcheckbox" aria-checked={sp.designer} onclick={toggleDesigner}>
              <span>Designer view</span><span class="mini">{sp.designer ? 'ON' : 'OFF'}</span>
            </button>
            {#if sitting?.ended}
              <button aria-label="Reopen chapter {sessionN}" class="item" role="menuitem" onclick={() => ((open = null), reopenSitting())}>Reopen chapter {sessionN}</button>
            {:else}
              <button aria-label="End chapter {sessionN}" class="item" role="menuitem" disabled={busy} onclick={endSitting}>End chapter {sessionN}</button>
            {/if}
            <button aria-label="Export the story's canon as a lorebook" class="item" role="menuitem" onclick={exportCanon}>Export canon as a lorebook…</button>
            <button aria-label="Export the session digest" class="item" role="menuitem" onclick={() => exportDigestAs(null)}>Export the session digest…</button>
            {#each session.cast as c (c.id)}
              <button aria-label="Export what {c.name} saw" class="item" role="menuitem" onclick={() => exportDigestAs(c)}>Export what {c.name} saw…</button>
            {/each}
            {#each session.cast as c (c.id)}
              <button aria-label="Leave {c.name} holding a state" class="item" role="menuitem" onclick={() => openHoldFor(c)}>Leave {c.name} holding…</button>
            {/each}
            <div class="sep" role="separator"></div>
            <a aria-label="Back to Play" class="item" href="/play" role="menuitem">← Back to Play</a>
            <a aria-label="Settings" class="item" href={settingsHref} role="menuitem">Settings</a>
            <button aria-label="Branch from the last line" class="item" role="menuitem" disabled={busy} onclick={() => branchAt(null)} title="A new session that starts as a copy of this one. This one stays as it is.">⑂ Branch from here</button>
            <button aria-label={session.starred ? 'Unstar this session' : 'Star this session'} class="item" role="menuitem" onclick={toggleStar}>
              {session.starred ? '☆ Unstar' : '★ Star'}
            </button>
            <button aria-label="Move this session to Trash" class="item danger" onclick={remove} role="menuitem">Move to Trash</button>
          </div>
        {/if}
      </div>
    {/if}
  </header>

  {#if session && !fight?.open}
    <div class="edge left" data-pop>
      <button aria-label="Party" class="pill" onclick={() => toggle('party')} aria-expanded={open === 'party'}>
        <span class="stack" aria-hidden="true">
          <span class="dot you-dot"></span>
          {#each castFaces as m (m.id)}
            {@const c = cardOf(m.id)}
            {#if c}<Portrait card={c} size={22} ring="1.5px solid var(--edge)" />{:else}<span class="dot"></span>{/if}
          {/each}
        </span>
        Party {open === 'party' ? '◂' : '▸'}
      </button>
      {#if open === 'party'}
        <div class="panel party" role="dialog" aria-label="Who's here">
          <div class="who-anchor" data-pop>
            <button aria-label="Talk to everyone" class="who-row" onclick={() => setTarget(null)}>
              {#if session.pc && cardOf(session.pc.id)}
                <Portrait card={cardOf(session.pc.id)!} size={34} ring="1.5px solid var(--edge)" />
              {:else}
                <span class="face you-face">{session.user_name.trim()[0] ?? '?'}</span>
              {/if}
              <span class="who-body"><b class="you-name">{session.user_name}</b><span class="sub">{session.pc ? 'you · your character' : 'you'}</span></span>
            </button>
            {#if session.pc}
              <button
                aria-label="Switch your character to another version"
                class="who-switch"
                aria-haspopup="listbox"
                aria-expanded={switchFor === 'pc'}
                title="Switch to version N"
                onclick={() => toggleSwitch('pc')}
                >⇄</button
              >
              {#if switchFor === 'pc'}{@render versionPop(session.pc.id, 'pc')}{/if}
            {/if}
          </div>
          {#each session.cast as m (m.id)}
            {@const c = cardOf(m.id)}
            <div class="who-anchor" data-pop>
              <button aria-label="Talk to {m.name}" class="who-row" class:targeted={target === m.id} onclick={() => setTarget(target === m.id ? null : m.id)}>
                {#if c}<Portrait card={c} size={32} ring="1.5px solid var(--edge)" />{:else}<span class="face">{m.name[0]}</span>{/if}
                <span class="who-body"><b>{m.name}</b><span class="sub">NPC</span></span>
                <span class="state">{stateOf(m.id)}</span>
              </button>
              <button
                aria-label="Switch {m.name} to another version"
                class="who-switch"
                aria-haspopup="listbox"
                aria-expanded={switchFor === m.id}
                title="Switch to version N"
                onclick={() => toggleSwitch(m.id)}
                >⇄</button
              >
              {#if switchFor === m.id}{@render versionPop(m.id, m.id)}{/if}
            </div>
          {/each}
          <span class="foot">Click someone to speak to them.</span>
        </div>
      {/if}
    </div>

    <div class="edge right" class:away={journal !== 0} data-pop>
      {#if !panel}
        <button aria-label="Scene panel" class="pill" onclick={() => openPanel('scene')} title="The scene, its setting and tracks"
          >{sceneNow?.place || session.title}{#if setCount}<span class="set-count"> +{setCount} set</span>{/if}</button
        >
        {#if sp.recording !== 'sandbox'}
          <button aria-label="Canon panel" class="pill" onclick={() => openPanel('canon')} title="What the story has established">
            Canon{#if sp.recording !== 'quiet' && canonCount}<span class="waiting-count"> · {canonCount}</span>{/if}
          </button>
        {/if}
        <button aria-label="Bodies panel" class="pill" onclick={() => openPanel('bodies')} title="Bodies: posture, what's held and worn, who has hold of whom">Bodies</button>
      {/if}
      {#if !panel}
        <button aria-label="Fight" class="pill fight-pill" onclick={() => fight?.openSetup()} title="Set up a fight: your party on the left, who you face on the right">⚔ Fight</button>
        <button aria-label="Limits" class="pill fight-pill" onclick={() => (limitsOpen = !limitsOpen)} aria-pressed={limitsOpen}>Limits</button>
      {/if}
      {#if limitsOpen && !panel}
        <div class="panel" role="dialog" aria-label="What's on the table"><span class="k-label">On the table</span><Limits {holds} compact /></div>
      {/if}
      {#if panel}
        <div class="side-panel">
          <StagePanel
            {session}
            {sceneNow}
            {scenario}
            tab={panel}
            designer={sp.designer}
            recording={sp.recording}
            wrap={wrapCard}
            logKey={canonKey}
            {readRev}
            draft={canonDraft}
            onjump={jumpToLine}
            onsession={(v) => (session = v)}
            ontab={(t) => (panel = t)}
            onclose={() => ((panel = null), (canonDraft = null))}
            onbackstage={openBackstage}
          />
        </div>
      {/if}
    </div>
  {/if}

  {#if session && journal}
    <div class="journal-host" class:full={journal === 2}>
      <Journal
        sessionId={session.id}
        storyTitle={session.title}
        size={journal}
        onsize={setJournal}
        onclose={closeJournal}
        onjump={jumpFromJournal}
        oncreate={useInCreate}
        {noteDraft}
      />
    </div>
  {/if}

  <div class="arena">
  <aside class="side left" class:shown={fight?.open} class:wide={fight?.isWide('party')} aria-label="Party" aria-hidden={!fight?.open}>
    {#if fight?.open}<PartyColumn {fight} {cardOf} {target} ontarget={setTarget} onjump={jumpTo} />{/if}
  </aside>
  <div class="stage" bind:this={stageEl}>
    <!-- svelte-ignore a11y_no_static_element_interactions, a11y_mouse_events_have_key_events -->
    <div class="log" bind:this={log} onscroll={onScroll} onmouseover={knownAt} onmouseout={knownOut} onfocusin={knownAt} onfocusout={knownOut}>
      <div class="push"></div>
      {#if loadError}
        <KymaNote>
          <p>{loadError} <a aria-label="Back to Play" href="/play">Back to Play</a></p>
        </KymaNote>
      {:else if session}
        {#if lane && !lane.configured}
          <KymaNote>
            <p>{connectLead(session.cast.map((c) => c.name))}</p>
            <p class="connect-alt">
              <button aria-label="Connect a model" type="button" class="k-primary connect-btn" onclick={() => (connecting = true)}>Connect a model</button>
              <span>or set <code>{lane.setup_hint}</code> in <code>.env</code> and restart Kyma.</span>
            </p>
          </KymaNote>
        {/if}
        {#if setupError}
          <KymaNote role="alert">
            <p>{setupError}</p>
          </KymaNote>
        {/if}
        {#if session.branched_from}
          {@const from = session.branched_from}
          <p class="branched-from">
            ⑂ Branched from
            {#if from.exists}
              <a aria-label="Open {from.title}" href="/session?id={encodeURIComponent(from.id)}" data-sveltekit-reload>{from.title}</a>
            {:else}
              <span title="That session was deleted for good; this branch keeps everything it had.">{from.title ? `${from.title} (deleted)` : 'a deleted session'}</span>
            {/if}
            at line {from.line}
          </p>
        {/if}
        {#if !session.messages.length}
          <p class="narration">The page is empty. Say the first line.</p>
        {/if}
        <!-- The row under a selected line: Write that down, then the quieter tools. -->
        {#snippet row(m: ChatMessage, isLast: boolean, tools: boolean)}
          {#if selected === m.id && editingId !== m.id}
            <div class="row" role="group" aria-label="Write that down">
              <span class="wtd">WRITE THAT DOWN</span>
              {#if sp.recording !== 'sandbox'}
                <button aria-label="Write that down as canon" type="button" class="pick" onclick={() => canonLine(m)}>as canon</button>
                <span class="or">or</span>
              {/if}
              <span class="or">in my journal:</span>
              <button aria-label="Keep as a clue" type="button" class="pick" onclick={() => keepLine(m, 'clue')}>? a clue</button>
              <button aria-label="Keep as liked" type="button" class="pick" onclick={() => keepLine(m, 'liked')}>♡ liked it</button>
              <button aria-label="Keep with a note" type="button" class="pick" onclick={() => noteLine(m)}>✎ with a note</button>
              {#if tools && !busy && pickable(m)}
                <span class="spacer"></span>
                <span class="tools">
                  {#if isLast}
                    <button aria-label="Retry the reply" type="button" onclick={retryLast} title="Ask for a different reply">↻ Retry</button>
                    <i>·</i>
                  {/if}
                  <button aria-label="Rewind to this line"
                    type="button"
                    class:armed={armed === m.id}
                    onclick={() => onRewind(m)}
                    onblur={() => disarm(m.id)}
                    title="Go back to this point. Later lines are hidden, not deleted."
                    >{armed === m.id ? 'Rewind here?' : '⤺ Rewind'}</button
                  >
                  <i>·</i>
                  <button aria-label="Branch from this line"
                    type="button"
                    onclick={() => branchAt(m)}
                    title="Try it another way in a new session, copied up to this line. This session stays as it is."
                    >⑂ Branch here</button
                  >
                  <i>·</i>
                  <button aria-label="Edit this line" type="button" onclick={() => startEdit(m)} title="Edit this line">✎ Edit</button>
                  {#if m.kind === 'pc' && oocOf(m.content) === null}
                    <i>·</i>
                    <button aria-label="Read as" type="button" onclick={() => openReading(m)} title="How Kyma read this line: what you said, did and thought">◌ Read as</button>
                  {/if}
                </span>
              {/if}
              {#if testerOn() && pickable(m)}
                <span class="tools report-tool">
                  <button aria-label="Report this line" type="button" onclick={() => ((reportingId = m.id), (reportText = ''))} title="File a bug note about this line, with what the engine did">⚑ Report</button>
                </span>
              {/if}
            </div>
            {#if reportingId === m.id}
              <div class="report-box" role="group" aria-label="Report this line">
                <!-- svelte-ignore a11y_autofocus -->
                <textarea bind:value={reportText} use:keep={{ key: `report:${m.id}`, value: reportText }} placeholder="What looked wrong? One sentence is enough." aria-label="What looked wrong" autofocus></textarea>
                <div class="edit-actions">
                  <button aria-label="File the report" class="k-primary small" onclick={() => sendReport(m)} disabled={!reportText.trim()}>File it</button>
                  <button aria-label="Cancel the report" class="small" onclick={() => ((reportingId = null), clearDraft(`report:${m.id}`))}>Cancel</button>
                  {#if noteError}<span class="note-error">{noteError}</span>{/if}
                </div>
              </div>
            {/if}
            {@const v = session?.voices?.[m.id]}
            {#if v?.model}
              <p class="voiced" title={v.source === 'response' ? 'The server named this model' : 'The model Kyma asked for; the server did not name one'}>
                Voiced by <b>{v.model}</b>{#if v.setup_name} · {v.setup_name}{/if}{#if v.ms != null} · {(v.ms / 1000).toFixed(1)} s{/if}{#if v.asked_for} · asked for {v.asked_for}{/if}
              </p>
            {/if}
          {/if}
        {/snippet}
        <!-- Notes filed from ⚑ Report on this line. -->
        {#snippet reported(m: ChatMessage)}
          {#each reportsOn(m.id) as n (n.id)}
            <p class="reported" title={n.path ?? ''}>⚑ Reported: {n.title}{n.path ? ' · filed' : ''}</p>
          {/each}
        {/snippet}
        <!-- A bug note Kyma drafted: yours to file or set aside. -->
        {#snippet noteCard(n: TestNote)}
          {#if n.status === 'draft' && noteEdits[n.id]}
            {@const e = noteEdits[n.id]}
            <div class="bug-card" role="group" aria-label="Bug note">
              <span class="k-label">⚑ Bug note · draft</span>
              <input class="bug-title" bind:value={e.title} use:keep={{ key: `bug-note:${n.id}:title`, value: e.title, base: n.title }} aria-label="Title" />
              <label><span>Tried</span><textarea aria-label="{n.title || 'Bug note'}: tried" bind:value={e.tried} use:keep={{ key: `bug-note:${n.id}:tried`, value: e.tried, base: n.tried }} rows="2"></textarea></label>
              <label><span>Expected</span><textarea aria-label="{n.title || 'Bug note'}: expected" bind:value={e.expected} use:keep={{ key: `bug-note:${n.id}:expected`, value: e.expected, base: n.expected }} rows="2"></textarea></label>
              <label><span>Happened</span><textarea aria-label="{n.title || 'Bug note'}: happened" bind:value={e.happened} use:keep={{ key: `bug-note:${n.id}:happened`, value: e.happened, base: n.happened }} rows="2"></textarea></label>
              <div class="edit-actions">
                <button aria-label="File the bug note {n.title || ''}" class="k-primary small" onclick={() => fileNote(n)} disabled={!e.title.trim()}>File it</button>
                <button aria-label="Set aside the bug note {n.title || ''}" class="small" onclick={() => discardNote(n)}>Set aside</button>
                {#if noteError}<span class="note-error">{noteError}</span>{/if}
              </div>
            </div>
          {:else}
            <p class="reported" title={n.path ?? ''}>⚑ Filed: {n.title}</p>
          {/if}
        {/snippet}
        {#each session.messages as m, mi (m.id)}
          {#if ctx?.first_in_view === m.id}
            <div class="in-view-line" role="separator">
              <span>{ctx.summarized ? 'Above here, the characters have a summary' : 'Above here is out of the characters\' view'}</span>
            </div>
          {/if}
          {#if m.kind === 'npc'}
            {@const c = cardOf(m.character_id)}
            {@const last = m === lastNpc}
            <!-- svelte-ignore a11y_no_noninteractive_element_to_interactive_role -->
            <article aria-label="Line {mi + 1}: {c?.name ?? 'a character'}"
              class="entry npc"
              class:sel={selected === m.id}
              data-mid={m.id}
              data-pick={pickable(m) ? '' : undefined}
              role="button"
              tabindex={pickable(m) ? 0 : undefined}
              aria-pressed={pickable(m) ? selected === m.id : undefined}
              data-last-npc={last ? '' : undefined}
            >
              <span class="npc-face">
                {#if c}<Portrait card={c} size={32} ring="1.5px solid var(--edge)" />{:else}<span class="face">{nameOf(m.character_id)[0]}</span>{/if}
              </span>
              <div class="body">
                <div class="name-row">
                  {#if selected === m.id}<span class="pen" aria-hidden="true">✎</span>{/if}
                  <b>{nameOf(m.character_id)}</b><span class="kind">NPC</span>
                  {#if m.edited}<span class="edited">edited</span>{/if}
                  <span class="spacer"></span>
                  {#if justKept === m.id}<span class="kept-ok">in your journal ✓</span>{/if}
                  <span class="rt">{readTime(m.content)}</span>
                </div>
                {#if editingId === m.id}
                  <div class="editor">
                    <textarea
                      use:editor
                      bind:value={editText}
                      use:keep={{ key: `line-edit:${m.id}`, value: editText, base: m.content }}
                      onkeydown={onEditKey}
                      aria-label="Line {mi + 1} text"
                    ></textarea>
                    <div class="edit-actions">
                      <button aria-label="Save the edit to line {mi + 1}" class="k-primary small" onclick={saveEdit} disabled={!editText.trim()}>Save</button>
                      <button aria-label="Cancel the edit to line {mi + 1}" class="small" onclick={cancelEdit}>Cancel</button>
                    </div>
                  </div>
                {:else}
                  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
                  <div
                    class="voices text"
                    role="presentation"
                    class:folded={folded(m)}
                    style:--fold-lines={foldLines}
                    use:measure={m.id}
                    onclick={() => skipTyping(m)}
                  >
                    {@html shown(m)}
                  </div>
                {/if}
                {#if folded(m) && overflowing[m.id]}
                  <button aria-label="Read on: line {mi + 1}" class="read-on" onclick={() => (expanded[m.id] = true)}>
                    Read on · {moreParas(m)} more {moreParas(m) === 1 ? 'paragraph' : 'paragraphs'} ▾
                  </button>
                {:else if foldLines > 0 && expanded[m.id]}
                  <button aria-label="Collapse line {mi + 1}" class="collapse" onclick={() => (expanded[m.id] = false)}>Collapse ▴</button>
                {/if}
                {@render row(m, last, true)}
                {@render reported(m)}
                {#if cutOff === m.id && !busy}
                  <div class="cut">
                    <span>This reply hit the {prefs.maxTokens ?? lane?.max_tokens ?? ''}-token reply budget and stops mid-way.</span>
                    <button aria-label="Continue line {mi + 1}" onclick={continueLast}>Continue ▸</button>
                    <a aria-label="Raise the reply budget for line {mi + 1}" class="budget" href={`${settingsHref}#advanced`}>Raise the budget</a>
                  </div>
                {/if}
              </div>
            </article>
          {:else if m.kind === 'check'}
            <!-- A roll Kyma made (checks.rs): the engine's result, which the reply voices. -->
            {@const c = checkOf(m)}
            {#if c}
              <article
                class="entry check-note {c.outcome}"
                data-mid={m.id}
                style:margin-left={c.actor_id ? null : pcIndent}
                title="d20 {c.die}{c.against ? ` against ${c.against.actor}'s d20` : ''}{c.modifier ? ` ${c.modifier > 0 ? '+' : '−'} ${Math.abs(c.modifier)}` : ''} against {c.dc}"
              >
                <span class="die" aria-hidden="true">{c.die}</span>
                <span class="check-body">
                  <span class="k-label"
                    >{#if c.against}Contest · {c.actor} {c.die} against {c.against.actor} {c.dc}{:else}Roll · {c.actor} · {cap(c.difficulty)} {c.dc}{/if}</span
                  >
                  <span class="check-line">{#if c.actor_id}<span class="check-action">{c.action}</span>{/if}
                    <b class="check-outcome">{OUTCOME[c.outcome] ?? c.outcome}</b></span>
                </span>
              </article>
            {/if}
          {:else if m.kind === 'combat'}
            <!-- A fight's settled event (encounter.rs): the engine's result, which the reply voices. -->
            {@const cl = combatOf(m.content)}
            {#if cl && cl.event !== 'declare' && cl.event !== 'hand'}
              <article class="entry check-note {cl.result ?? ''}" data-mid={m.id} title={cl.die ? `d20 ${cl.die}${cl.style ? ` ${cl.style > 0 ? '+' : '−'} ${Math.abs(cl.style)} for how` : ''}` : undefined}>
                <span class="die" aria-hidden="true">⚔</span>
                <span class="check-body">
                  <span class="k-label">{cl.event === 'start' ? 'Combat' : cl.event === 'end' ? 'Combat over' : cl.event === 'social' ? `${cl.action} · d20 ${cl.die} against ${cl.against} · ${cl.result === 'success' ? 'it works' : 'no effect'}` : cl.event === 'attempt' ? `Attempt · 2d6 ${(cl.dice ?? []).join('+')}${cl.style ? ` ${cl.style > 0 ? '+' : '−'} ${Math.abs(cl.style)} for how` : ''} against ${cl.dc} · ${cl.result === 'success' ? 'it works' : 'it fails'}` : cl.event === 'hold' ? 'Holds' : cl.event === 'stale' ? 'Paused · choose again' : `d20 ${cl.die ?? ''}${cl.style ? ` ${cl.style > 0 ? '+' : '−'} ${Math.abs(cl.style)} for how` : ''}${cl.edge ? ` ${cl.edge > 0 ? '+' : '−'} ${Math.abs(cl.edge)} from conditions` : ''} · ${cl.result ?? ''}`}</span>
                  {#if cl.event === 'act'}
                    <span class="big-line">
                      <b class="verdict">{cl.result === 'critical' ? 'Critical' : cl.result === 'fumble' ? 'Fumble' : cl.result === 'hit' ? (cl.die ? 'Hit' : 'Heal') : 'Miss'}</b>
                      {#if cl.delta}<b class="hp-delta" class:heal={cl.delta > 0}>{cl.delta > 0 ? '+' : '−'}{Math.abs(cl.delta)} HP</b>
                        {@const on = fight?.st?.fighters.find((f) => f.entrant.id === cl.target)?.entrant.name}{#if on}<span class="on">{on}</span>{/if}{/if}
                    </span>
                  {/if}
                  <span class="check-line">{cl.said}</span>
                  {#if cl.dmg}<span class="how-note">{cl.delta && cl.delta > 0 ? 'Heal' : 'Damage'} {cl.dmg}</span>{/if}
                  {#if cl.event === 'act' && cl.style}<span class="how-note">How: {cl.style > 0 ? '+' : '−'}{Math.abs(cl.style)}{cl.why ? `, ${cl.why}` : ''}</span>{/if}
                  {#if cl.event === 'start' && m.id === lastStart && fight?.view?.initiative}<span class="how-note">{fight.view.initiative}</span>{/if}
                </span>
              </article>
            {/if}
          {:else if m.kind === 'scene'}
            <!-- A scene's narration (its opener, S5): told to everyone, nobody's line. -->
            <!-- svelte-ignore a11y_no_noninteractive_element_to_interactive_role -->
            <article aria-label="Line {mi + 1}: the scene"
              class="entry scene-note"
              class:sel={selected === m.id}
              data-mid={m.id}
              data-pick={pickable(m) ? '' : undefined}
              role="button"
              tabindex={pickable(m) ? 0 : undefined}
              aria-pressed={pickable(m) ? selected === m.id : undefined}
            >
              <span class="k-label" class:test-beat={m.test}>{m.test ? '◇ Test' : 'The scene'}{m.beat && !m.beat.startsWith('#') ? ` · ${m.beat}` : ''}</span>
              {#if justKept === m.id}<span class="kept-ok">in your journal ✓</span>{/if}
              <div class="voices text">{@html mark(proseHtml(m.content))}</div>
              {@render row(m, false, false)}
            </article>
          {:else if m.kind === 'guide'}
            <!-- Kyma at a test table: outside the story, so the cast never hears it. -->
            <article class="entry guide-note" data-mid={m.id}>
              <span class="k-label">Kyma · outside the story</span>
              <div class="text">{@html shown(m)}</div>
              {#each notesFrom(m.id) as n (n.id)}{@render noteCard(n)}{/each}
            </article>
          {:else if m.kind === 'aside'}
            <article class="entry aside-note" style:margin-left={pcIndent} data-mid={m.id}>
              <span class="k-label">{session.user_name} → Kyma</span>
              <div class="text">{m.content}</div>
            </article>
          {:else if oocOf(m.content) !== null}
            <!-- svelte-ignore a11y_no_noninteractive_element_to_interactive_role -->
            <article aria-label="Line {mi + 1}: out of character"
              class="entry ooc"
              class:sel={selected === m.id}
              style:margin-left={pcIndent}
              class:pending={m.id.startsWith('pending-')}
              data-mid={m.id}
              data-pick={pickable(m) ? '' : undefined}
              role="button"
              tabindex={pickable(m) ? 0 : undefined}
              aria-pressed={pickable(m) ? selected === m.id : undefined}
            >
              <div class="ooc-box">
                <div class="name-row">
                  {#if selected === m.id}<span class="pen" aria-hidden="true">✎</span>{/if}
                  <span class="kind">OOC</span><span class="ooc-who">{session.user_name}</span>
                  {#if m.edited}<span class="edited">edited</span>{/if}
                  <span class="spacer"></span>
                  {#if justKept === m.id}<span class="kept-ok">in your journal ✓</span>{/if}
                </div>
                {#if editingId === m.id}
                  <div class="editor">
                    <textarea use:editor bind:value={editText} use:keep={{ key: `line-edit:${m.id}`, value: editText, base: m.content }} onkeydown={onEditKey} aria-label="Line {mi + 1} text"></textarea>
                    <div class="edit-actions">
                      <button aria-label="Save the edit to line {mi + 1}" class="k-primary small" onclick={saveEdit} disabled={!editText.trim()}>Save</button>
                      <button aria-label="Cancel the edit to line {mi + 1}" class="small" onclick={cancelEdit}>Cancel</button>
                    </div>
                  </div>
                {:else}
                  <div class="text">{@html oocHtml(m.content)}</div>
                {/if}
              </div>
              {@render row(m, false, true)}
            </article>
          {:else}
            <!-- svelte-ignore a11y_no_noninteractive_element_to_interactive_role -->
            <article aria-label="Line {mi + 1}: you"
              class="entry pc"
              class:sel={selected === m.id}
              style:margin-left={pcIndent}
              class:pending={m.id.startsWith('pending-')}
              data-mid={m.id}
              data-pick={pickable(m) ? '' : undefined}
              role="button"
              tabindex={pickable(m) ? 0 : undefined}
              aria-pressed={pickable(m) ? selected === m.id : undefined}
            >
              <div class="name-row">
                {#if selected === m.id}<span class="pen" aria-hidden="true">✎</span>{/if}
                <b class="you-name" class:as-foe={playedAs(mi)}>{playedAs(mi) ?? session.user_name}</b><span class="kind">{playedAs(mi) ? 'YOU, AS DM' : 'YOU'}</span>
                {#if m.edited}<span class="edited">edited</span>{/if}
                <span class="spacer"></span>
                {#if justKept === m.id}<span class="kept-ok">in your journal ✓</span>{/if}
              </div>
              {#if editingId === m.id}
                <div class="editor">
                  <textarea use:editor bind:value={editText} use:keep={{ key: `line-edit:${m.id}`, value: editText, base: m.content }} onkeydown={onEditKey} aria-label="Line {mi + 1} text"></textarea>
                  <div class="edit-actions">
                    <button aria-label="Save the edit to line {mi + 1}" class="k-primary small" onclick={saveEdit} disabled={!editText.trim()}>Save</button>
                    <button aria-label="Cancel the edit to line {mi + 1}" class="small" onclick={cancelEdit}>Cancel</button>
                  </div>
                </div>
              {:else if readingId === m.id}
                <div class="reading" role="group" aria-label="How Kyma read this line">
                  <p class="reading-lead">Tap a part to change how the characters take it. The words stay as you wrote them.</p>
                  <ol class="beats">
                    {#each readingBeats as b, bi (bi)}
                      <li class="beat beat-{b.kind}">
                        <button type="button" class="beat-kind" disabled={b.kind === 'ooc'} onclick={() => flipBeat(bi)} aria-label="{BEAT_WORD[b.kind]}: change">{BEAT_WORD[b.kind]}</button>
                        <span class="beat-text">{b.text}</span>
                      </li>
                    {/each}
                  </ol>
                  <div class="edit-actions">
                    {#if answeredLast(m)}
                      <button aria-label="Save the reading of line {mi + 1} and ask again" class="k-primary small" onclick={() => saveReading(true)}>Save and ask again</button>
                      <button aria-label="Save the reading of line {mi + 1}" class="small" onclick={() => saveReading(false)}>Save</button>
                    {:else}
                      <button aria-label="Save the reading of line {mi + 1}" class="k-primary small" onclick={() => saveReading(false)}>Save</button>
                    {/if}
                    <button aria-label="Cancel the reading of line {mi + 1}" class="small" onclick={() => (readingId = null)}>Cancel</button>
                  </div>
                </div>
              {:else}
                <div class="voices text">{@html pcHtml(m)}</div>
              {/if}
              {@render row(m, false, true)}
              {@render reported(m)}
            </article>
          {/if}
        {/each}
        {#if rollingLabel}<RollingDie label={rollingLabel} />{/if}
        {#if waitingFor && !rollingLabel}
          {@const c = cardOf(waitingFor.id)}
          <article class="entry npc waiting" aria-live="polite">
            <span class="npc-face">
              {#if c}<Portrait card={c} size={32} ring="1.5px solid var(--edge)" />{:else}<span class="face">{waitingFor.name[0]}</span>{/if}
            </span>
            <div class="body">
              <div class="name-row"><b>{waitingFor.name}</b><span class="kind">NPC</span></div>
              <p class="replying">{waitingFor.name} is replying<span class="dots"><i>.</i><i>.</i><i>.</i></span></p>
            </div>
          </article>
        {/if}
        {#if failure}
          <KymaNote role="alert">
            <p>The reply didn't come through. {failure}</p>
            <button aria-label="Try again" class="again" onclick={tryAgain}>Try again</button>
          </KymaNote>
        {/if}
        {#if notice}
          <KymaNote role="alert">
            <p>{notice}</p>
          </KymaNote>
        {/if}
        {#if leaveFor}
          <div class="hold-for" role="group" aria-label="Leave {leaveFor.name} holding">
            <p>
              What is <b>{leaveFor.name}</b> left holding? It is told first, word for word, when {leaveFor.name} next plays.
            </p>
            <input
              aria-label="What {leaveFor.name} is left holding"
              bind:value={leaveFor.text}
              placeholder="Mending the net at the rail, still thinking about the letter."
              onkeydown={(e) => e.key === 'Enter' && confirmHoldFor()}
            />
            <div class="hold-row">
              <button aria-label="Leave {leaveFor.name} holding this" class="k-outline act" onclick={confirmHoldFor}>Hold</button>
              <button aria-label="Cancel" class="ghost" onclick={() => (leaveFor = null)}>Cancel</button>
            </div>
          </div>
        {/if}
      {/if}
    </div>

    {#if hl}
      <HighlightBar rect={hl.rect} sandbox={sp.recording === 'sandbox'} onpick={pickHighlight} />
    {/if}

    <div class="jump-row">
      {#if newBelow}
        <button aria-label="New below" class="jump" onclick={() => toBottom(true)}>↓ New below</button>
      {/if}
      {#if showJump && lastNpc}
        <button aria-label="Start of the last reply" class="jump" onclick={jumpToStart}>↑ Start of {firstName(nameOf(lastNpc.character_id))}'s reply</button>
      {/if}
    </div>

    {#if session}
      {#if testsWaiting && !sitting?.ended}
        <p class="test-bar">
          {testsWaiting} {testsWaiting === 1 ? 'test is' : 'tests are'} waiting from recent builds.
          <button aria-label="Open the test table" type="button" class="k-outline" onclick={openTestTable}>Open the test table</button>
        </p>
      {/if}
      <ProximityStrip
        you={session.user_name}
        others={fighting && fight?.st
          ? [...fight.foes, ...fight.party]
              .filter((f) => f.entrant.id !== fight?.view?.player_id)
              .map((f) => ({ id: f.entrant.id, name: f.entrant.name, card: cardOf(f.entrant.id), hostile: f.entrant.side === 'opposition', down: f.down, hp: f.hp / Math.max(1, f.entrant.sheet.hp), tag: f.conditions[0] ? conditionWord(f.conditions[0]) : undefined }))
          : session.cast.map((m) => ({ id: m.id, name: m.name, card: cardOf(m.id) }))}
        {target}
        {speaking}
        mine={fighting && fight?.view?.player_id ? (() => { const me = fight.st?.fighters.find((f) => f.entrant.id === fight?.view?.player_id); return me ? { hp: me.hp / Math.max(1, me.entrant.sheet.hp), tag: me.conditions[0] ? conditionWord(me.conditions[0]) : undefined } : null; })() : null}
        turn={fighting ? (fight?.marked === fight?.view?.player_id ? 'you' : (fight?.marked ?? null)) : null}
        ontarget={setTarget}
        onsheet={(sid) => {
          if (fighting && fight) fight.sheetOf = fight.sheetOf === sid ? null : sid;
          else open = 'party';
        }}
      />

      {#if sitting?.ended}
        <div class="composer ended">
          <p class="ended-line">Chapter {sessionN} has ended.</p>
          <button aria-label="Start chapter {sessionN + 1}" type="button" class="k-primary" onclick={startNext}>Start chapter {sessionN + 1}</button>
          <button aria-label="Reopen chapter {sessionN}" type="button" class="reopen" onclick={reopenSitting}>Reopen chapter {sessionN}</button>
        </div>
      {:else}
      <form class="composer" onsubmit={submit}>
        <div class="box">
          <textarea
            bind:this={input}
            bind:value={draft}
            oninput={() => {
              autosize();
              queueDraft();
            }}
            onkeydown={onKey}
            rows="1"
            {placeholder}
            aria-label="Your line"
          ></textarea>
          {#if !fighting}
          <span class="dice" role="group" aria-label="Roll for this line">
            <button aria-label="Roll"
              type="button"
              class="dice-toggle"
              class:on={rollAs !== null}
              aria-pressed={rollAs !== null}
              title={rollAs ? 'Kyma rolls for this line. Click to send it without a roll.' : 'Make this line an attempt: Kyma rolls a d20 before anyone answers'}
              onclick={() => (rollAs = rollAs ? null : 'moderate')}
            >⚄ Roll</button>
            {#if rollAs}
              {#each DIFFICULTIES as d (d)}
                <button aria-label="Roll: {cap(d)}"
                  type="button"
                  class="dice-level"
                  class:on={rollAs === d}
                  aria-pressed={rollAs === d}
                  onclick={() => (rollAs = d)}
                >{cap(d)}</button>
              {/each}
            {/if}
          </span>
          {/if}
          <button aria-label="Send"
            type="submit"
            class="send"
            disabled={busy || (fighting && (fight?.busy || (!fight?.mine && !isAside(draft))))}
            title={draft.trim() ? 'Send (Enter)' : 'Send nothing to let them go on'}
          >
            {fighting ? 'Act ↵' : draft.trim() ? '↵' : 'Go on ↵'}
          </button>
        </div>
        {#if fighting && fight}
          <div class="moves" role="group" aria-label="Moves">
            {#if fight.mine && !fight.busy}
              {#each myMoves as a (a.name)}
                <button aria-label="Move: {a.name}" type="button" class="move" class:on={move === a.name} aria-pressed={move === a.name}
                  title={a.amount < 0 ? `Heals ${-a.amount}` : `d20 +${a.bonus} · ${a.amount} damage${a.effect ? ` · ${a.effect.name} ${a.effect.chance}%` : ''}`}
                  onclick={() => (move = move === a.name ? null : a.name)}>{a.name}</button>
              {/each}
              {#each socialMoves as m (m)}
                <button aria-label="Move: {m}" type="button" class="move social" class:on={move === m} aria-pressed={move === m}
                  title="No damage: your d20 against theirs. {m === 'Taunt' ? 'They come for you, or fight anyone else badly.' : m === 'Demand surrender' ? 'A badly hurt foe gives up; a healthy one is shaken.' : 'Off guard until their next move: easier to hit, worse at hitting.'}"
                  onclick={() => (move = move === m ? null : m)}>{m}</button>
              {/each}
              <span class="moves-hint">{move ? `${move}: add how you do it, or just send` : 'Or pick a move, or describe anything else you try. Click a card to choose a target.'}</span>
            {:else if fight.busy}
              <span class="moves-hint">{fight.working}</span>
            {:else}
              <span class="moves-hint">Round {fight.st?.round}. <button aria-label="Continue the fight" type="button" class="move" onclick={fight.resume}>Continue</button></span>
            {/if}
            {#if fight.error}<span class="fight-err" role="alert">{fight.error}</span>{/if}
          </div>
        {/if}
        {#if draftHasOoc}
          <p class="ooc-hint">(( )) is out of character: the model reads it as you talking to it, not to the characters</p>
        {/if}
      </form>
      {/if}
    {/if}
  </div>
  <aside class="side right" class:shown={fight?.open} class:wide={fight?.isWide('opposition')} aria-label="Opposition" aria-hidden={!fight?.open}>
    {#if fight?.open}<OppositionColumn {fight} {target} ontarget={setTarget} />{/if}
  </aside>
  </div>
</div>
<div class="bs-host" class:shown={backstage} inert={!backstage}>
  {#if session && bsMounted}
    <Backstage
      {session}
      theme={bsTheme}
      recording={sp.recording}
      designer={sp.designer}
      onback={closeBackstage}
      onjump={jumpFromBackstage}
    />
  {/if}
</div>
</div>

{#if settingsOpen}
  <SessionSettings
    recording={sp.recording}
    backstage={sp.backstage}
    skin={prefs.skin}
    sessionId={id}
    onchange={changeSession}
    onsettings={loadResolved}
    onclose={() => (settingsOpen = false)}
  />
{/if}

{#if hoverKnown && known[hoverKnown.i]}
  {@const k = known[hoverKnown.i]}
  <div class="known-card" role="tooltip" style="left: {Math.min(hoverKnown.x, window.innerWidth - 300)}px; top: {hoverKnown.y + 6}px">
    <p class="known-title">What you know of {k.title}</p>
    {#each k.lines as l, j (j)}
      <p class="known-line">{l.text}{#if l.how}<span class="known-how"> · {l.how}</span>{/if}</p>
    {/each}
  </div>
{/if}

{#if connecting}
  <ConnectOverlay
    lead={connectLead(session?.cast.map((c) => c.name) ?? [])}
    ondone={chatConnected}
    oncancel={() => (connecting = false)}
  />
{/if}

<style>
  /* Hover knowledge (K1): a quiet mark on words the character knows. */
  .log :global(.known) {
    text-decoration: underline dotted color-mix(in srgb, var(--ink) 35%, transparent);
    text-underline-offset: 3px;
    cursor: help;
  }
  .known-card {
    position: fixed;
    z-index: 60;
    width: 280px;
    max-height: 260px;
    overflow: auto;
    padding: 8px 10px;
    background: var(--raise);
    border: 1px solid var(--edge);
    border-radius: 6px;
    box-shadow: 0 4px 16px rgb(0 0 0 / 0.18);
    font: 12.5px var(--ui);
    color: var(--ink2);
    pointer-events: none;
  }
  .known-title {
    margin: 0 0 4px;
    font-weight: 600;
    color: var(--ink);
  }
  .known-line {
    margin: 3px 0;
    font-family: var(--prose);
    font-size: 13.5px;
  }
  .known-how {
    font: 11.5px var(--ui);
    color: var(--muted);
  }
  /* The room: the stage's curtain slides off it, and Backstage sits beneath. */
  .room {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    position: relative;
    overflow: hidden;
    isolation: isolate;
  }
  .session {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    position: relative;
    overflow: hidden;
    z-index: 2;
    transition: transform 700ms cubic-bezier(0.6, 0, 0.3, 1);
  }
  .session.away {
    transform: translateX(-104%);
  }
  .bs-host {
    position: absolute;
    inset: 0;
    z-index: 1;
    opacity: 0;
    transition: opacity 467ms ease;
  }
  /* Backstage fades in starting a third of the way through the slide; going back has no delay. */
  .bs-host.shown {
    opacity: 1;
    transition-delay: 233ms;
  }
  .set-count {
    font-weight: 700;
    color: var(--kyma);
  }
  .bar {
    height: 48px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 0 20px;
  }
  .wordmark {
    font-family: var(--prose);
    font-style: italic;
    font-size: 21px;
    color: var(--ink2) !important;
    text-decoration: none;
  }
  .title {
    color: var(--muted);
    font-size: 13.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .spacer {
    flex: 1;
  }
  .anchor {
    position: relative;
  }
  .model-btn {
    display: flex;
    align-items: center;
    gap: 7px;
    font: 12px var(--mono);
    color: var(--muted);
    max-width: 300px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .model-btn:hover {
    color: var(--ink);
  }
  .diamond {
    width: 8px;
    height: 8px;
    flex: none;
    border: 1.5px solid var(--kyma);
    transform: rotate(45deg);
  }
  .model-btn.off .diamond {
    border-color: var(--hostile);
    border-style: dashed;
  }
  .aa {
    font-family: var(--prose);
    font-size: 17px;
    padding: 3px 10px !important;
    border-radius: 8px;
    border: 1.5px solid var(--line) !important;
    color: var(--ink2);
  }
  .aa.on {
    border-color: var(--ink) !important;
  }
  .more {
    color: var(--muted);
    font-size: 16px;
    padding: 0 4px !important;
  }
  .pop {
    position: absolute;
    top: calc(100% + 8px);
    right: 0;
    z-index: 20;
    background: var(--raise);
    border: 1.5px solid var(--edge);
    border-radius: 12px;
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    box-shadow: 0 14px 40px rgba(0, 0, 0, 0.2);
  }
  .read-pop {
    width: 300px;
    gap: 14px;
  }
  .model-pop {
    width: 320px;
    gap: 8px;
  }
  .sep {
    border-top: 1px solid var(--line);
    margin: 2px 0;
  }
  .connect-alt {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
    margin: 4px 0 0;
    font-size: 13px;
    color: var(--ink2);
  }
  .connect-btn {
    padding: 7px 14px;
    font-size: 13.5px;
  }
  .more-pop {
    width: 250px;
    padding: 6px;
    gap: 2px;
  }
  button.item {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 7px 10px !important;
    border-radius: 6px;
    background: transparent;
    border: 0;
    font: inherit;
    font-size: 13.5px;
    text-align: left;
    color: var(--ink) !important;
    cursor: pointer;
  }
  button.item:hover:not(:disabled) {
    background: var(--panel);
  }
  button.item:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .mini {
    font: 500 11px var(--mono);
    color: var(--muted);
  }
  .journal-word {
    font-size: 13.5px;
    padding: 4px 10px !important;
    border-radius: 8px;
    border: 1.5px solid var(--line) !important;
    color: var(--ink2);
  }
  .journal-word.on {
    border-color: var(--ink) !important;
    color: var(--ink);
  }
  .designer-chip {
    font: 500 10px var(--mono);
    letter-spacing: 0.12em;
    color: var(--kyma);
    border: 1.5px dashed var(--kyma);
    border-radius: 999px;
    padding: 3px 10px;
    white-space: nowrap;
  }
  .item {
    display: block;
    width: 100%;
    padding: 7px 10px !important;
    border-radius: 6px;
    font-size: 13.5px;
    color: var(--ink) !important;
    text-decoration: none;
  }
  .item:hover {
    background: var(--panel);
  }
  .danger {
    color: var(--ink2) !important;
  }
  .danger.armed {
    color: var(--hostile) !important;
    font-weight: 700;
  }
  .opt {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    padding: 6px 8px !important;
    border-radius: 6px;
    font-size: 13px;
  }
  .opt:hover {
    background: var(--panel);
  }
  .tick {
    width: 12px;
    flex: none;
    color: var(--pc);
    font-weight: 700;
  }
  .opt-body {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .mono {
    font: 12px var(--mono);
    color: var(--ink2);
  }
  .muted {
    font-size: 12px;
    color: var(--muted);
  }
  .note {
    font-size: 11.5px;
    color: var(--muted);
  }
  .fail {
    font-size: 12.5px;
    color: var(--ink);
    border: 2px dashed var(--hostile);
    border-radius: 8px;
    padding: 8px 10px;
    overflow-wrap: anywhere;
  }
  .link {
    font-size: 12.5px;
    text-decoration: none;
  }
  .kyma-line {
    margin: 0;
    font-size: 13px;
    color: var(--ink);
  }
  code {
    font-family: var(--mono);
    font-size: 0.85em;
  }

  /* floating edge pills and panels */
  .edge {
    position: absolute;
    top: 64px;
    z-index: 12;
  }
  .edge.left {
    left: 16px;
  }
  .edge.right {
    right: 16px;
    bottom: 16px;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
  }
  /* The Journal takes the slot: the pills and the stage panel wait, mounted, out of sight. */
  .edge.right.away {
    display: none;
  }
  /* The stage panel fills the slot's height; its tabs stay put and its body scrolls. */
  .side-panel {
    flex: 1 1 0;
    min-height: 0;
    display: flex;
    margin-top: 8px;
  }
  /* The Journal host: a third beside the log, or full width under the top bar. */
  .journal-host {
    position: absolute;
    top: 64px;
    right: 16px;
    bottom: 16px;
    width: 340px;
    z-index: 12;
    display: flex;
  }
  .journal-host.full {
    top: 48px;
    left: 0;
    right: 0;
    bottom: 0;
    width: auto;
    z-index: 14;
  }
  .fight-pill {
    margin-top: 6px;
  }
  .pill {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 12px !important;
    border-radius: 999px;
    background: color-mix(in srgb, var(--panel) 80%, transparent) !important;
    border: 1px solid var(--line) !important;
    font-size: 12.5px;
    color: var(--ink2);
  }
  .left .pill {
    padding-left: 6px !important;
  }
  .stack {
    display: flex;
  }
  .stack > :global(*) + :global(*) {
    margin-left: -6px;
  }
  .dot {
    width: 22px;
    height: 22px;
    border-radius: 50%;
    background: var(--raise);
    border: 1.5px solid var(--edge);
  }
  .you-dot {
    border: 2px solid var(--pc);
  }
  .panel {
    margin-top: 8px;
    width: 270px;
    background: color-mix(in srgb, var(--panel) 86%, transparent);
    backdrop-filter: blur(10px);
    -webkit-backdrop-filter: blur(10px);
    border: 1px solid var(--line);
    border-radius: 14px;
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: calc(100vh - 280px);
    overflow-y: auto;
  }
  .who-row {
    display: flex;
    gap: 10px;
    align-items: center;
    padding: 6px !important;
    border-radius: 8px;
  }
  .who-row:hover {
    background: var(--raise);
  }
  .who-row.targeted {
    outline: 2px dashed var(--focus);
    outline-offset: -2px;
  }
  .face {
    width: 32px;
    height: 32px;
    flex: none;
    border-radius: 50%;
    background: var(--raise);
    border: 1.5px solid var(--edge);
    display: flex;
    align-items: center;
    justify-content: center;
    font-family: var(--prose);
    color: var(--muted);
  }
  .you-face {
    border: 2.5px solid var(--pc);
  }
  .who-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .who-body b {
    font-size: 14px;
  }
  .you-name.as-foe {
    color: var(--hostile);
  }
  .you-name {
    color: var(--pc);
  }
  .sub {
    font-size: 12px;
    color: var(--muted);
  }
  .state {
    font-size: 12px;
    color: var(--ink2);
  }
  .foot {
    margin-top: 8px;
    font-size: 12px;
    color: var(--muted);
  }
  /* In-session version switch (F3): the cast-member and player-character
     affordances gain "Switch to version N". */
  .who-anchor {
    position: relative;
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .who-anchor .who-row {
    flex: 1;
    min-width: 0;
  }
  .who-switch {
    flex: none;
    color: var(--muted);
    padding: 4px 7px !important;
    border-radius: 6px;
    font-size: 13px;
  }
  .who-switch:hover {
    color: var(--ink);
    background: var(--raise);
  }
  .who-switch[aria-expanded='true'] {
    color: var(--ink);
    background: var(--panel);
  }
  .switch-pop {
    top: 34px;
    right: 0;
    width: 320px;
    max-height: 260px;
    overflow-y: auto;
    z-index: 8;
  }
  .switch-opt {
    width: 100%;
    display: flex !important;
    align-items: center;
    gap: 8px;
    padding: 6px 8px !important;
    border-radius: 6px;
    text-align: left;
  }
  .switch-opt:hover {
    background: var(--panel) !important;
  }
  .switch-opt.current {
    background: color-mix(in srgb, var(--kyma) 12%, transparent);
  }
  .switch-opt:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .switch-label {
    flex: 1;
    min-width: 0;
    font-family: var(--mono);
    font-size: 11.5px;
    color: var(--ink2);
    overflow-wrap: anywhere;
  }
  .switch-now {
    flex: none;
    font: 600 9.5px var(--mono);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--kyma);
    border: 1px solid var(--kyma);
    border-radius: 999px;
    padding: 0 5px;
  }
  .switch-err {
    margin: 0;
    padding: 4px 8px;
    font-size: 12px;
    color: var(--hostile);
  }
  .switch-empty {
    margin: 0;
    padding: 6px 8px;
    font-size: 12.5px;
    color: var(--muted);
  }

  /* stage: log, strip, composer */
  /* Encounter (handoff §6): the columns grow from 0 to 272px; the log keeps its width. */
  .arena {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .side {
    width: 0;
    opacity: 0;
    flex: none;
    overflow-x: hidden;
    overflow-y: auto;
    scrollbar-width: thin;
    transition: width 700ms var(--ease-settle), opacity 500ms ease-out;
  }
  .side.shown {
    width: 272px;
    opacity: 1;
  }
  .side.shown.wide {
    width: 440px;
  }
  .enc-chip {
    border: 1.5px solid var(--hostile);
    border-radius: 999px;
    padding: 2px 10px;
    font: 600 12px var(--ui);
    color: var(--hostile);
    white-space: nowrap;
  }
  .moves {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    margin-top: 6px;
  }
  .move {
    font: 11.5px var(--mono);
    border: 1.5px solid var(--edge);
    border-radius: 999px;
    background: var(--panel);
    color: var(--ink2);
    padding: 2px 10px;
    cursor: pointer;
  }
  .move.on {
    border-color: var(--pc);
    color: var(--pc);
    background: color-mix(in srgb, var(--pc) 10%, var(--panel));
  }
  .moves-hint {
    font: 12px var(--ui);
    color: var(--muted);
  }
  .fight-err {
    font: 12.5px var(--ui);
    color: var(--hostile);
    width: 100%;
  }
  .big-line {
    display: flex;
    align-items: baseline;
    gap: 10px;
    margin: 2px 0 3px;
  }
  .verdict {
    font: 700 18px var(--ui);
    color: var(--ink);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .hp-delta {
    font: 700 22px var(--mono);
    color: var(--hostile);
  }
  .hp-delta.heal {
    color: var(--hp);
  }
  .on {
    font: 13px var(--ui);
    color: var(--ink2);
  }
  .how-note {
    font: 11.5px var(--mono);
    color: var(--muted);
  }
  .stage {
    flex: 1;
    min-height: 0;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 0 24px;
    position: relative;
  }
  .log {
    position: relative;
    flex: 1;
    min-height: 0;
    width: 100%;
    max-width: var(--measure);
    overflow-y: auto;
    scrollbar-width: thin;
    font-family: var(--prose);
    font-size: calc(var(--prose-size) * var(--prose-k));
    line-height: var(--prose-lh);
    display: flex;
    flex-direction: column;
    gap: 20px;
    padding: 24px 6px 34px;
    text-wrap: pretty;
    -webkit-mask-image: linear-gradient(to bottom, transparent 0, #000 28px, #000 calc(100% - 30px), transparent 100%);
    mask-image: linear-gradient(to bottom, transparent 0, #000 28px, #000 calc(100% - 30px), transparent 100%);
  }
  .push {
    margin-top: auto;
  }
  .narration {
    margin: 0;
    color: var(--ink2);
  }
  .entry {
    position: relative;
    flex: none;
  }
  .guide-note {
    border: 1px solid var(--edge);
    border-radius: 8px;
    padding: 8px 14px 10px;
    margin-right: 12%;
    font-family: var(--ui);
    font-size: 13.5px;
    line-height: 1.5;
    background: color-mix(in srgb, var(--edge) 12%, transparent);
  }
  .guide-note .text :global(p) {
    margin: 4px 0;
  }
  .aside-note {
    font-family: var(--ui);
    font-size: 13px;
    color: var(--muted);
    border-left: 2px solid var(--edge);
    padding: 2px 0 2px 12px;
  }
  .aside-note .text {
    color: var(--ink, inherit);
    white-space: pre-wrap;
  }
  .report-tool {
    margin-left: 8px;
  }
  .report-box,
  .bug-card {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 8px;
    font-family: var(--ui);
    font-size: 13px;
  }
  .bug-card {
    border: 1.5px dashed var(--edge);
    border-radius: 8px;
    padding: 8px 12px;
  }
  .bug-card label {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .bug-card label span {
    color: var(--muted);
    font-size: 12px;
  }
  .report-box textarea,
  .bug-card textarea,
  .bug-title {
    font: inherit;
    padding: 4px 6px;
    border: 1px solid var(--edge);
    border-radius: 4px;
    background: transparent;
    color: inherit;
  }
  .bug-title {
    font-weight: 600;
  }
  .reported {
    margin: 4px 0 0;
    font: 12px var(--ui);
    color: var(--muted);
  }
  .note-error {
    color: var(--danger, #b44);
    font-size: 12px;
  }
  .scene-note {
    border-left: 2px solid var(--gm);
    padding: 2px 0 2px 16px;
    font-family: var(--prose);
    font-size: var(--prose-size);
    line-height: var(--prose-lh);
  }
  .scene-note .k-label {
    color: var(--gm);
  }
  :global(.entry.flash) {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .check-note {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 12px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
    font-size: 13.5px;
    max-width: 34em;
  }
  .check-note .die {
    flex: none;
    width: 34px;
    height: 34px;
    display: grid;
    place-items: center;
    border-radius: 8px;
    border: 1.5px solid var(--edge);
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }
  .check-note .k-label {
    color: var(--kyma);
  }
  .check-body {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .check-line {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 10px;
    color: var(--ink2);
  }
  .check-action {
    font-style: italic;
  }
  .check-outcome {
    color: var(--ink);
  }
  .check-note.critical .die,
  .check-note.success .die {
    border-color: var(--hp);
    color: var(--hp);
  }
  .check-note.failure .die,
  .check-note.fumble .die {
    border-color: var(--hostile);
    color: var(--hostile);
  }
  .dice {
    display: flex;
    gap: 4px;
    align-items: center;
    flex: none;
  }
  .dice button {
    font-size: 12px;
    padding: 3px 8px !important;
    white-space: nowrap;
    color: var(--ink2);
  }
  .dice button.on {
    color: var(--ink);
    font-weight: 700;
    border-color: var(--edge) !important;
  }
  .scene-note .text {
    font-style: italic;
    color: var(--ink2);
  }
  .npc {
    display: flex;
    gap: 14px;
  }
  .npc-face {
    flex: none;
    margin-top: 4px;
  }
  .body {
    flex: 1;
    min-width: 0;
  }
  .name-row {
    font-family: var(--ui);
    font-size: 13.5px;
    display: flex;
    gap: 8px;
    align-items: baseline;
    line-height: 1.4;
  }
  .kind {
    font: 500 10px var(--mono);
    letter-spacing: 0.14em;
    color: var(--muted);
  }
  .rt {
    font: 11px var(--mono);
    color: var(--muted);
  }
  .meter {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin-left: 10px;
    font: 11px/1 var(--mono, monospace);
    color: var(--ink-soft, inherit);
    opacity: 0.75;
    cursor: help;
  }
  .meter-bar {
    width: 44px;
    height: 4px;
    border-radius: 2px;
    background: var(--line);
    overflow: hidden;
  }
  .meter-bar > span {
    display: block;
    height: 100%;
    background: var(--focus);
  }
  .meter-note {
    margin-left: 2px;
  }
  .meter-note.failed {
    color: var(--danger, #b44);
  }
  .meter.over .meter-bar > span {
    background: var(--warn, var(--focus));
  }
  .branched-from {
    margin: 12px 0 18px;
    font-size: 12px;
    color: var(--muted);
    text-align: center;
  }
  .branched-from a {
    color: inherit;
    text-decoration: underline;
  }
  .in-view-line {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 18px 0;
    font-size: 11px;
    letter-spacing: 0.04em;
    opacity: 0.6;
  }
  .in-view-line::before,
  .in-view-line::after {
    content: '';
    flex: 1;
    border-top: 1px dotted var(--edge);
  }
  .waiting-count {
    font-variant-numeric: tabular-nums;
    opacity: 0.8;
  }
  /* A line jumped to flashes for 2.2s (jumpToLine). */
  :global(.entry.found) {
    animation: found 2.2s ease-out;
  }
  @keyframes found {
    0%,
    40% {
      background: var(--hl);
    }
    100% {
      background: transparent;
    }
  }
  /* Which model voiced a selected line (D-126). */
  .voiced {
    margin: 2px 0 6px;
    font-size: 12px;
    color: var(--muted);
  }
  .voiced b {
    font-weight: 500;
  }
  /* A selected line: a 4% tint, a ✎ and the row of actions under its text. */
  .entry.sel {
    background: color-mix(in srgb, var(--ink) 4%, transparent);
  }
  .entry[data-pick]:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .pen {
    font-size: 12px;
    color: var(--muted);
  }
  .kept-ok {
    font: 500 10.5px var(--mono);
    letter-spacing: 0.04em;
    color: var(--ink2);
  }
  /* The words the journal keeps: a faint underline, visible to the reader only. */
  :global(.kept) {
    text-decoration: underline 2px color-mix(in srgb, var(--pc) 45%, transparent);
    text-underline-offset: 3px;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 8px;
    margin-top: 10px;
    font-family: var(--ui);
    font-size: 12px;
    color: var(--muted);
  }
  .wtd {
    font: 500 10px var(--mono);
    letter-spacing: 0.14em;
    color: var(--muted);
    margin-right: 2px;
  }
  .or {
    color: var(--muted);
  }
  .pick {
    font: 700 12px var(--ui);
    color: var(--ink);
    background: transparent;
    border: 1.5px solid var(--edge) !important;
    border-radius: 999px;
    padding: 2px 11px !important;
    white-space: nowrap;
  }
  .pick:hover {
    background: var(--panel);
  }
  .tools {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .tools button {
    font: 11px var(--mono);
    color: var(--muted);
  }
  .tools button:hover {
    color: var(--ink);
  }
  .tools i {
    font-style: normal;
    color: var(--muted);
  }
  .tools button.armed {
    color: var(--hostile);
  }
  .edited {
    font: 10px var(--mono);
    color: var(--muted);
  }
  .editor {
    margin-top: 4px;
  }
  .editor textarea {
    display: block;
    width: 100%;
    box-sizing: border-box;
    min-height: 2.5em;
    resize: none;
    overflow: hidden;
    font: inherit;
    font-size: inherit;
    line-height: inherit;
    color: var(--ink);
    background: var(--raise);
    border: 1.5px solid var(--edge);
    border-radius: 8px;
    padding: 6px 10px;
  }
  .reading {
    margin-top: 4px;
    font: 13px var(--ui);
  }
  .reading-lead {
    margin: 0 0 6px;
    color: var(--muted);
  }
  .beats {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 4px;
  }
  .beat {
    display: grid;
    grid-template-columns: 6.5em 1fr;
    gap: 8px;
    align-items: baseline;
  }
  .beat-kind {
    font: 11px var(--mono);
    text-transform: uppercase;
    letter-spacing: 0.04em;
    padding: 2px 6px;
    border: 1.5px solid var(--edge);
    border-radius: 6px;
    background: var(--raise);
    color: var(--ink);
    cursor: pointer;
  }
  .beat-kind:disabled {
    cursor: default;
    border-style: dashed;
    color: var(--muted);
  }
  .beat-think .beat-kind {
    border-style: dotted;
    color: var(--muted);
  }
  .beat-think .beat-text {
    font-style: italic;
    color: var(--muted);
  }
  .beat-say .beat-text {
    color: var(--speech);
  }
  .edit-actions {
    display: flex;
    gap: 8px;
    margin-top: 6px;
  }
  .edit-actions .small {
    font: 12.5px var(--ui);
    padding: 3px 12px;
  }
  .text {
    margin-top: 4px;
    overflow-wrap: anywhere;
  }
  .text.folded {
    max-height: calc(var(--prose-size) * var(--prose-k) * var(--prose-lh) * var(--fold-lines));
    overflow: hidden;
    -webkit-mask-image: linear-gradient(to bottom, #000 60%, transparent);
    mask-image: linear-gradient(to bottom, #000 60%, transparent);
  }
  .read-on,
  .collapse {
    display: inline-flex;
    margin-top: 6px;
    font-family: var(--ui);
    font-size: 13px;
    font-weight: 700;
    color: var(--pc);
  }
  .collapse {
    font-weight: 400;
    color: var(--muted);
  }
  .cut {
    margin-top: 8px;
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
    font: 12px var(--mono);
    color: var(--muted);
    border: 1px dashed var(--edge);
    border-radius: 6px;
    padding: 5px 10px;
  }
  .budget {
    font-family: var(--ui);
    font-size: 12.5px;
    text-decoration: none;
  }
  .cut button {
    font-family: var(--ui);
    font-size: 13px;
    font-weight: 700;
    color: var(--pc);
  }
  .pc {
    border-left: 3px solid var(--pc);
    padding-left: 16px;
  }
  .pc .text {
    margin-top: 2px;
  }
  .pending .kind::after {
    content: ' · SENDING';
  }
  .ooc {
    font-family: var(--ui);
  }
  .ooc-box {
    border: 1.5px dashed var(--edge);
    border-radius: 8px;
    padding: 8px 14px 10px;
  }
  .ooc-who {
    font: 500 13px var(--ui);
    color: var(--muted);
  }
  .ooc .text {
    margin-top: 4px;
    font-family: var(--ui);
    font-size: 13px;
    line-height: 1.5;
    color: var(--ink);
  }
  .ooc-hint {
    margin: 6px 0 0 18px;
    font: 11px var(--mono);
    color: var(--muted);
  }
  .replying {
    margin: 4px 0 0;
    color: var(--muted);
    font-style: italic;
  }
  .dots i {
    font-style: normal;
    animation: blink 1.2s infinite;
  }
  .dots i:nth-child(2) {
    animation-delay: 0.2s;
  }
  .dots i:nth-child(3) {
    animation-delay: 0.4s;
  }
  @keyframes blink {
    0%,
    100% {
      opacity: 0.2;
    }
    50% {
      opacity: 1;
    }
  }
  .again {
    margin-top: 6px;
    font-size: 13px;
    font-weight: 700;
    color: var(--pc);
  }
  /* "Leave holding" is asked in the page, in Kyma's voice (REVIEW-D 2b). */
  .hold-for {
    margin-top: 8px;
    padding: 10px 14px;
    border-radius: 10px;
    background: var(--raise);
    border: 1.5px solid var(--edge);
    display: flex;
    flex-direction: column;
    gap: 8px;
    font-size: 14px;
  }
  .hold-for input {
    font: inherit;
    padding: 6px 10px;
    border-radius: 8px;
    border: 1.5px solid var(--edge);
    background: var(--field, transparent);
    color: inherit;
  }
  .hold-row {
    display: flex;
    gap: 8px;
  }
  .hold-for .act {
    font-size: 13px;
    padding: 5px 12px;
    cursor: pointer;
  }
  .hold-for .ghost {
    background: none;
    border: 0;
    color: var(--muted);
    font: inherit;
    font-size: 13px;
    cursor: pointer;
  }
  /* The jump pill sits in the strip's row, at the log's left edge, so it
     never covers the text it points back into. */
  .jump-row {
    position: relative;
    width: 100%;
    max-width: var(--measure);
    height: 0;
    flex: none;
    z-index: 4;
  }
  .jump {
    position: absolute;
    top: 34px;
    left: 0;
    font-size: 12.5px;
    font-weight: 700;
    padding: 6px 14px !important;
    border-radius: 999px;
    background: var(--raise) !important;
    border: 1.5px solid var(--edge) !important;
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.12);
    white-space: nowrap;
    z-index: 3;
  }
  .test-bar {
    width: 100%;
    max-width: var(--measure);
    margin: 0 0 8px;
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    font: 13px var(--ui);
    color: var(--muted);
  }
  .test-bar button {
    padding: 4px 12px;
    font: 13px var(--ui);
  }
  .composer {
    width: 100%;
    max-width: var(--measure);
    padding-bottom: 18px;
    flex: none;
  }
  .composer.ended {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    margin-bottom: 18px;
    padding: 10px 12px 10px 18px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: var(--r-input);
    font-family: var(--ui);
  }
  /* A designer's test-fired beat: the one trace of testing the log keeps. */
  .scene-note .k-label.test-beat {
    color: var(--kyma);
  }
  .composer.ended .k-primary {
    padding: 8px 14px;
    font-size: 13px;
  }
  .ended-line {
    margin: 0 auto 0 0;
    font: 500 14px var(--ui);
    color: var(--ink2);
  }
  .reopen {
    font-size: 13px;
    font-weight: 700;
    color: var(--pc);
  }
  .box {
    display: flex;
    align-items: flex-end;
    gap: 10px;
    background: var(--panel);
    border: 1px solid var(--line);
    border-radius: 14px;
    padding: 12px 12px 12px 18px;
  }
  .box:focus-within {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  textarea {
    flex: 1;
    resize: none;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--ink);
    font-family: var(--prose);
    font-size: calc(var(--prose-size) * var(--prose-k));
    line-height: 1.5;
    padding: 0;
    max-height: 30vh;
  }
  textarea:focus-visible {
    outline: none;
  }
  textarea::placeholder {
    color: var(--muted);
  }
  .send {
    font-size: 12.5px;
    font-weight: 700;
    color: var(--ink2);
    padding: 3px 10px !important;
    white-space: nowrap;
  }
  .send:disabled {
    opacity: 0.45;
    cursor: default;
  }
  @media (prefers-reduced-motion: reduce) {
    .dots i {
      animation: none;
    }
    /* No slide: the stage and the room cross-fade in 150ms. */
    .session,
    .bs-host {
      transition: opacity 150ms linear;
    }
    .session.away {
      transform: none;
      opacity: 0;
    }
    .bs-host.shown {
      transition-delay: 0ms;
    }
  }
</style>
