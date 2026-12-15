// Chat sessions and model lanes: typed wrappers over the Rust `chat_*` and
// `llm_*` commands. Shapes mirror src-tauri/src/chat.rs and llm/mod.rs.
// Sessions need the app (there is no in-browser stand-in for a model).

import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

export interface CastMember {
  id: string;
  name: string;
  has_portrait: boolean;
}

export interface ChatMessage {
  id: string;
  seq: number;
  /** guide and aside: Kyma's lines at a test table and yours to Kyma, outside the story. */
  kind: 'npc' | 'pc' | 'scene' | 'check' | 'combat' | 'guide' | 'aside';
  character_id: string | null;
  content: string;
  created_at: string;
  /** Engine event-log position after this turn; null until the engine exists. */
  event_seq: number | null;
  /** Changed by Edit; the old text is kept as history. */
  edited: boolean;
  /** For a scene's narration: the beat it tells (S5). */
  beat: string | null;
  /** A designer's test-fired beat, tagged ◇ TEST in the log. */
  test: boolean;
  /** A player line's kept reading into beats (`Reading` as JSON), when more than its markup. */
  turn?: string | null;
}

/** One beat of a player's turn (src-tauri `turn.rs`). */
export interface Beat {
  kind: 'say' | 'do' | 'think' | 'ooc' | 'prose';
  text: string;
}

/** A line's kept reading, or null when it is read from its markup alone. */
export function readingOf(m: ChatMessage): { source: 'model' | 'player'; beats: Beat[] } | null {
  if (!m.turn) return null;
  try {
    return JSON.parse(m.turn);
  } catch {
    return null;
  }
}

export interface SessionView {
  id: string;
  title: string;
  user_name: string;
  cast: CastMember[];
  messages: ChatMessage[];
  created_at: string;
  updated_at: string;
  /** The scene this session plays, if it started from one. */
  scene_id: string | null;
  /** The roster character you're playing as, if you picked one. */
  pc: CastMember | null;
  /** The voice of each character line, by message id. */
  voices: Record<string, Voice>;
  /** Bug notes drafted or filed in this session (the test table, ⚑ Report). */
  notes: TestNote[];
  /** You starred it (D-251). */
  starred: boolean;
  /** Where it was branched from, if it was (D-250). */
  branched_from: BranchedFrom | null;
}

/** A branch's marker: the session and the line it started from. */
export interface BranchedFrom {
  id: string;
  title: string;
  /** The line it branched at, counted from 1. */
  line: number;
  /** False once that session was deleted for good. */
  exists: boolean;
}

/** A bug note (src-tauri `guide_tests.rs`). Kyma drafts one; you file it. */
export interface TestNote {
  id: string;
  session_id: string;
  /** The line it is about. */
  message_id: string | null;
  /** The guide line that drafted it. */
  guide_message_id: string | null;
  status: 'draft' | 'filed' | 'discarded';
  title: string;
  tried: string;
  expected: string;
  happened: string;
  trace: string;
  build: string;
  /** Where the filed Markdown file is. */
  path: string | null;
  created_at: string;
}

/** Which model voiced a reply (D-126). */
export interface Voice {
  /** The model the server named, or the one Kyma asked for. */
  model: string | null;
  /** response | seat | setup | env | resolved */
  source: string;
  /** The model Kyma asked for, when the server named a different one. */
  asked_for: string | null;
  setup_name: string | null;
  seat_port: number | null;
  ms: number | null;
}

/** A character in a session, placed in its lineage (D-185). */
export interface SessionCharacter {
  /** The version that played. */
  id: string;
  name: string;
  /** The character across its versions: its first version's id. */
  root: string;
  /** Its version in the roster now, if it has one. */
  current: string | null;
  /** Which version played: 1 for the first. */
  version: number;
  /** You played it; otherwise it was in the cast. */
  played: boolean;
}

export interface SessionSummary {
  id: string;
  title: string;
  cast: CastMember[];
  /** Everyone in it, cast and your character, by lineage. */
  characters: SessionCharacter[];
  last_line: string;
  last_kind: 'npc' | 'pc' | null;
  message_count: number;
  updated_at: string;
  /** You like it and keep it: bulk delete and the auto-empty skip it (D-251). */
  starred: boolean;
  /** Its place in My order once dragged; null sits above the placed ones (D-255). */
  position: number | null;
  /** When it went to Trash, for one in Trash (D-249). */
  deleted_at: string | null;
  /** The session it was branched from (D-250); the title stays if that one goes. */
  parent_id: string | null;
  parent_title: string | null;
  /** How many branches were made from it and aren't in Trash. */
  branches: number;
  /** The bundle it runs, and its branch (slice 2); null when it runs none. */
  bundle: SessionBundle | null;
}

export interface SessionBundle {
  copy: string;
  name: string;
  version: string;
  /** "Grounded duel 1" when this bundle was branched from another. */
  branch_of: string | null;
  /** Edited since it was applied. */
  changed: boolean;
  /** `session`, or `world` when the world runs it. */
  via: 'session' | 'world';
}

export interface Trashed {
  moved: number;
  kept_starred: number;
}

/** What deleting for good takes: lines and session canon go; what was sent to a world stays there. */
export interface DeleteCost {
  sessions: number;
  lines: number;
  canon: number;
  sent_to_world: number;
}

export interface Opener {
  character_id: string;
  /** 0 = first_mes, 1.. = alternate greetings */
  index: number;
}

export interface LaneStatus {
  lane: 'chat' | 'utility';
  configured: boolean;
  kind: 'openai' | 'anthropic' | null;
  base_url: string | null;
  model: string | null;
  has_key: boolean;
  max_tokens: number | null;
  setup_hint: string;
  /** Where the lane runs: a saved setup, or .env. */
  source: 'env' | 'setup';
  setup_id: string | null;
  setup_name: string | null;
}

/** A saved model setup, as the UI reads it. There is no key field: the key
 *  stays in the OS credential store, and only its last four characters show.
 *  The same holds for secret header values: a secret header's `value` here is
 *  its hint ("••••" + last four), never the value itself. */
export interface ModelSetup {
  id: string;
  name: string;
  wire: 'openai' | 'anthropic';
  base_url: string;
  model: string;
  /** Reply budget; null keeps the lane's own. */
  max_tokens: number | null;
  /** The served model's context window this setup names (G2); null says
   *  nothing, and the prompt budget then assumes its default and labels it
   *  assumed. Mirrors src-tauri `ModelSetup.context_window`. */
  context_window: number | null;
  created_at: string;
  updated_at: string;
  hidden_at: string | null;
  /** "••••" plus the last four key characters, or null when no key is saved. */
  key_hint: string | null;
  /** How the OpenAI wire sends the key (provider-lanes d1). */
  auth: 'bearer' | 'raw';
  /** Extra headers for the OpenAI wire, in order. */
  headers: SetupHeader[];
}

/** One ordered header (provider-lanes d1 §2.1). For saved setups a secret
 *  header's value lives in the credential store; reads carry its hint. */
export interface SetupHeader {
  name: string;
  value: string;
  secret: boolean;
}

/** What the form sends. `api_key` is write-only: blank on update keeps the saved key.
 *  A secret header's `value` is write-only the same way: blank on update keeps
 *  the stored value. */
export interface SetupInput {
  name: string;
  wire: 'openai' | 'anthropic';
  base_url: string;
  model: string;
  max_tokens: number | null;
  /** The context window the form writes (G2). Absent or null says nothing,
   *  exactly as an empty env field does; the backend defaults it, so an old
   *  payload stays compatible. Mirrors src-tauri `SetupInput.context_window`. */
  context_window?: number | null;
  api_key: string | null;
  /** Absent means bearer (§6.2: old payloads stay compatible). */
  auth?: 'bearer' | 'raw';
  headers?: SetupHeader[];
}

/** One header a preset expects the user to fill (UI hints, provider-lanes
 *  d1 §5.1 - their values are user-entered and never auto-sent). */
export interface RequiredHeader {
  name: string;
  note?: string;
  secret?: boolean;
}

export interface ProviderPreset {
  id: string;
  label: string;
  kind: 'openai' | 'anthropic';
  base_url: string;
  needs_key: boolean;
  /** Absent means bearer. `raw`: Authorization sends the key verbatim. */
  auth?: 'bearer' | 'raw';
  required_headers?: RequiredHeader[];
}

/** Which .env files Kyma read at start (Settings shows where it looked). */
export interface EnvFiles {
  cwd: string | null;
  app_dir: string;
  app_dir_found: boolean;
}

export interface LlmStatus {
  chat: LaneStatus;
  utility: LaneStatus;
  catalog: ProviderPreset[];
  env_files: EnvFiles;
}

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri()
    ? invoke<T>(cmd, args)
    : Promise.reject(new Error('Sessions run in the Kyma app, not a plain browser tab.'));

export const listSessions = () => call<SessionSummary[]>('chat_list');
/** Sessions with all these characters, across their versions; `exact`: and nobody else (D-185). */
export const listSessionsWith = (ids: string[], exact: boolean) => call<SessionSummary[]>('chat_list_with', { ids, exact });
export const getSession = (id: string) => call<SessionView>('chat_get', { id });
export const createSession = (characterIds: string[], opener: Opener | null, userName: string, playerId: string | null = null) =>
  call<SessionView>('chat_create', { characterIds, opener, userName, playerId });
/** Play as one of your own characters from here on (null: just a name). */
export const setPlayer = (sessionId: string, characterId: string | null) => call<SessionView>('chat_set_player', { sessionId, characterId });
/** Move a cast member onto another version of the same character (F3); history carries, earlier lines keep their attribution. */
export const switchMemberVersion = (sessionId: string, from: string, to: string) =>
  call<SessionView>('chat_switch_member_version', { sessionId, from, to });
/** Move the player's character onto another version (F3); narrower than setPlayer - it does not rename the player. */
export const switchPlayerVersion = (sessionId: string, to: string) =>
  call<SessionView>('chat_switch_player_version', { sessionId, to });
/** The built-in guide's character id; adds it to the roster the first time. */
export const assistantEnsure = () => call<string>('assistant_ensure');
export const deleteSession = (id: string) => call<void>('chat_delete', { id });
/** Move sessions to Trash (D-249); starred ones stay unless `includeStarred` (D-251). */
export const trashSessions = (ids: string[], includeStarred: boolean) => call<Trashed>('chat_trash', { ids, includeStarred });
export const restoreSessions = (ids: string[]) => call<number>('chat_restore', { ids });
export const listTrash = () => call<SessionSummary[]>('chat_trash_list');
export const deleteCost = (ids: string[]) => call<DeleteCost>('chat_delete_cost', { ids });
/** Delete for good; only sessions already in Trash go. */
export const deleteForGood = (ids: string[]) => call<number>('chat_delete_for_good', { ids });
export const starSessions = (ids: string[], on: boolean) => call<void>('chat_star', { ids, on });
/** My order (D-255): ids as dragged, first at the top. */
export const orderSessions = (ids: string[]) => call<void>('chat_order', { ids });
/** Branch (D-250): a new session copied up to `at` (the last line when null), opened next. */
export const branchSession = (id: string, at: string | null) => call<SessionView>('chat_branch', { id, at });
export const renameSession = (id: string, title: string) => call<void>('chat_rename', { id, title });
/** A new test table: Odile to play with, Kyma outside the story. */
export const guideTestTable = (userName: string) => call<SessionView>('guide_test_table', { userName });
/** One engine check of a test table's record (src-tauri `verdicts.rs`). */
export interface CheckOutcome {
  id: string;
  pass: boolean;
  skipped?: boolean;
  /** engine (read from the record) or judge (a question for the guide and you). */
  by: 'engine' | 'judge';
  detail: string;
  void?: string;
}
export interface TestVerdict {
  test_id: string;
  checks: CheckOutcome[];
}
/** The engine's checks of a test table, for each test that carries checks. */
export const guideTestVerdicts = (sessionId: string) => call<TestVerdict[]>('guide_test_verdicts', { sessionId });
/** Tests in the guide's list with no result yet. */
export const guideTestsWaiting = () => call<number>('guide_tests_waiting');
/** Where bug notes go when Settings › Tester tools names no folder. */
export const guideNotesDefaultDir = () => call<string>('guide_notes_default_dir');
export const guideNoteFile = (id: string, edits: Pick<TestNote, 'title' | 'tried' | 'expected' | 'happened'> | null, dir: string | null) =>
  call<SessionView>('guide_note_file', { id, edits, dir });
export const guideNoteDiscard = (id: string) => call<SessionView>('guide_note_discard', { id });
/** ⚑ Report: file a note about a line at once, with what the engine did. */
export const guideReport = (sessionId: string, messageId: string, text: string, opts: unknown, dir: string | null) =>
  call<SessionView>('guide_report', { sessionId, messageId, text, opts, dir });
/** Per-turn choices from the session screen. */
export interface TurnOptions {
  /** A model picked in chat; null keeps the lane's model. */
  model: string | null;
  length: 'brief' | 'measured' | 'long';
  /** Reply budget override; null keeps the lane's. */
  max_tokens: number | null;
  /** Who answers when nobody is picked or named (Settings › Group sessions). */
  who: 'room' | 'last';
  /** Settings › Rolls: characters may ask Kyma for a roll. */
  rolls: boolean;
  /** Settings › Canon, how tightly this session's canon is held. */
  canon: 'hybrid' | 'strict' | 'off';
  /** Settings › Your turns: how the characters hear your thoughts. */
  thoughts: 'subtext' | 'hidden';
  /** Settings › Your turns: unmarked writing is read into beats by the utility model. */
  read_turns: boolean;
  /** Settings › Context: what the characters see and when lines are summarized. null keeps the default. */
  context: {
    history_entries: number | null;
    char_budget: number | null;
    compaction: boolean;
    min_lines: number | null;
    max_lines: number | null;
    summary_chars: number | null;
  };
  /** Settings › Advanced › Speed: how the turn spends the player's wait. */
  speed: {
    /** after: a reply is read for claims once it is shown; inline: before the turn ends. */
    reply_reading: 'after' | 'inline';
    overlap: boolean;
    lean: boolean;
    lore_chars: number | null;
  };
}

export type Difficulty = 'easy' | 'moderate' | 'hard';

/** A roll Kyma made: a `check` line's content (src-tauri/src/checks.rs). */
export interface Check {
  /** null: the player rolled. */
  actor_id: string | null;
  actor: string;
  action: string;
  difficulty: Difficulty;
  dc: number;
  die: number;
  modifier: number;
  total: number;
  outcome: 'critical' | 'success' | 'cost' | 'failure' | 'fumble';
  /** A contest: who resisted (their roll is `dc`). */
  against?: { actor_id: string | null; actor: string } | null;
}

export function checkOf(m: ChatMessage): Check | null {
  if (m.kind !== 'check') return null;
  try {
    return JSON.parse(m.content) as Check;
  } catch {
    return null;
  }
}

/** Who would answer a line, without sending it. */
export interface NextSpeaker {
  id: string;
  name: string;
  how: 'target' | 'only' | 'named' | 'stirred' | 'last' | 'first';
}

/** A turn's result. `cut_off`: the newest reply hit the token limit. */
export interface Turn {
  session: SessionView;
  cut_off: boolean;
}

/** `attempt`: the dice were on, so the line is an attempt Kyma rolls first. */
export const send = (
  sessionId: string,
  text: string,
  speaker: string | null,
  opts: TurnOptions,
  attempt: { difficulty: Difficulty } | null = null
) => call<Turn>('chat_send', { sessionId, text, speaker, opts, attempt });
export const nextSpeaker = (sessionId: string, text: string, speaker: string | null, who: TurnOptions['who']) =>
  call<NextSpeaker>('chat_next_speaker', { sessionId, text, speaker, who });
export const retry = (sessionId: string, opts: TurnOptions) => call<Turn>('chat_retry', { sessionId, opts });
export const continueReply = (sessionId: string, opts: TurnOptions) =>
  call<Turn>('chat_continue', { sessionId, opts });
/** Hide every line after `messageId` (kept, not deleted). */
export const rewind = (sessionId: string, messageId: string) =>
  call<SessionView>('chat_rewind', { sessionId, messageId });
/** Replace a line's text; the old text stays as history. */
export const editMessage = (sessionId: string, messageId: string, content: string) =>
  call<SessionView>('chat_edit', { sessionId, messageId, content });
/** How a line of yours is read now: its kept reading, else its markup. */
export const turnBeats = (sessionId: string, messageId: string) => call<Beat[]>('chat_turn_beats', { sessionId, messageId });
/** Your fix to how a line was read: same words, other kinds (D-121). */
export const setTurn = (sessionId: string, messageId: string, beats: Beat[]) =>
  call<SessionView>('chat_set_turn', { sessionId, messageId, beats });
export const llmStatus = () => call<LlmStatus>('llm_status');
export const llmCheck = (lane: 'chat' | 'utility') => call<string[]>('llm_check', { lane });

/** Saved model setups (visible ones only). */
export const setupList = () => call<ModelSetup[]>('setup_list');
export const setupCreate = (input: SetupInput) => call<ModelSetup>('setup_create', { input });
export const setupUpdate = (id: string, input: SetupInput) =>
  call<ModelSetup>('setup_update', { id, input });
/** Hide a setup. Nothing is deleted; a lane bound to it falls back to .env. */
export const setupHide = (id: string) => call<void>('setup_hide', { id });
/** Remove the setup's saved key. The setup itself stays. */
export const setupClearKey = (id: string) => call<void>('setup_clear_key', { id });
/** Bind a lane to a saved setup, or pass null for From .env. */
export const laneBind = (lane: 'chat' | 'utility', setupId: string | null) =>
  call<void>('lane_bind', { lane, setupId });
/** Test a setup's connection without binding it. Resolves to the models served. */
export const setupTest = (id: string) => call<string[]>('setup_test', { id });
/** Test the form's contents without saving. A blank key takes the saved key for `id`, the setup being edited. */
export const setupTry = (input: SetupInput, id?: string | null) =>
  call<string[]>('setup_try', { input, id: id ?? null });

/** A fact the story has established (src-tauri/src/canon.rs). */
export interface CanonFact {
  id: string;
  subject: string;
  kind: 'person' | 'place' | 'thing' | 'event' | 'rule';
  text: string;
  state: 'suggested' | 'accepted' | 'denied' | 'shelved';
  scope: string;
  established_by: 'card' | 'pc' | 'npc' | 'gm';
  source_message_id: string | null;
  /** Position of the source line in the visible log (1-based). */
  source_turn: number | null;
  /** Who spoke the source line. */
  source_name: string | null;
  conflicts_with: string | null;
  created_at: string;
  /** Set backstage and not in play yet (`canon_fact.unsaid`). */
  unsaid: boolean;
  /** Character ids who know it (`canon_fact.knows`); 'pc' is the player. */
  knows: string[];
}

/** A session's canon as the Recorder reads it. `contradictions` pairs are
 *  [newer fact id, older fact id]. */
export interface CanonView {
  facts: CanonFact[];
  /** Facts waiting for the player (suggested). */
  waiting: number;
  contradictions: [string, string][];
  last_seq: number;
}

/** Settings › Canon: how tightly a session's canon is held. */
export type CanonControl = 'hybrid' | 'strict' | 'off';

export const canonGet = (sessionId: string) => call<CanonView>('canon_get', { sessionId });
export const canonSetState = (sessionId: string, id: string, state: CanonFact['state']) =>
  call<CanonView>('canon_set_state', { sessionId, id, state });
export const canonEdit = (sessionId: string, id: string, subject: string, kind: CanonFact['kind'], text: string) =>
  call<CanonView>('canon_edit', { sessionId, id, subject, kind, text });
/** Write a fact down. With `messageId` it is "write that down" from a line; null: the player writes it as author. */
export const canonAdd = (sessionId: string, subject: string, kind: CanonFact['kind'], text: string, messageId: string | null) =>
  call<CanonView>('canon_add', { sessionId, subject, kind, text, messageId });
/** Remove a fact. Only works for facts with no source line. */
export const canonRemove = (sessionId: string, id: string) => call<CanonView>('canon_remove', { sessionId, id });
/** Settle a contradiction: the older fact was wrong, something changed, or keep the older one. */
export const canonResolve = (sessionId: string, id: string, how: 'wrong' | 'changed' | 'keep') =>
  call<CanonView>('canon_resolve', { sessionId, id, how });
/** Run a recording pass now over the lines not yet recorded. */
export const canonRecordNow = (sessionId: string, control: CanonControl) =>
  call<CanonView>('canon_record_now', { sessionId, control });

/** The engine changed a session's canon, or a recording pass failed (`error`). */
export const onCanonChanged = (fn: (sessionId: string, error: string | null) => void): Promise<() => void> =>
  isTauri()
    ? listen<{ session_id: string; error: string | null }>('canon-changed', (e) => fn(e.payload.session_id, e.payload.error))
    : Promise.resolve(() => {});

/** Errors from invoke arrive as plain strings. */
export const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/**
 * Lines as the engine and the model store them, while a turn is still
 * running: your line, a roll Kyma made, a reply. Lets the screen show the
 * engine's dice the moment they land instead of with the model's reply.
 */
export const onChatLine = (fn: (sessionId: string, m: ChatMessage) => void): Promise<() => void> =>
  isTauri()
    ? listen<{ session_id: string; message: ChatMessage }>('chat-line', (e) => fn(e.payload.session_id, e.payload.message))
    : Promise.resolve(() => {});

/** What the next reply's prompt holds (src-tauri commands/chat.rs `ContextView`), in characters. */
export interface ContextView {
  frame: number;
  voice: number;
  state: number;
  lore: number;
  history: number;
  /** The soft line: characters the prompt may use. */
  budget: number;
  /** The model's own window in tokens, when set in .env. */
  window_tokens: number | null;
  /** The first line the characters can see; null when they see every line. */
  first_in_view: string | null;
  lines_in_view: number;
  lines: number;
  /** Out-of-view lines a summary covers. */
  summarized: number;
  /** Out-of-view lines no summary covers yet. */
  waiting: number;
  /** Lines that wait out of view before a summary is written. */
  summarize_after: number;
  /** Summaries are on (Settings › Context). */
  compaction: boolean;
  /** Canon and summaries are running in the background for this session. */
  summarizing: boolean;
  /** Why the last summary failed, until one works. */
  summary_error: string | null;
}

export const contextGet = (sessionId: string, opts: TurnOptions) =>
  call<ContextView>('chat_context', { sessionId, opts });

/** A reply's put-off reading ended (Speed › reply reading): bodies and trackers may have moved. */
export const onReadingDone = (fn: (sessionId: string) => void): Promise<() => void> =>
  isTauri()
    ? listen<{ session_id: string }>('reading-done', (e) => fn(e.payload.session_id))
    : Promise.resolve(() => {});

/** A summary of out-of-view lines landed: the meter and divider read again. */
export const onContextChanged = (fn: (sessionId: string) => void): Promise<() => void> =>
  isTauri()
    ? listen<{ session_id: string }>('context-changed', (e) => fn(e.payload.session_id))
    : Promise.resolve(() => {});
