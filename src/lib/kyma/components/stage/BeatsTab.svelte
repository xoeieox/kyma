<script lang="ts">
  // The Beats tab (designer view only): each beat of the scene, fired by hand
  // as a test. A test plays in the log as ◇ TEST; Rewind takes it back out.
  import { message, rewind, type SessionView } from '$lib/kyma/chat';
  import { sceneBeats, sceneBeatFire, type BeatNow } from '$lib/kyma/stage';

  interface Props {
    session: SessionView;
    /** The session as the engine now holds it (a fire or rewind replies with it). */
    onsession: (v: SessionView) => void;
  }

  let { session, onsession }: Props = $props();

  let beats = $state<BeatNow[]>([]);
  let busy = $state('');
  let error = $state('');
  let loadSeq = 0;

  // Read the beats again whenever the session changes (a fire, a rewind, a new line).
  $effect(() => {
    const sid = session.id;
    void session;
    const mine = ++loadSeq;
    sceneBeats(sid)
      .then((list) => {
        if (mine === loadSeq) beats = list;
      })
      .catch((e) => {
        if (mine === loadSeq) error = message(e);
      });
  });

  const STATE_WORD: Record<BeatNow['state'], string> = {
    waiting: 'WAITING',
    fired: 'FIRED',
    'test-fired': 'FIRED · TEST'
  };

  /** The line before a test-fired beat's line: where Rewind takes the log back to. */
  function lineBefore(b: BeatNow): string | null {
    if (!b.message_id) return null;
    const i = session.messages.findIndex((m) => m.id === b.message_id);
    return i > 0 ? session.messages[i - 1].id : null;
  }

  async function fire(b: BeatNow) {
    busy = b.key;
    error = '';
    try {
      onsession(await sceneBeatFire(session.id, b.key, true));
    } catch (e) {
      error = message(e);
    } finally {
      busy = '';
    }
  }

  async function undo(b: BeatNow) {
    const before = lineBefore(b);
    if (!before) return;
    busy = b.key;
    error = '';
    try {
      onsession(await rewind(session.id, before));
    } catch (e) {
      error = message(e);
    } finally {
      busy = '';
    }
  }
</script>

<div class="beats">
  <p class="note">Testing your scene. Fired beats play in the log as ◇ TEST.</p>

  <div class="head">
    <span class="k-label">Beats</span>
    <span class="tag">Designer</span>
  </div>

  {#if error}<p class="err" role="alert">{error}</p>{/if}

  {#each beats as b (b.key)}
    <div class="beat" class:done={b.state !== 'waiting'}>
      <b>{b.name}</b>
      <span class="cue">cue · {b.cue}</span>
      <div class="row">
        <span class="state">{STATE_WORD[b.state]}</span>
        <span class="spacer"></span>
        {#if b.state === 'waiting'}
          <button aria-label="Fire {b.name} now" type="button" class="fire" disabled={busy === b.key} onclick={() => fire(b)}>Fire now</button>
        {:else if b.state === 'test-fired'}
          <button aria-label="Rewind {b.name}" type="button" class="undo" disabled={busy === b.key || !lineBefore(b)} onclick={() => undo(b)}>Rewind</button>
        {/if}
      </div>
    </div>
  {:else}
    <p class="soft">This scene has no beats.</p>
  {/each}
</div>

<style>
  .beats {
    display: flex;
    flex-direction: column;
    gap: 10px;
    font-size: 13.5px;
    line-height: 1.45;
  }
  .beats p {
    margin: 0;
  }
  .note,
  .cue,
  .soft {
    font-size: 12.5px;
    color: var(--muted);
  }
  .head {
    display: flex;
    align-items: baseline;
  }
  .head .k-label {
    flex: 1;
    color: var(--ink);
  }
  .tag {
    font: 500 10px var(--mono);
    letter-spacing: 0.14em;
    color: var(--kyma);
  }
  .err {
    color: var(--ink);
    border-left: 2px solid var(--edge);
    padding-left: 8px;
  }
  .beat {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 10px 12px;
    background: var(--raise);
    border: 1.5px solid var(--edge);
    border-radius: var(--r-card);
  }
  .beat.done {
    opacity: 0.7;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-top: 5px;
  }
  .state {
    font: 500 10px var(--mono);
    letter-spacing: 0.08em;
    color: var(--ink2);
    border: 1px solid var(--line);
    border-radius: var(--r-chip);
    padding: 1px 8px;
  }
  .spacer {
    flex: 1;
  }
  .fire,
  .undo {
    font-size: 12px;
    font-weight: 700;
    padding: 2px 11px;
    border-radius: 7px;
    border: 1.5px solid var(--kyma);
    cursor: pointer;
  }
  .fire {
    background: var(--kyma);
    color: var(--bg);
  }
  .undo {
    background: transparent;
    border-color: var(--edge);
    color: var(--ink2);
  }
  .fire:disabled,
  .undo:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
