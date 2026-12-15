<script lang="ts">
  // The wrap card (handoff §5): Kyma's line at the top of the stage panel when
  // a session ends. It reads the canon itself, so the line stays true as the
  // player settles facts in the Canon tab (`rev` says when to read again).
  import { canonGet } from '$lib/kyma/chat';
  import { topSubject, waitingOf, wrapLine } from '$lib/kyma/stage';
  import { goto } from '$app/navigation';
  import { boundWorld, sendCanon, worldFromStory, type Bound } from '$lib/kyma/worlds/api';

  interface Props {
    sessionId: string;
    /** The chapter's number within the session (a sit-down, D-257). */
    n: number;
    sandbox: boolean;
    /** Bumped when the canon changes, so the line is read again. */
    rev: number;
    onreview: () => void;
    onreopen: () => void;
  }

  let { sessionId, n, sandbox, rev, onreview, onreopen }: Props = $props();

  let line = $state('');
  let loadSeq = 0;
  /** The world this story is played in (W5), if any. */
  let world = $state<Bound | null>(null);
  let worldNote = $state('');
  $effect(() => {
    const sid = sessionId;
    boundWorld(sid)
      .then((b) => (world = b))
      .catch(() => {});
  });

  // What the story established goes to its world only when you send it (D-084).
  async function send() {
    try {
      const n = await sendCanon(sessionId);
      worldNote = n ? `${n} ${n === 1 ? 'fact waits' : 'facts wait'} in ${world?.name || 'the world'} for you to accept.` : 'Nothing new to send: everything accepted is already there.';
    } catch (e) {
      worldNote = String(e);
    }
  }
  /** Continue the story as a world: its canon waits there for a center. */
  async function continueAsWorld() {
    try {
      const v = await worldFromStory(sessionId);
      await goto(`/create/world?id=${encodeURIComponent(v.world.id)}`);
    } catch (e) {
      worldNote = String(e);
    }
  }

  // Count the canon for the line: accepted facts, the subject most of them are about, and what waits.
  $effect(() => {
    const sid = sessionId;
    void rev;
    if (sandbox) return;
    const mine = ++loadSeq;
    canonGet(sid)
      .then((v) => {
        if (mine !== loadSeq) return;
        const accepted = v.facts.filter((f) => f.state === 'accepted');
        line = wrapLine(accepted.length, waitingOf(v), topSubject(accepted.map((f) => f.subject)));
      })
      .catch(() => {});
  });
</script>

<section class="wrap" aria-label="End of chapter {n}">
  <div class="head">
    <span class="diamond" aria-hidden="true"></span>
    <span class="label">KYMA · END OF CHAPTER {n}</span>
  </div>

  <p class="line">
    {sandbox ? 'Sandbox, so nothing was recorded. Your keepers are in the Journal.' : line}
  </p>

  <div class="acts">
    {#if !sandbox}
      <button aria-label="Review canon" type="button" class="act" onclick={onreview}>Review canon</button>
      {#if world}
        <button aria-label="Send canon to {world.name || 'the world'}" type="button" class="act" title="Accepted facts wait in the world as entries; you accept them there" onclick={send}>Send canon to {world.name || 'the world'}</button>
      {:else}
        <button aria-label="Continue as a world" type="button" class="act" title="A new world from this story: its accepted canon waits there, and Kyma proposes a center" onclick={continueAsWorld}>Continue as a world</button>
      {/if}
    {/if}
  </div>
  {#if worldNote}<p class="line">{worldNote}</p>{/if}

  <button aria-label="Reopen chapter {n}" type="button" class="reopen" onclick={onreopen}>Reopen chapter {n}</button>
</section>

<style>
  .wrap {
    display: flex;
    flex-direction: column;
    gap: 9px;
    margin: 12px 12px 0;
    padding: 12px 14px;
    border: 1.5px solid var(--kyma);
    border-radius: 12px;
    background: color-mix(in srgb, var(--kyma) 7%, var(--raise));
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .diamond {
    width: 9px;
    height: 9px;
    flex: none;
    border: 1.5px solid var(--kyma);
    transform: rotate(45deg);
  }
  .label {
    font: 500 10px var(--mono);
    letter-spacing: 0.14em;
    color: var(--kyma);
  }
  .line {
    margin: 0;
    font-size: 14.5px;
    line-height: 1.5;
    color: var(--ink);
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .acts:empty {
    display: none;
  }
  .act {
    font-size: 12.5px;
    font-weight: 700;
    color: var(--ink2);
    border: 1.5px solid var(--edge);
    border-radius: 8px;
    padding: 4px 12px;
    background: transparent;
  }
  .reopen {
    align-self: flex-start;
    font-size: 12px;
    color: var(--muted);
    background: transparent;
    border: 0;
    padding: 0;
    cursor: pointer;
  }
</style>
