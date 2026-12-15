<script lang="ts">
  import SeamsLine from '$lib/kyma/components/SeamsLine.svelte';
  // Play home (chat-vertical handoff screen 2 + roster-import addendum):
  // Sessions column, character roster with shelves / tags / search /
  // grid | list, the read-first reader, and every import entry point.
  import { onMount } from 'svelte';
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import Portrait from '$lib/kyma/components/Portrait.svelte';
  import Reader from '$lib/kyma/components/Reader.svelte';
  import ImportToast from '$lib/kyma/components/ImportToast.svelte';
  import PasteJsonDialog from '$lib/kyma/components/PasteJsonDialog.svelte';
  import StChatImportDialog from '$lib/kyma/components/StChatImportDialog.svelte';
  import LorebookImportDialog from '$lib/kyma/components/LorebookImportDialog.svelte';
  import NewSessionDialog from '$lib/kyma/components/NewSessionDialog.svelte';
  import Limits from '$lib/kyma/components/Limits.svelte';
  import { consentFor, type Holds } from '$lib/kyma/encounter';
  import { message as errText } from '$lib/kyma/chat';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import { library } from '$lib/kyma/library-store.svelte';
  import { isTauri, archiveCharacter, restoreCharacter, type CardView } from '$lib/kyma/library';
  import { listSessions, listSessionsWith, assistantEnsure, createSession, guideTestTable, guideTestsWaiting, type SessionSummary } from '$lib/kyma/chat';
  import { trashSessions, restoreSessions, listTrash, deleteCost, deleteForGood, starSessions, orderSessions, renameSession, branchSession, type DeleteCost } from '$lib/kyma/chat';
  import { prefs, testerOn } from '$lib/kyma/prefs.svelte';
  import { readingQueue, READ_WORDS } from '$lib/kyma/cast/reading-queue.svelte';

  let pane: HTMLDivElement;
  let pasteOpen = $state(false);
  /** A SillyTavern chat file picked for import. */
  let chatPath = $state<string | null>(null);
  let newFlagOpen = $state(false);
  let newFlagLabel = $state('');
  let setupOpen = $state(false);
  let sessions = $state<SessionSummary[]>([]);

  const CARD_EXTS = ['png', 'json', 'charx'];

  // Readings run in the background after import (Scene engine S2); the
  // roster shows "Reading…" while one runs and picks up the result after.
  let seenFinished = 0;
  $effect(() => {
    const n = readingQueue.finished;
    if (n === seenFinished) return;
    seenFinished = n;
    library.load();
  });
  // Grid tiles name only what's moving or stuck; list rows say it all.
  const TILE_STATES = ['reading', 'queued', 'failed'];
  const readState = (c: CardView) => readingQueue.stateOf(c.id, c.reading);

  onMount(() => {
    readingQueue.start();
    // ?read=<id>: open the Reader on a character, e.g. one just saved in Create.
    const read = page.url.searchParams.get('read');
    library.load().then(() => {
      if (read && library.cards.some((c) => c.id === read)) library.openReader(read);
    });
    if (!isTauri()) return;
    // Back from a session moved to Trash: offer Undo here.
    const trashed = page.url.searchParams.get('trashed');
    if (trashed) showUndo([trashed], 'Session moved to Trash');
    listTrash()
      .then((t) => (trash = t))
      .catch(() => {});
    listSessions()
      .then((s) => {
        sessions = s;
        // First run: the guide is your first conversation, once. Not when
        // you arrive to read someone (e.g. just saved from Create).
        if (!s.length && !read && !welcomed()) askKyma();
      })
      .catch(() => {});
    // In the app, Tauri owns file drops and hands us real paths. The roster
    // pane is the only drop target (not the Sessions column or the reader).
    let unlisten: (() => void) | undefined;
    import('@tauri-apps/api/webview').then(async ({ getCurrentWebview }) => {
      unlisten = await getCurrentWebview().onDragDropEvent((ev) => {
        const p = ev.payload;
        if (p.type === 'leave') {
          library.dragOver = false;
          return;
        }
        const inside = overPane(p.position.x, p.position.y);
        if (p.type === 'enter' || p.type === 'over') library.dragOver = inside;
        if (p.type === 'drop') {
          library.dragOver = false;
          if (inside) library.importPaths(p.paths);
        }
      });
    });
    return () => unlisten?.();
  });

  const WELCOMED_KEY = 'kyma.welcomed';
  const welcomed = () => {
    try {
      return localStorage.getItem(WELCOMED_KEY) === '1';
    } catch {
      return true; // can't remember it, so don't open it every launch
    }
  };

  /** Tests waiting in the guide's list (Settings › Tester tools). */
  let testsWaiting = $state<number | null>(null);
  $effect(() => {
    if (testerOn() && isTauri()) guideTestsWaiting().then((n) => (testsWaiting = n)).catch(() => {});
  });

  /** Open a test table: Odile to play with, Kyma outside the story. */
  async function testWhatsNew() {
    try {
      let name = '';
      try {
        name = localStorage.getItem('kyma.userName') ?? '';
      } catch {}
      const s = await guideTestTable(name);
      await goto(`/session?id=${encodeURIComponent(s.id)}`);
    } catch {
      // No app: nothing to open.
    }
  }

  /** Open a chat with Kyma, the built-in guide (first run, and the Ask Kyma button). */
  async function askKyma() {
    try {
      localStorage.setItem(WELCOMED_KEY, '1');
    } catch {}
    try {
      const id = await assistantEnsure();
      let name = '';
      try {
        name = localStorage.getItem('kyma.userName') ?? '';
      } catch {}
      const s = await createSession([id], { character_id: id, index: 0 }, name);
      await goto(`/session?id=${encodeURIComponent(s.id)}`);
    } catch {
      // No app, or the roster couldn't take the guide: the Play home still works.
    }
  }

  function overPane(x: number, y: number) {
    if (!pane) return false;
    const r = pane.getBoundingClientRect();
    const px = x / devicePixelRatio;
    const py = y / devicePixelRatio;
    return px >= r.left && px <= r.right && py >= r.top && py <= r.bottom;
  }

  // Browser-only (pnpm dev) drag handling; in the app Tauri intercepts drops.
  function onDragOver(e: DragEvent) {
    if (isTauri() || !e.dataTransfer?.types.includes('Files')) return;
    e.preventDefault();
    library.dragOver = true;
  }
  function onDragLeave(e: DragEvent) {
    if (isTauri()) return;
    if (!pane.contains(e.relatedTarget as Node | null)) library.dragOver = false;
  }
  async function onDrop(e: DragEvent) {
    if (isTauri()) return;
    e.preventDefault();
    library.dragOver = false;
    for (const f of Array.from(e.dataTransfer?.files ?? [])) {
      if (f.name.toLowerCase().endsWith('.json')) await library.importText(await f.text());
    }
  }

  async function chooseFiles() {
    library.closeMenus();
    if (!isTauri()) return;
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({
      multiple: true,
      filters: [{ name: 'Character cards', extensions: CARD_EXTS }]
    });
    if (picked) library.importPaths(Array.isArray(picked) ? picked : [picked]);
  }

  async function chooseFolder() {
    library.closeMenus();
    if (!isTauri()) return;
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ directory: true, multiple: false });
    if (picked) library.importPaths(Array.isArray(picked) ? picked : [picked]);
  }

  async function chooseChat() {
    library.closeMenus();
    if (!isTauri()) return;
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ multiple: false, filters: [{ name: 'SillyTavern chats', extensions: ['jsonl'] }] });
    if (typeof picked === 'string') chatPath = picked;
  }

  /** A lorebook file picked for import (B1c). */
  let bookPath = $state<string | null>(null);

  async function chooseBook() {
    library.closeMenus();
    if (!isTauri()) return;
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ multiple: false, filters: [{ name: 'Lorebook or card', extensions: ['json', 'png'] }] });
    if (typeof picked === 'string') bookPath = picked;
  }

  function openPaste() {
    library.closeMenus();
    pasteOpen = true;
  }

  async function addFlag(e: Event) {
    e.preventDefault();
    if (!newFlagLabel.trim()) return;
    await library.newFlag(newFlagLabel);
    newFlagLabel = '';
    newFlagOpen = false;
    library.shelfMenu = false;
  }

  function onWindowClick(e: MouseEvent) {
    const t = e.target as HTMLElement;
    if (!t.closest('[data-menu]')) {
      library.closeMenus();
      rowMenu = null;
      cardMenu = null;
    }
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      if (rowMenu) rowMenu = null;
      else if (cardMenu) cardMenu = null;
      else if (confirmGone) confirmGone = null;
      else if (library.importMenu || library.shelfMenu || library.tagMenu) library.closeMenus();
      else if (library.reader) library.closeReader();
    }
  }

  const dropSub = $derived(
    library.currentShelf.isFlag
      ? `They'll be filed under ${library.currentShelf.icon} ${library.currentShelf.label} as well as All`
      : 'PNG, JSON or CharX · several at once is fine'
  );
  // What the picked characters hold to, shown before anything is started (D-065).
  let holds = $state<Holds[]>([]);
  let starting = $state(false);
  let startError = $state('');
  const remembered = (k: string) => {
    try {
      return localStorage.getItem(k) ?? '';
    } catch {
      return '';
    }
  };
  const quickPc = $derived.by(() => {
    const id = remembered('kyma.playAs');
    return id && !library.selectedCards.some((c) => c.id === id) ? (library.cards.find((c) => c.id === id) ?? null) : null;
  });
  const quickFirst = $derived(library.selectedCards.find((c) => c.first_mes.trim()) ?? null);
  $effect(() => {
    const ids = [...(quickPc ? [quickPc.id] : []), ...library.selectedCards.map((c) => c.id)];
    if (!ids.length) {
      holds = [];
      return;
    }
    consentFor(ids)
      .then((h) => (holds = h))
      .catch(() => (holds = []));
  });

  /** One click: the greeting, your remembered name or character, no form.
   *  Options… opens the full setup. */
  async function quickStart() {
    if (starting || !library.selectedCards.length) return;
    starting = true;
    startError = '';
    try {
      const s = await createSession(
        library.selectedCards.map((c) => c.id),
        quickFirst ? { character_id: quickFirst.id, index: 0 } : null,
        remembered('kyma.userName'),
        quickPc?.id ?? null
      );
      await goto(`/session?id=${encodeURIComponent(s.id)}`);
    } catch (e) {
      startError = errText(e);
      starting = false;
    }
  }

  function openSetup() {
    if (library.selected.length) setupOpen = true;
  }

  /** Enter opens the reader; Space (a native click) selects. */
  function onTileKey(e: KeyboardEvent, id: string) {
    if (e.key !== 'Enter') return;
    e.preventDefault();
    library.openReader(id);
  }

  const castCard = (id: string) => library.cards.find((c) => c.id === id);
  const ago = (iso: string) => {
    const m = Math.round((Date.now() - Date.parse(iso)) / 60000);
    if (m < 1) return 'just now';
    if (m < 60) return `${m}m ago`;
    if (m < 60 * 24) return `${Math.round(m / 60)}h ago`;
    return `${Math.round(m / 1440)}d ago`;
  };

  // Sessions by character (D-185). Picking characters narrows the list to the
  // sessions with all of them (across their versions); "Only them" is the
  // exact group. With nobody picked, the list is by date or by character.
  // My order (D-255) is the third view: rows you drag, new ones on top.
  const VIEW_KEY = 'kyma.sessionsView';
  type View = 'recent' | 'character' | 'mine';
  const savedView = remembered(VIEW_KEY);
  let view = $state<View>(savedView === 'character' || savedView === 'mine' ? savedView : 'recent');
  function setView(v: View) {
    view = v;
    try {
      localStorage.setItem(VIEW_KEY, v);
    } catch {}
  }
  let exact = $state(false);
  let withPicked = $state<SessionSummary[] | null>(null);
  $effect(() => {
    void refreshed;
    const ids = library.selected.slice();
    const only = exact;
    if (!ids.length || !isTauri()) {
      withPicked = null;
      return;
    }
    listSessionsWith(ids, only)
      .then((s) => {
        if (ids.join() === library.selected.join() && only === exact) withPicked = s;
      })
      .catch(() => (withPicked = null));
  });
  const names = (list: string[]) => (list.length < 3 ? list.join(' and ') : `${list.slice(0, -1).join(', ')} and ${list[list.length - 1]}`);
  const pickedNames = $derived(names(library.selectedCards.map((c) => c.name)));

  /** One group per character, newest session first; a session sits under each of its characters. */
  type Group = { root: string; name: string; card: CardView | undefined; sessions: SessionSummary[] };
  const groups = $derived.by(() => {
    const out = new Map<string, Group>();
    for (const s of sessions) {
      for (const c of s.characters) {
        let g = out.get(c.root);
        if (!g) {
          const card = c.current ? castCard(c.current) : undefined;
          g = { root: c.root, name: card?.name ?? c.name, card, sessions: [] };
          out.set(c.root, g);
        }
        if (!g.sessions.includes(s)) g.sessions.push(s);
      }
    }
    return [...out.values()];
  });
  /** The open character's sessions, in the Reader. */
  const readerSessions = $derived(
    library.readerCard ? sessions.filter((s) => s.characters.some((c) => c.current === library.readerCard?.id || c.id === library.readerCard?.id)) : []
  );

  // ── Keeping sessions: the row menu, Trash, stars, My order (D-249, D-251, D-255) ──
  let trash = $state<SessionSummary[]>([]);
  let trashOpen = $state(false);
  /** The row whose ⋯ menu is open. */
  let rowMenu = $state<string | null>(null);
  /** The open row menu opens upward: the list scrolls, so it would be cut off below. */
  let rowMenuUp = $state(false);
  function openRowMenu(id: string, from: Element) {
    const list = from.closest('.session-list')?.getBoundingClientRect();
    const at = from.getBoundingClientRect();
    rowMenuUp = !!list && at.bottom + 260 > list.bottom && at.top - list.top > list.bottom - at.bottom;
    rowMenu = id;
  }
  /** The roster card's ⋯ menu (Versions / Archive), mirroring the session row menu. */
  function openCardMenu(id: string, from: Element) {
    const roster = from.closest('.roster')?.getBoundingClientRect();
    const at = from.getBoundingClientRect();
    cardMenuUp = !!roster && at.bottom + 120 > roster.bottom;
    cardMenu = id;
  }
  /** Versions opens the Reader, where the version dropdown lives (F2). */
  function openVersions(c: CardView) {
    cardMenu = null;
    library.openReader(c.id);
  }
  /** Archive (F5): soft and reversible. The shipped guide/partner refuse - surface its words. */
  async function archiveCard(c: CardView) {
    cardMenu = null;
    cardError = '';
    try {
      await archiveCharacter(c.id);
      await library.load();
      showUndo([c.id], `Archived ${c.name}`, 'character');
    } catch (e) {
      cardError = String(e);
    }
  }
  let renaming = $state<string | null>(null);
  let renameText = $state('');
  let undo = $state<{ ids: string[]; text: string; kind: 'sessions' | 'character' } | null>(null);
  let undoTimer: ReturnType<typeof setTimeout> | undefined;
  /** The roster card whose ⋯ menu is open (Versions / Archive), mirroring the session row menu. */
  let cardMenu = $state<string | null>(null);
  let cardMenuUp = $state(false);
  let cardError = $state('');
  /** Delete for good waits on this confirm, which says what goes and what stays. */
  let confirmGone = $state<{ ids: string[]; cost: DeleteCost } | null>(null);
  let keepError = $state('');
  /** Bumped after every change so the picked-characters list reads again. */
  let refreshed = $state(0);

  async function refresh() {
    if (!isTauri()) return;
    try {
      [sessions, trash] = await Promise.all([listSessions(), listTrash()]);
      refreshed++;
    } catch (e) {
      keepError = errText(e);
    }
  }
  function showUndo(ids: string[], text: string, kind: 'sessions' | 'character' = 'sessions') {
    clearTimeout(undoTimer);
    undo = { ids, text, kind };
    undoTimer = setTimeout(() => (undo = null), 8000);
  }
  /** Undo is the same lever reversed: sessions come back from Trash, an archived character from the parts bin. */
  async function undoLast() {
    if (!undo) return;
    const { ids, kind } = undo;
    undo = null;
    if (kind === 'character') {
      await restoreCharacter(ids[0]).catch((e) => (keepError = errText(e)));
      await library.load();
    } else {
      await restoreSessions(ids).catch((e) => (keepError = errText(e)));
      await refresh();
    }
  }
  /** One row's Move to Trash takes it even if starred: you chose that one (D-251). */
  async function toTrash(ids: string[], includeStarred: boolean) {
    rowMenu = null;
    keepError = '';
    try {
      const r = await trashSessions(ids, includeStarred);
      await refresh();
      const what = r.moved === 1 ? 'Session' : `${r.moved} sessions`;
      if (r.moved) showUndo(ids, `${what} moved to Trash${r.kept_starred ? ` · ${r.kept_starred} starred kept` : ''}`);
    } catch (e) {
      keepError = errText(e);
    }
  }

  async function toggleStar(s: SessionSummary) {
    rowMenu = null;
    await starSessions([s.id], !s.starred).catch((e) => (keepError = errText(e)));
    await refresh();
  }
  /** Branch (D-250): a copy of the whole session, opened next; this one stays. */
  async function branchRow(s: SessionSummary) {
    rowMenu = null;
    try {
      const b = await branchSession(s.id, null);
      await goto(`/session?id=${encodeURIComponent(b.id)}`);
    } catch (e) {
      keepError = errText(e);
    }
  }
  function startRename(s: SessionSummary) {
    rowMenu = null;
    renaming = s.id;
    renameText = s.title;
  }
  async function saveRename(s: SessionSummary) {
    const t = renameText.trim();
    renaming = null;
    if (!t || t === s.title) return;
    await renameSession(s.id, t).catch((e) => (keepError = errText(e)));
    await refresh();
  }
  function onRenameKey(e: KeyboardEvent, s: SessionSummary) {
    if (e.key === 'Enter') saveRename(s);
    else if (e.key === 'Escape') {
      e.stopPropagation();
      renaming = null;
    }
  }
  function focusIn(node: HTMLInputElement) {
    node.focus();
    node.select();
  }

  /** My order: the ones you haven't placed (newest first) above the placed ones. */
  const mine = $derived([
    ...sessions.filter((s) => s.position === null),
    ...sessions.filter((s) => s.position !== null).sort((a, b) => (a.position ?? 0) - (b.position ?? 0))
  ]);
  async function setOrder(ids: string[]) {
    await orderSessions(ids).catch((e) => (keepError = errText(e)));
    await refresh();
  }
  /** Drag by the grip: pointer events, so it works in every webview. */
  let dragging = $state<string | null>(null);
  let dragOver = $state<string | null>(null);
  function grab(e: PointerEvent, id: string) {
    e.preventDefault();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    dragging = id;
    dragOver = id;
  }
  function drag(e: PointerEvent) {
    if (!dragging) return;
    const el = document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>('[data-row]');
    if (el?.dataset.row) dragOver = el.dataset.row;
  }
  function drop() {
    const [id, to] = [dragging, dragOver];
    dragging = dragOver = null;
    if (!id || !to || id === to) return;
    const ids = mine.map((s) => s.id);
    const from = ids.indexOf(id);
    const at = ids.indexOf(to);
    ids.splice(from, 1);
    ids.splice(at, 0, id);
    setOrder(ids);
  }
  function move(s: SessionSummary, by: number) {
    rowMenu = null;
    const ids = mine.map((x) => x.id);
    const i = ids.indexOf(s.id);
    const j = i + by;
    if (i < 0 || j < 0 || j >= ids.length) return;
    [ids[i], ids[j]] = [ids[j], ids[i]];
    setOrder(ids);
  }
  function onGripKey(e: KeyboardEvent, s: SessionSummary) {
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault();
      move(s, e.key === 'ArrowUp' ? -1 : 1);
    }
  }

  /** Days left before the auto-empty takes it (D-249). */
  const daysLeft = (iso: string | null) => Math.max(0, 30 - Math.floor((Date.now() - Date.parse(iso ?? '')) / 86_400_000));
  async function askGone(ids: string[]) {
    try {
      confirmGone = { ids, cost: await deleteCost(ids) };
    } catch (e) {
      keepError = errText(e);
    }
  }
  async function gone() {
    if (!confirmGone) return;
    const ids = confirmGone.ids;
    confirmGone = null;
    await deleteForGood(ids).catch((e) => (keepError = errText(e)));
    await refresh();
    if (!trash.length) trashOpen = false;
  }
  async function restore(ids: string[]) {
    await restoreSessions(ids).catch((e) => (keepError = errText(e)));
    await refresh();
    if (!trash.length) trashOpen = false;
  }
  const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
  const goneText = (c: DeleteCost) =>
    `Delete ${c.sessions === 1 ? 'this session' : `${c.sessions} sessions`} for good? ` +
    `${plural(c.lines, 'line')}${c.canon ? ` and ${plural(c.canon, 'session canon fact')}` : ''} go, with their journal marks.` +
    `${c.sent_to_world ? ` The ${plural(c.sent_to_world, 'fact')} already sent to a world stay in it.` : ''} This can't be undone.`;

  const played = (n: number) => (n ? `played ${n}×` : 'never');
  const blurb = (t: string, name: string) =>
    t.replaceAll('{{char}}', name).replaceAll('{{user}}', 'you').replace(/\s+/g, ' ').trim();
</script>

<svelte:window onclick={onWindowClick} onkeydown={onKey} />

{#snippet row(s: SessionSummary, ordering = false)}
  {@const older = s.characters.filter((c) => c.current && c.current !== c.id).map((c) => `${c.name} v${c.version}`).join(', ')}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <li
    class="row"
    class:lifted={dragging === s.id}
    class:drop-here={dragging && dragOver === s.id && dragging !== s.id}
    data-row={s.id}
    oncontextmenu={(e) => {
      e.preventDefault();
      openRowMenu(s.id, e.currentTarget);
    }}
  >
    {#if ordering}
      <button aria-label="Drag {s.title}" class="grip" title="Drag to reorder, or use the arrow keys" onpointerdown={(e) => grab(e, s.id)} onpointermove={drag} onpointerup={drop} onkeydown={(e) => onGripKey(e, s)}>⋮⋮</button>
    {/if}
    {#if renaming === s.id}
      <input aria-label="Name for {s.title}" class="rename" use:focusIn bind:value={renameText} onkeydown={(e) => onRenameKey(e, s)} onblur={() => saveRename(s)} />
    {:else}
    <button aria-label="Open session {s.title}" class="session" onclick={() => goto(`/session?id=${encodeURIComponent(s.id)}`)}>
      <span class="session-cast">
        {#each s.cast.slice(0, 3) as m (m.id)}
          {@const c = castCard(m.id) ?? castCard(s.characters.find((x) => x.id === m.id)?.current ?? '')}
          {#if c}<Portrait card={c} size={28} />{/if}
        {/each}
      </span>
      <span class="session-main">
        <span class="session-title">{#if s.starred}<span class="starred-mark" title="Starred: kept by bulk delete and the Trash">★</span>{/if}{s.title}{#if older}<span class="session-version" title="Played with an earlier version">{older}</span>{/if}{#if s.parent_title}<span class="session-branch" title="Branched from {s.parent_title}">⑂ from {s.parent_title}</span>{/if}{#if s.branches}<span class="session-branch" title="{s.branches} {s.branches === 1 ? 'branch' : 'branches'} made from this one">⑂ {s.branches}</span>{/if}{#if s.bundle}<span class="session-branch" title="Runs the bundle {s.bundle.name} {s.bundle.version}{s.bundle.branch_of ? `, a branch of ${s.bundle.branch_of}` : ''}{s.bundle.changed ? ', edited' : ''}{s.bundle.via === 'world' ? ' (its world runs it)' : ''}">▣ {s.bundle.name}{s.bundle.changed ? ' (edited)' : ''}</span>{/if}</span>
        <span class="session-line">{s.last_line.replace(/\*+/g, '') || 'No lines yet'}</span>
        <SeamsLine kind="session" id={s.id} inline />
      </span>
      <span class="session-when">{ago(s.updated_at)}</span>
    </button>
    {/if}
    <div class="row-anchor" data-menu>
      <button aria-label="Options for {s.title}" class="row-more" aria-haspopup="menu" aria-expanded={rowMenu === s.id} onclick={(e) => (rowMenu === s.id ? (rowMenu = null) : openRowMenu(s.id, e.currentTarget))}>⋯</button>
      {#if rowMenu === s.id}
        <div class="k-popover row-pop" class:up={rowMenuUp} role="menu">
          <button aria-label="Open {s.title}" role="menuitem" class="imp-item" onclick={() => goto(`/session?id=${encodeURIComponent(s.id)}`)}>Open</button>
          <button aria-label="{s.starred ? 'Unstar' : 'Star'} {s.title}" role="menuitem" class="imp-item" onclick={() => toggleStar(s)}>{s.starred ? '☆ Unstar' : '★ Star'}</button>
          <button aria-label="Branch {s.title}" role="menuitem" class="imp-item" title="A new session that starts as a copy of this one. This one stays as it is." onclick={() => branchRow(s)}>⑂ Branch</button>
          <button aria-label="Rename {s.title}" role="menuitem" class="imp-item" onclick={() => startRename(s)}>Rename</button>
          {#if ordering}
            <button aria-label="Move {s.title} up" role="menuitem" class="imp-item" onclick={() => move(s, -1)}>Move up</button>
            <button aria-label="Move {s.title} down" role="menuitem" class="imp-item" onclick={() => move(s, 1)}>Move down</button>
          {/if}
          <div class="row-sep" role="separator"></div>
          <button aria-label="Move {s.title} to Trash" role="menuitem" class="imp-item danger" onclick={() => toTrash([s.id], true)}>Move to Trash</button>
        </div>
      {/if}
    </div>
  </li>
{/snippet}

{#snippet trashPane()}
  <div class="trash" aria-label="Trash">
    <div class="filter-head">
      <button aria-label="Back to sessions from Trash" class="start-one" onclick={() => ((trashOpen = false), (confirmGone = null))}>← Sessions</button>
      <span class="k-label">Trash · {trash.length}</span>
    </div>
    <p class="tray-note">Kept for 30 days, then deleted for good. Starred sessions stay until you delete them.</p>
    {#if confirmGone}
      <div class="gone" role="alertdialog" aria-label="Delete for good?">
        <p>{goneText(confirmGone.cost)}</p>
        <div class="tray-actions">
          <button aria-label="Yes, delete for good" class="k-primary gone-yes" onclick={gone}>Delete for good</button>
          <button aria-label="Cancel deleting for good" class="tray-clear" onclick={() => (confirmGone = null)}>Cancel</button>
        </div>
      </div>
    {/if}
    <ul class="session-list">
      {#each trash as s (s.id)}
        <li class="trash-row">
          <span class="session-main">
            <span class="session-title">{#if s.starred}<span class="starred-mark">★</span>{/if}{s.title}</span>
            <span class="session-line">{s.starred ? 'Starred: kept until you delete it' : `Deleted for good in ${plural(daysLeft(s.deleted_at), 'day')}`}</span>
          </span>
          <button aria-label="Restore {s.title}" class="tray-clear" onclick={() => restore([s.id])}>Restore</button>
          <button aria-label="Delete {s.title} for good" class="tray-clear danger" onclick={() => askGone([s.id])}>Delete for good</button>
        </li>
      {/each}
    </ul>
    {#if trash.length > 1}
      <button aria-label="Empty Trash" class="tray-clear danger empty-trash" onclick={() => askGone(trash.map((s) => s.id))}>Empty Trash</button>
    {/if}
  </div>
{/snippet}

{#snippet readerSessionsBlock()}
  {#if library.readerCard}
    <span class="k-label">Your sessions with {library.readerCard.name}{readerSessions.length ? ` · ${readerSessions.length}` : ''}</span>
    {#if readerSessions.length}
      <ul class="session-list reader-sessions">
        {#each readerSessions.slice(0, 6) as s (s.id)}{@render row(s)}{/each}
      </ul>
    {:else}
      <p class="sessions-empty">None yet. Play with ▸ starts one.</p>
    {/if}
  {/if}
{/snippet}

{#snippet cardMenuBlock(c: CardView)}
  <div class="card-anchor" data-menu>
    <button
      aria-label="Options for {c.name}"
      class="card-more"
      aria-haspopup="menu"
      aria-expanded={cardMenu === c.id}
      onclick={(e) => (cardMenu === c.id ? (cardMenu = null) : openCardMenu(c.id, e.currentTarget))}
      >⋯</button
    >
    {#if cardMenu === c.id}
      <div class="k-popover card-pop" class:up={cardMenuUp} role="menu">
        <button aria-label="Versions of {c.name}" role="menuitem" class="imp-item" title="Open the Reader, where the version dropdown lives" onclick={() => openVersions(c)}>Versions</button>
        <button
          aria-label="Archive {c.name}"
          role="menuitem"
          class="imp-item danger"
          title="Archive, not delete - you can restore it from the parts bin's Archived toggle"
          onclick={() => archiveCard(c)}
          >Archive</button
        >
      </div>
    {/if}
  </div>
{/snippet}

<TopBar active="play" />

<div class="home">
  <aside class="left" class:reading={!!library.readerCard}>
    {#if library.readerCard}
      <Reader
        card={library.readerCard}
        sessions={readerSessionsBlock}
        onplay={() => {
          const c = library.readerCard;
          if (c && !library.isSelected(c.id)) library.toggleSelect(c.id);
          setupOpen = true;
        }}
      />
    {:else}
      <section class="sessions" aria-label="Sessions">
        <div class="sessions-head">
          <span class="k-label">Sessions</span>
          <button aria-label="Ask Kyma" class="ask-kyma" title="Chat with Kyma, the guide built into the app" onclick={askKyma}>Ask Kyma</button>
          {#if testerOn()}
            <button aria-label="Test what's new" class="ask-kyma test-new" title="A test table: Kyma walks you through what changed while you play with Odile" onclick={testWhatsNew}
              >Test what's new{#if testsWaiting}{` · ${testsWaiting}`}{/if}</button
            >
          {/if}
          <button aria-label="New session"
            class="k-primary new-session"
            disabled={!library.selected.length}
            title={library.selected.length ? 'Set up a session with who you picked' : 'Pick characters in the roster first'}
            onclick={openSetup}>+ New session</button
          >
        </div>
        {#if trashOpen}
          {@render trashPane()}
        {:else}
        {#if library.selectedCards.length}
          <div class="tray" aria-label="Picked for the next session">
            <span class="k-label">Picked · {library.selectedCards.length}</span>
            <ul class="tray-list">
              {#each library.selectedCards as c (c.id)}
                <li>
                  <Portrait card={c} size={30} />
                  <span class="tray-name">{c.name}</span>
                  <button class="tray-x" aria-label="Remove {c.name}" onclick={() => library.toggleSelect(c.id)}>✕</button>
                </li>
              {/each}
            </ul>
            {#if holds.length}
              <div class="tray-limits" aria-label="What's on the table"><Limits {holds} compact /></div>
            {/if}
            <div class="tray-actions">
              <button aria-label="Start a session with who you picked" class="k-primary tray-start" onclick={quickStart} disabled={starting}>
                {starting ? 'Starting…' : `Start${library.selectedCards.length > 1 ? ` with ${library.selectedCards.length}` : ''}`}
              </button>
              <button aria-label="Session options" class="tray-clear" onclick={openSetup}>Options…</button>
              <button aria-label="Clear the selection" class="tray-clear" onclick={() => library.clearSelection()}>Clear</button>
            </div>
            <p class="tray-note">{quickFirst ? `Opens with ${quickFirst.name}'s greeting` : 'Opens empty'} · you play as {quickPc?.name ?? (remembered('kyma.userName').trim() || 'You')}</p>
            {#if startError}<p class="tray-note" role="alert">{startError}</p>{/if}
          </div>
        {:else if !library.isEmpty && library.loaded}
          <p class="sessions-hint">Click characters in the roster to pick who's in your next session.</p>
        {/if}
        {#if withPicked}
          <div class="filter-head">
            <span class="k-label">With {pickedNames}{withPicked.length ? ` · ${withPicked.length}` : ''}</span>
            {#if library.selected.length}
              <label class="only" title="Only sessions with exactly these characters, nobody else">
                <input aria-label="Only them" type="checkbox" bind:checked={exact} /> Only them
              </label>
            {/if}
          </div>
          {#if withPicked.length}
            <ul class="session-list">
              {#each withPicked as s (s.id)}{@render row(s)}{/each}
            </ul>
          {:else}
            <p class="sessions-empty">
              No session {exact ? 'with just' : 'with'} {pickedNames} yet.
              <button aria-label="Start one" class="start-one" onclick={quickStart} disabled={starting}>Start one</button>
            </p>
          {/if}
        {:else if sessions.length}
          <div class="view-switch" role="group" aria-label="Show sessions">
            <button aria-label="Recent sessions" class:on={view === 'recent'} aria-pressed={view === 'recent'} onclick={() => setView('recent')}>Recent</button>
            <button aria-label="Sessions by character" class:on={view === 'character'} aria-pressed={view === 'character'} onclick={() => setView('character')}>By character</button>
            <button aria-label="Sessions in my order" class:on={view === 'mine'} aria-pressed={view === 'mine'} onclick={() => setView('mine')} title="Your own order: drag a row by its grip">My order</button>
          </div>
          {#if view === 'mine'}
            <ul class="session-list">
              {#each mine as s (s.id)}{@render row(s, true)}{/each}
            </ul>
          {:else if view === 'character'}
            <div class="session-list">
              {#each groups as g (g.root)}
                <section class="group" aria-label="Sessions with {g.name}">
                  <button
                    aria-label={g.card ? `Read ${g.name}` : `Find ${g.name} in the parts bin`}
                    class="group-head"
                    class:binned={!g.card}
                    title={g.card ? `Read ${g.name}` : `${g.name} isn't in your roster - find it in the parts bin`}
                    onclick={() => (g.card ? library.openReader(g.card.id) : goto('/create?panel=parts'))}
                  >
                    {#if g.card}<Portrait card={g.card} size={24} />{:else}<span class="group-bin" aria-hidden="true">→ bin</span>{/if}
                    <span class="group-name">{g.name}</span>
                    <span class="group-count">{g.sessions.length}</span>
                  </button>
                  <ul class="group-list">
                    {#each g.sessions as s (s.id)}{@render row(s)}{/each}
                  </ul>
                </section>
              {/each}
            </div>
          {:else}
            <ul class="session-list">
              {#each sessions as s (s.id)}{@render row(s)}{/each}
            </ul>
          {/if}
        {:else if library.isEmpty}
          <p class="sessions-empty">Sessions show up here once you have someone to play with.</p>
        {:else if library.loaded}
          <p class="sessions-empty">No sessions yet.</p>
        {/if}
        {/if}
        {#if keepError}<p class="tray-note" role="alert">{keepError}</p>{/if}
        {#if trash.length && !trashOpen}
          <button aria-label="Open Trash" class="trash-foot" onclick={() => (trashOpen = true)}>Trash · {trash.length}</button>
        {/if}
        {#if undo}
          <div class="undo" role="status">
            <span>{undo.text}</span>
            <button aria-label={undo.kind === 'character' ? 'Undo archiving' : 'Undo moving to Trash'} class="undo-btn" onclick={undoLast}>Undo</button>
          </div>
        {/if}
      </section>
    {/if}
  </aside>

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="roster"
    class:dim={!!library.readerCard}
    bind:this={pane}
    ondragover={onDragOver}
    ondragleave={onDragLeave}
    ondrop={onDrop}
  >
    <div class="toolbar" class:faded={library.isEmpty} inert={library.isEmpty}>
      <label class="search">
        <span aria-hidden="true">⌕</span>
        <span class="sr-only">Search characters</span>
        <input aria-label="Search characters" type="search" placeholder="Search characters" bind:value={library.query} />
      </label>

      <div class="menu-anchor" data-menu>
        <button aria-label="Shelf"
          class="tool"
          aria-haspopup="menu"
          aria-expanded={library.shelfMenu}
          onclick={() => {
            library.shelfMenu = !library.shelfMenu;
            library.importMenu = false;
            library.tagMenu = false;
          }}
        >
          {library.currentShelf.icon} {library.currentShelf.label} <span class="caret">▾</span>
        </button>
        {#if library.shelfMenu}
          <div class="k-popover shelf-menu" role="menu">
            {#each library.shelves as s}
              <button aria-label="Shelf: {s.label}"
                role="menuitemradio"
                aria-checked={library.shelf === s.key}
                class="shelf-item"
                class:on={library.shelf === s.key}
                onclick={() => {
                  library.shelf = s.key;
                  library.shelfMenu = false;
                }}
              >
                <span class="shelf-icon">{s.icon}</span>
                <span class="shelf-label">{s.label}</span>
                <span class="count">{library.countOn(s.key)}</span>
              </button>
            {/each}
            <div class="menu-foot">
              {#if newFlagOpen}
                <form onsubmit={addFlag} class="new-flag">
                  <!-- svelte-ignore a11y_autofocus -->
                  <input bind:value={newFlagLabel} placeholder="Flag name" aria-label="New flag name" autofocus />
                </form>
              {:else}
                <button aria-label="New flag" class="new-flag-btn" onclick={() => (newFlagOpen = true)}>+ New flag</button>
              {/if}
            </div>
          </div>
        {/if}
      </div>

      <div class="menu-anchor" data-menu>
        <button aria-label="Tags"
          class="tool"
          aria-haspopup="menu"
          aria-expanded={library.tagMenu}
          onclick={() => {
            library.tagMenu = !library.tagMenu;
            library.importMenu = false;
            library.shelfMenu = false;
          }}
        >
          {library.tag ?? 'Tags'} <span class="caret">▾</span>
        </button>
        {#if library.tagMenu}
          <div class="k-popover tag-menu" role="menu">
            <button aria-label="All tags" class="shelf-item" class:on={!library.tag} onclick={() => { library.tag = null; library.tagMenu = false; }}>
              <span class="shelf-label">All tags</span>
            </button>
            {#each library.allTags as t}
              <button aria-label="Tag: {t}" class="shelf-item" class:on={library.tag === t} onclick={() => { library.tag = t; library.tagMenu = false; }}>
                <span class="shelf-label">{t}</span>
                <span class="count">{library.cards.filter((c) => c.tags.includes(t)).length}</span>
              </button>
            {/each}
          </div>
        {/if}
      </div>

      <div class="segmented" role="group" aria-label="View">
        <button aria-label="Grid view" class:on={library.view === 'grid'} aria-pressed={library.view === 'grid'} onclick={() => (library.view = 'grid')}>Grid</button>
        <button aria-label="List view" class:on={library.view === 'list'} aria-pressed={library.view === 'list'} onclick={() => (library.view = 'list')}>List</button>
      </div>

      {#if !library.isEmpty}
        <div class="menu-anchor import-anchor" data-menu>
          <button aria-label="Import"
            class="import"
            aria-haspopup="menu"
            aria-expanded={library.importMenu}
            onclick={() => {
              library.importMenu = !library.importMenu;
              library.shelfMenu = false;
              library.tagMenu = false;
            }}
          >
            Import <span class="caret-light">▾</span>
          </button>
          {#if library.importMenu}
            <div class="k-popover import-menu" role="menu">
              <button aria-label="Import files" role="menuitem" class="imp-item" onclick={chooseFiles}>Files…</button>
              <button aria-label="Import a folder" role="menuitem" class="imp-item" onclick={chooseFolder}>Folder…</button>
              <button aria-label="Import from a link" role="menuitem" class="imp-item" disabled title="Not built yet">From link…</button>
              <button aria-label="Paste JSON" role="menuitem" class="imp-item" onclick={openPaste}>Paste JSON…</button>
              <button aria-label="Import a SillyTavern chat" role="menuitem" class="imp-item" onclick={chooseChat}>SillyTavern chat…</button>
              <button aria-label="Import a lorebook" role="menuitem" class="imp-item" onclick={chooseBook}>Lorebook…</button>
              <div class="imp-foot">png · json · charx<br />or drop them on the roster</div>
            </div>
          {/if}
        </div>
      {/if}
    </div>

    {#if library.hasMet && !library.isEmpty}
      <div class="origins" role="group" aria-label="Whose roster">
        {#each [['all', 'All'], ['mine', 'Mine'], ['met', 'Met in play']] as [key, label]}
          <button
            class="origin"
            class:on={library.origin === key}
            aria-pressed={library.origin === key}
            aria-label="{label}, {library.countOrigin(key as 'all' | 'mine' | 'met')}"
            onclick={() => (library.origin = key as 'all' | 'mine' | 'met')}
          >{label} <span class="count">{library.countOrigin(key as 'all' | 'mine' | 'met')}</span></button>
        {/each}
      </div>
    {/if}

    <div class="list-region">
      {#if library.error}
        <p class="error">✕ {library.error}</p>
      {/if}
      {#if library.isEmpty}
        <div class="dropzone" class:over={library.dragOver}>
          <div class="ghosts" aria-hidden="true"><span></span><span></span><span></span></div>
          <div class="empty-title">Your roster is empty</div>
          <div class="empty-sub">Drop character cards here: PNG, JSON or CharX. A folder of them works too.</div>
          <div class="empty-buttons">
            <button aria-label="Choose files to import" class="k-primary choose" onclick={chooseFiles}>Choose files…</button>
            <button aria-label="Paste JSON to import" class="k-outline link" onclick={openPaste}>Paste JSON…</button>
          </div>
          <a aria-label="Create one from scratch" class="from-scratch" href="/create">or create one from scratch →</a>
        </div>
      {:else if library.loaded && library.visible.length === 0}
        <p class="shelf-empty">
          {library.query || library.tag ? 'Nobody matches that.' : 'Nobody on this shelf yet.'}
        </p>
      {:else if library.view === 'grid'}
        <ul class="grid">
          {#each library.visible as c (c.id)}
            <li
              class="tile-cell"
              oncontextmenu={(e) => {
                e.preventDefault();
                openCardMenu(c.id, e.currentTarget);
              }}
            >
              <button
                class="tile"
                class:picked={library.isSelected(c.id)}
                aria-pressed={library.isSelected(c.id)}
                onclick={() => library.toggleSelect(c.id)}
                ondblclick={() => library.openReader(c.id)}
                onkeydown={(e) => onTileKey(e, c.id)}
                aria-label="{c.name}{c.favorite ? ', favourite' : ''}{c.is_new ? ', new' : ''}. Click to pick, double-click to read."
              >
                <Portrait
                  card={c}
                  size={76}
                  ring={library.isSelected(c.id) || library.reader === c.id || c.is_new ? '3px solid var(--pc)' : '1px solid var(--line)'}
                />
                {#if library.isSelected(c.id)}<span class="pick-badge" aria-hidden="true">✓</span>{/if}
                <span class="tile-name">{c.name}</span>
                {#if c.favorite}<span class="star" aria-hidden="true">★</span>{/if}
                {#if c.is_new}<span class="new-tag" aria-hidden="true">NEW</span>{/if}
                {#if TILE_STATES.includes(readState(c))}<span class="tile-reading" class:busy={readState(c) !== 'failed'}>{READ_WORDS[readState(c)]}</span>{/if}
              </button>
              {@render cardMenuBlock(c)}
            </li>
          {/each}
        </ul>
      {:else}
        <ul class="rows">
          {#each library.visible as c (c.id)}
            <li
              class="roster-row"
              oncontextmenu={(e) => {
                e.preventDefault();
                openCardMenu(c.id, e.currentTarget);
              }}
            >
              <button aria-label={c.name}
                class="row"
                class:picked={library.isSelected(c.id)}
                aria-pressed={library.isSelected(c.id)}
                onclick={() => library.toggleSelect(c.id)}
                ondblclick={() => library.openReader(c.id)}
                onkeydown={(e) => onTileKey(e, c.id)}
              >
                <span class="row-check" aria-hidden="true">{library.isSelected(c.id) ? '✓' : ''}</span>
                <Portrait
                  card={c}
                  size={42}
                  ring={library.isSelected(c.id) || library.reader === c.id || c.is_new ? '2px solid var(--pc)' : '1px solid var(--line)'}
                />
                <div class="row-main">
                  <div class="row-name">
                    <b>{c.name}</b>
                    {#if c.is_new}<span class="new-tag inline">NEW</span>{/if}
                    {#if c.flags.length}
                      <span class="row-flag">⚑ {library.flags.find((f) => f.id === c.flags[0])?.label}</span>
                    {/if}
                  </div>
                  <div class="row-blurb">{blurb(c.description, c.name)}</div>
                  <div class="row-reading" class:busy={['reading', 'queued'].includes(readState(c))} title={readState(c) === 'failed' ? readingQueue.errorOf(c.id) : undefined}>{READ_WORDS[readState(c)]}</div>
                </div>
                <div class="row-tags">
                  {#each c.tags.slice(0, 3) as t}<span class="tag">{t}</span>{/each}
                </div>
                <span class="row-played">{played(c.sessions_played)}</span>
                <span class="row-star" aria-label={c.favorite ? 'favourite' : undefined}>{c.favorite ? '★' : ''}</span>
              </button>
              {@render cardMenuBlock(c)}
            </li>
          {/each}
        </ul>
      {/if}
    </div>

    {#if !library.isEmpty}
      <span class="hint">Click to pick for a session · double-click to read · drop cards here to import</span>
    {/if}
    {#if cardError}<p class="error" role="alert">✕ {cardError}</p>{/if}

    {#if library.dragOver && !library.isEmpty}
      <div class="overlay" aria-hidden="true">
        <div class="overlay-title">Drop to add to your roster</div>
        <div class="overlay-sub">{dropSub}</div>
      </div>
    {/if}

    <ImportToast />
  </div>
</div>

{#if chatPath}
  <StChatImportDialog path={chatPath} onclose={() => (chatPath = null)} />
{/if}
{#if bookPath}
  <LorebookImportDialog path={bookPath} onclose={() => (bookPath = null)} />
{/if}
{#if pasteOpen}
  <PasteJsonDialog onclose={() => (pasteOpen = false)} />
{/if}

{#if setupOpen}
  <NewSessionDialog cast={library.selectedCards} onclose={() => (setupOpen = false)} />
{/if}

<style>
  .home {
    flex: 1;
    display: flex;
    min-height: 0;
  }

  /* ── left column: Sessions / Reader ── */
  .left {
    width: 320px;
    flex: none;
    border-right: 1px solid var(--line);
    overflow: hidden;
    transition: width 450ms var(--ease-settle);
  }
  /* Reading gets two thirds of the window so card text has room. */
  .left.reading {
    width: max(540px, 66.67%);
    background: var(--panel);
  }
  @media (prefers-reduced-motion: reduce) {
    .left {
      transition: none;
    }
  }
  .sessions {
    width: 320px;
    height: 100%;
    padding: 18px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .sessions-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .ask-kyma {
    margin-left: auto;
    margin-right: 0.5rem;
    background: none;
    border: none;
    color: inherit;
    text-decoration: underline;
    text-underline-offset: 3px;
    cursor: pointer;
    font: inherit;
    font-size: 0.85em;
  }
  .test-new {
    margin-left: 0;
  }
  .new-session {
    font-size: 13px;
    padding: 6px 12px;
  }
  .new-session:disabled {
    cursor: default;
    opacity: 0.45;
  }
  .sessions-hint {
    margin: 0;
    font-size: 13.5px;
    line-height: 1.45;
    color: var(--ink2);
  }
  .tray {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    border: 1.5px solid var(--pc);
    border-radius: var(--r-card);
    background: var(--panel);
  }
  .tray-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .tray-list li {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .tray-name {
    flex: 1;
    font-weight: 700;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tray-x {
    color: var(--muted);
    font-size: 12px;
    padding: 2px 6px !important;
    border-radius: 6px;
  }
  .tray-x:hover {
    color: var(--ink);
  }
  .tray-limits {
    margin: 8px 0 4px;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
  }
  .tray-note {
    margin: 6px 0 0;
    font-size: 12px;
    color: var(--ink2);
  }
  .tray-actions {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .tray-start {
    padding: 7px 14px;
    font-size: 13.5px;
  }
  .tray-clear {
    font-size: 13px;
    color: var(--ink2);
  }
  /* ── keeping sessions: the row menu, My order, Trash, Undo ── */
  .row {
    position: relative;
    display: flex;
    align-items: center;
    border-bottom: 1px solid var(--line);
  }
  .row .session {
    border-bottom: none !important;
    min-width: 0;
  }
  .row.lifted {
    opacity: 0.5;
  }
  .row.drop-here {
    box-shadow: inset 0 2px 0 var(--pc);
  }
  .grip {
    flex: none;
    cursor: grab;
    color: var(--muted);
    padding: 0 4px !important;
    touch-action: none;
    font-size: 12px;
    letter-spacing: -2px;
  }
  .row-anchor {
    position: relative;
    flex: none;
  }
  .row-more {
    color: var(--muted);
    padding: 4px 6px !important;
    border-radius: 6px;
  }
  .row-more[aria-expanded='true'] {
    color: var(--ink);
    background: var(--panel) !important;
  }
  .row-pop {
    top: 28px;
    right: 0;
    width: 170px;
    z-index: 6;
  }
  .row-pop.up {
    top: auto;
    bottom: 28px;
  }
  /* Roster per-card menu (Versions / Archive), mirroring the session row menu. */
  .card-anchor {
    position: relative;
    flex: none;
  }
  .card-more {
    color: var(--muted);
    padding: 4px 6px !important;
    border-radius: 6px;
  }
  .card-more[aria-expanded='true'] {
    color: var(--ink);
    background: var(--panel) !important;
  }
  .card-pop {
    top: 28px;
    right: 0;
    width: 150px;
    z-index: 6;
  }
  .card-pop.up {
    top: auto;
    bottom: 28px;
  }
  .tile-cell {
    position: relative;
  }
  .tile-cell .card-anchor {
    position: absolute;
    top: 2px;
    right: 2px;
    z-index: 6;
  }
  /* Grid tiles stay clean: the ⋯ appears on hover or focus, right-click always works. */
  .tile-cell .card-more {
    opacity: 0;
    transition: opacity 0.12s;
  }
  .tile-cell:hover .card-more,
  .tile-cell:focus-within .card-more,
  .tile-cell .card-more[aria-expanded='true'] {
    opacity: 1;
  }
  .roster-row {
    display: flex;
    align-items: center;
  }
  .roster-row .row {
    flex: 1;
    min-width: 0;
    width: auto;
  }
  .row-sep {
    height: 1px;
    background: var(--line);
    margin: 3px 0;
  }
  .danger {
    color: var(--danger, #b3261e) !important;
  }
  .starred-mark {
    color: var(--pc);
    margin-right: 5px;
    font-size: 12px;
  }
  .rename {
    flex: 1;
    min-width: 0;
    margin: 8px 4px;
    font: 700 14px var(--ui, inherit);
  }
  .trash {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-height: 0;
  }
  .trash-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 4px;
    border-bottom: 1px solid var(--line);
  }
  .trash-row .session-line {
    white-space: normal;
    font-size: 12px;
  }
  .trash-row button {
    flex: none;
    font-size: 12px;
  }
  .gone-yes {
    padding: 5px 12px !important;
    font-size: 13px;
  }
  .gone {
    border: 1.5px solid var(--edge);
    border-radius: 10px;
    padding: 10px 12px;
    font-size: 13px;
  }
  .gone p {
    margin: 0 0 8px;
  }
  .empty-trash {
    align-self: flex-start;
  }
  .trash-foot {
    margin-top: auto;
    align-self: flex-start;
    font-size: 12.5px;
    color: var(--muted);
  }
  .undo {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 12px;
    border-radius: 10px;
    background: var(--ink);
    color: var(--bg, #fff);
    font-size: 13px;
  }
  .undo-btn {
    margin-left: auto;
    color: inherit !important;
    font-weight: 700;
    text-decoration: underline;
  }
  .session-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    overflow: auto;
  }
  .session {
    width: 100%;
    display: flex !important;
    align-items: center;
    gap: 10px;
    padding: 10px 4px !important;
    border-bottom: 1px solid var(--line) !important;
  }
  .session:hover .session-title {
    color: var(--pc);
  }
  .session-cast {
    display: flex;
    flex: none;
  }
  .session-cast :global(.portrait + .portrait) {
    margin-left: -10px;
  }
  .session-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .session-title {
    font-weight: 700;
    font-size: 14px;
  }
  .session-line {
    font-family: var(--prose);
    font-size: 13px;
    color: var(--ink2);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .session-when {
    flex: none;
    font: 11px var(--mono);
    color: var(--muted);
  }
  .filter-head,
  .view-switch {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .filter-head {
    justify-content: space-between;
  }
  .only {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 12.5px;
    color: var(--ink2);
    cursor: pointer;
  }
  .view-switch button {
    font-size: 12.5px;
    color: var(--muted);
    padding: 2px 0 !important;
    border-bottom: 1.5px solid transparent !important;
  }
  .view-switch button.on {
    color: var(--ink);
    border-bottom-color: var(--pc) !important;
  }
  .group + .group {
    margin-top: 12px;
  }
  .group-head {
    display: flex !important;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 4px 0 !important;
  }
  .group-head:disabled {
    cursor: default;
  }
  /* D-185: a binned root with no active descendant links to the parts bin, so
     the user can find where the character went. */
  .group-head.binned .group-name {
    color: var(--muted);
    text-decoration: underline dotted;
    text-underline-offset: 3px;
  }
  .group-bin {
    font: 600 10px var(--mono);
    letter-spacing: 0.04em;
    color: var(--kyma);
    border: 1px solid var(--kyma);
    border-radius: 999px;
    padding: 0 6px;
    white-space: nowrap;
  }
  .group-name {
    font-weight: 700;
    font-size: 13.5px;
  }
  .group-count {
    margin-left: auto;
    font: 11px var(--mono);
    color: var(--muted);
  }
  .group-list {
    list-style: none;
    margin: 0;
    padding: 0 0 0 8px;
  }
  .session-branch {
    margin-left: 6px;
    font: 11px var(--mono);
    font-weight: 400;
    color: var(--muted);
  }
  .session-version {
    margin-left: 6px;
    font: 11px var(--mono);
    font-weight: 400;
    color: var(--muted);
  }
  .start-one {
    padding: 0 !important;
    color: var(--pc);
    font-size: inherit;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .reader-sessions {
    flex: none;
    overflow: visible;
    margin-bottom: 8px;
  }
  .sessions-empty {
    margin: 0;
    font-size: 14px;
    line-height: 1.45;
    color: var(--muted);
  }

  /* ── roster pane ── */
  .roster {
    flex: 1;
    padding: 18px 22px;
    display: flex;
    flex-direction: column;
    gap: 16px;
    min-width: 0;
    min-height: 0;
    position: relative;
    transition: opacity 0.3s;
  }
  .roster.dim {
    opacity: 0.6;
  }
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
  }
  .toolbar.faded {
    opacity: 0.4;
  }
  .search {
    flex: 1 1 220px;
    min-width: 0;
    height: 38px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 12px;
    border-radius: 10px;
    background: var(--raise);
    border: 1.5px solid var(--edge);
    color: var(--muted);
    font-size: 14px;
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: 0;
    background: none;
    font: inherit;
    color: var(--ink);
  }
  .search input::placeholder {
    color: var(--muted);
  }
  .search:focus-within {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .menu-anchor {
    position: relative;
  }
  .tool {
    height: 38px;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 12px;
    border-radius: 10px;
    border: 1.5px solid var(--edge) !important;
    font-size: 13.5px;
    white-space: nowrap;
  }
  .caret {
    color: var(--muted);
  }
  .origins {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .origin {
    height: 28px;
    padding: 0 12px;
    border-radius: 14px;
    border: 1px solid var(--line);
    background: var(--raise);
    color: var(--ink2);
    font: inherit;
    font-size: 13px;
    cursor: pointer;
  }
  .origin.on {
    background: var(--pc);
    border-color: var(--pc);
    color: var(--on-pc, #fff);
  }
  .origin .count {
    opacity: 0.7;
    margin-left: 4px;
  }
  .segmented {
    display: flex;
    border: 1.5px solid var(--edge);
    border-radius: 10px;
    overflow: hidden;
    height: 38px;
  }
  .segmented button {
    display: flex;
    align-items: center;
    padding: 0 12px;
    font-size: 13px;
    font-weight: 700;
    color: var(--ink2);
  }
  .segmented button.on {
    background: var(--ink);
    color: var(--bg);
  }
  .import {
    height: 38px;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 14px;
    border-radius: 10px;
    background: var(--pc) !important;
    color: var(--bg) !important;
    font-size: 13.5px;
    font-weight: 700;
    white-space: nowrap;
  }
  .caret-light {
    opacity: 0.75;
  }
  .shelf-menu,
  .tag-menu {
    top: 44px;
    left: 0;
    width: 220px;
    z-index: 5;
  }
  .tag-menu {
    max-height: 360px;
    overflow-y: auto;
  }
  .shelf-item {
    display: flex !important;
    gap: 10px;
    align-items: center;
    padding: 6px 10px !important;
    border-radius: 6px;
    font-size: 13.5px;
  }
  .shelf-item.on {
    background: var(--panel) !important;
    font-weight: 700;
  }
  .shelf-item:hover {
    background: var(--panel) !important;
  }
  .shelf-icon {
    width: 14px;
    color: var(--muted);
  }
  .shelf-label {
    flex: 1;
  }
  .count {
    font: 11px var(--mono);
    color: var(--muted);
  }
  .menu-foot {
    border-top: 1px solid var(--line);
    margin-top: 4px;
    padding: 6px 10px 2px;
  }
  .new-flag-btn {
    color: var(--pc) !important;
    font-size: 13px;
  }
  .new-flag input {
    width: 100%;
    height: 30px;
    padding: 0 8px;
    border-radius: 6px;
    background: var(--raise);
    border: 1.5px solid var(--edge);
    font: 13px var(--ui);
    color: var(--ink);
  }
  .import-menu {
    top: 44px;
    right: 0;
    width: 240px;
    z-index: 6;
  }
  .imp-item {
    padding: 7px 10px !important;
    border-radius: 6px;
    font-size: 13.5px;
  }
  .imp-item:hover:not(:disabled) {
    background: var(--panel) !important;
  }
  .imp-item:disabled {
    color: var(--muted) !important;
    cursor: default !important;
  }
  .imp-foot {
    border-top: 1px solid var(--line);
    margin-top: 4px;
    padding: 7px 10px 3px;
    font: 11px/1.4 var(--mono);
    color: var(--muted);
  }

  .list-region {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    margin: 0 -6px;
    padding: 0 6px;
  }
  .error {
    color: var(--hostile);
    border: 1.5px dashed var(--hostile);
    border-radius: 8px;
    padding: 8px 12px;
  }
  .shelf-empty {
    color: var(--muted);
    font-size: 14px;
  }
  .grid {
    list-style: none;
    margin: 0;
    padding: 4px 0 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(104px, 1fr));
    gap: 22px 10px;
  }
  .tile {
    width: 100%;
    user-select: none;
    display: flex !important;
    flex-direction: column;
    align-items: center;
    gap: 7px;
    position: relative;
    border-radius: 10px;
  }
  .tile.picked .tile-name {
    color: var(--pc);
  }
  .pick-badge {
    position: absolute;
    top: 0;
    left: calc(50% - 44px);
    width: 22px;
    height: 22px;
    border-radius: 50%;
    background: var(--pc);
    color: var(--bg);
    font-size: 13px;
    font-weight: 700;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 2px solid var(--bg);
  }
  .tile-name {
    font-size: 14px;
    font-weight: 700;
    text-align: center;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    padding: 0 4px;
  }
  .star {
    position: absolute;
    top: 0;
    right: 16px;
    font-size: 13px;
    color: var(--ink2);
  }
  .new-tag {
    position: absolute;
    top: 60px;
    left: 50%;
    transform: translateX(-50%);
    font: 500 9.5px var(--mono);
    letter-spacing: 0.1em;
    color: var(--bg);
    background: var(--pc);
    border-radius: 999px;
    padding: 1px 6px;
  }
  .tile-reading {
    font-size: 11.5px;
    color: var(--muted);
  }
  .row-reading {
    font-size: 12px;
    color: var(--muted);
  }
  .tile-reading.busy,
  .row-reading.busy {
    color: var(--pc);
    font-style: italic;
  }
  .new-tag.inline {
    position: static;
    transform: none;
  }
  .rows {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .row {
    width: 100%;
    user-select: none;
    display: flex !important;
    align-items: center;
    gap: 14px;
    padding: 9px 4px !important;
    border-bottom: 1px solid var(--line) !important;
  }
  .row.picked {
    background: var(--panel);
  }
  .row-check {
    width: 18px;
    height: 18px;
    flex: none;
    border-radius: 5px;
    border: 1.5px solid var(--edge);
    color: var(--bg);
    font-size: 12px;
    font-weight: 700;
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .row.picked .row-check {
    background: var(--pc);
    border-color: var(--pc);
  }
  .row-main {
    flex: 1;
    min-width: 0;
  }
  .row-name {
    display: flex;
    gap: 8px;
    align-items: baseline;
    font-size: 15px;
  }
  .row-flag {
    font-size: 12px;
    color: var(--muted);
  }
  .row-blurb {
    font-family: var(--prose);
    font-size: 14px;
    color: var(--ink2);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .row-tags {
    display: flex;
    gap: 6px;
    flex: none;
  }
  .tag {
    font-size: 12px;
    border: 1px solid var(--edge);
    border-radius: 999px;
    padding: 1px 9px;
    color: var(--ink2);
    white-space: nowrap;
  }
  .row-played {
    font: 11px var(--mono);
    color: var(--muted);
    width: 76px;
    text-align: right;
    flex: none;
  }
  .row-star {
    width: 14px;
    flex: none;
    color: var(--ink2);
  }
  .hint {
    flex: none;
    font-size: 12px;
    color: var(--muted);
  }

  /* drop overlay on a full roster */
  .overlay {
    position: absolute;
    inset: 10px;
    border: 2.5px dashed var(--pc);
    border-radius: 14px;
    background: color-mix(in oklch, var(--bg) 82%, transparent);
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    z-index: 8;
    pointer-events: none;
    animation: fade-in var(--dur-quick) ease-out;
  }
  @media (prefers-reduced-motion: reduce) {
    .overlay {
      animation: none;
    }
  }
  @keyframes fade-in {
    from {
      opacity: 0;
    }
  }
  .overlay-title {
    font-family: var(--prose);
    font-size: 30px;
  }
  .overlay-sub {
    font-size: 14px;
    color: var(--ink2);
  }

  /* empty library drop zone */
  .dropzone {
    height: 100%;
    min-height: 320px;
    border: 2px dashed var(--edge);
    border-radius: 14px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 14px;
    text-align: center;
    padding: 24px;
    transition:
      background 0.2s,
      border-color 0.2s;
  }
  .dropzone.over {
    border-color: var(--pc);
    background: var(--panel);
  }
  .ghosts {
    display: flex;
  }
  .ghosts span {
    width: 54px;
    height: 54px;
    border-radius: 50%;
    border: 1.5px dashed var(--edge);
    background: var(--panel);
  }
  .ghosts span + span {
    margin-left: -14px;
  }
  .empty-title {
    font-family: var(--prose);
    font-size: 30px;
    line-height: 1.1;
  }
  .empty-sub {
    font-size: 14.5px;
    line-height: 1.5;
    color: var(--ink2);
    max-width: 340px;
    text-wrap: pretty;
  }
  .empty-buttons {
    display: flex;
    gap: 10px;
  }
  .choose {
    font-size: 13.5px;
    padding: 8px 16px;
  }
  .link {
    font-size: 13.5px;
    padding: 7px 15px;
  }
  .from-scratch {
    font-size: 13px;
    text-decoration: none;
  }
</style>
