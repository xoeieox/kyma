<script lang="ts">
  // The stage's right panel (handoff §1): the wrap card, then Scene · Canon ·
  // Beats. Canon is the Recorder, kept mounted so its count is known even
  // while another tab shows.
  import type { SessionView } from '$lib/kyma/chat';
  import type { SceneNow } from '$lib/kyma/scenes/api';
  import Recorder from '$lib/kyma/components/Recorder.svelte';
  import SceneTab from './SceneTab.svelte';
  import BeatsTab from './BeatsTab.svelte';
  import WrapCard from './WrapCard.svelte';
  import BodiesTab from './BodiesTab.svelte';
  import TrackersTab from './TrackersTab.svelte';
  import PowersTab from './PowersTab.svelte';
  import TrackerStrip from './TrackerStrip.svelte';

  interface Props {
    session: SessionView;
    sceneNow: SceneNow | null;
    /** The scenario text of the character cards, for a session with no scene. */
    scenario: string;
    tab: 'scene' | 'canon' | 'beats' | 'bodies' | 'trackers' | 'powers';
    /** Beats is only offered in the designer view. */
    designer: boolean;
    recording: 'ask' | 'keep' | 'quiet' | 'sandbox';
    /** The end-of-session card, or null while the session runs. */
    wrap: { n: number; sandbox: boolean; onreview: () => void; onreopen: () => void } | null;
    /** Bumped when the log changes, so the canon is read again. */
    logKey: number;
    /** Bumped when a reply's put-off reading ended (Speed › reply reading): bodies and trackers read again. */
    readRev?: number;
    /** "As canon" from a highlight: the Canon tab opens with the words. */
    draft?: { text: string; messageId: string | null } | null;
    onjump: (messageId: string) => void;
    /** A beat fired or rewound: the page takes the session it replies with. */
    onsession: (v: SessionView) => void;
    ontab: (tab: 'scene' | 'canon' | 'beats' | 'bodies' | 'trackers' | 'powers') => void;
    onclose: () => void;
    /** The footer button; omitted, there is none. */
    onbackstage?: () => void;
  }

  let { session, sceneNow, scenario, tab, designer, recording, wrap, logKey, readRev = 0, draft = null, onjump, onsession, ontab, onclose, onbackstage }: Props =
    $props();

  /** Beats only exists in the designer view. */
  const shown = $derived(tab === 'beats' && !designer ? 'scene' : tab);

  let canonN = $state(0);
  /** Counts up each time the canon is read, so the wrap card reads it again. */
  let canonRev = $state(0);
  const canonCounts = $derived(recording === 'ask' || recording === 'keep');

  function waiting(n: number) {
    canonN = n;
    canonRev++;
  }
</script>

<aside class="stage" class:wide={shown === 'bodies'} aria-label="Stage panel">
  {#if wrap}
    <WrapCard sessionId={session.id} n={wrap.n} sandbox={wrap.sandbox} rev={canonRev} onreview={wrap.onreview} onreopen={wrap.onreopen} />
  {/if}

  <TrackerStrip {session} rev={readRev} onopen={() => ontab('trackers')} />

  <div class="tabs">
    <div class="seg">
      <button aria-label="Scene tab" type="button" class="seg-btn" class:on={shown === 'scene'} aria-pressed={shown === 'scene'} onclick={() => ontab('scene')}>
        Scene
      </button>
      <button aria-label="Canon tab" type="button" class="seg-btn" class:on={shown === 'canon'} aria-pressed={shown === 'canon'} onclick={() => ontab('canon')}>
        Canon
        {#if recording === 'sandbox'}
          <span class="tag">OFF</span>
        {:else if canonCounts}
          <span class="tag">{canonN}</span>
        {/if}
      </button>
      <button aria-label="Bodies tab" type="button" class="seg-btn" class:on={shown === 'bodies'} aria-pressed={shown === 'bodies'} onclick={() => ontab('bodies')}>
        Bodies
      </button>
      <button aria-label="Trackers tab" type="button" class="seg-btn" class:on={shown === 'trackers'} aria-pressed={shown === 'trackers'} onclick={() => ontab('trackers')}>
        Trackers
      </button>
      <button aria-label="Powers tab" type="button" class="seg-btn" class:on={shown === 'powers'} aria-pressed={shown === 'powers'} onclick={() => ontab('powers')}>
        Powers
      </button>
      {#if designer}
        <button aria-label="Beats tab" type="button" class="seg-btn dashed" class:on={shown === 'beats'} aria-pressed={shown === 'beats'} onclick={() => ontab('beats')}>
          Beats
        </button>
      {/if}
    </div>
    <button type="button" class="close" onclick={onclose} aria-label="Close the stage panel">✕</button>
  </div>

  {#if shown === 'scene'}
    <div class="body">
      <SceneTab {session} {sceneNow} {scenario} {designer} />
    </div>
  {:else if shown === 'bodies'}
    <div class="body">
      <BodiesTab {session} rev={readRev} />
    </div>
  {:else if shown === 'trackers'}
    <div class="body">
      <TrackersTab {session} rev={readRev} />
    </div>
  {:else if shown === 'powers'}
    <div class="body">
      <PowersTab {session} rev={readRev} />
    </div>
  {:else if shown === 'beats'}
    <div class="body">
      <BeatsTab {session} {onsession} />
    </div>
  {/if}

  <div class="body" class:off={shown !== 'canon'}>
    <Recorder sessionId={session.id} {recording} {logKey} {draft} {onjump} onwaiting={waiting} />
  </div>

  {#if onbackstage}
    <div class="foot">
      <button aria-label="Go backstage" type="button" class="backstage" onclick={onbackstage}>Go backstage →</button>
    </div>
  {/if}
</aside>

<style>
  .stage {
    width: 340px;
    max-height: 100%;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    background: color-mix(in srgb, var(--panel) 92%, transparent);
    -webkit-backdrop-filter: blur(10px);
    backdrop-filter: blur(10px);
    border: 1px solid var(--line);
    border-radius: var(--r-panel);
    box-shadow: 0 8px 24px var(--shadow);
    overflow: hidden;
  }
  .stage.wide {
    width: 400px;
  }
  .stage {
    max-width: calc(100vw - 24px);
  }
  .tabs {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 12px 12px 0;
  }
  .seg {
    flex: 1;
    display: flex;
    border: 1.5px solid var(--edge);
    border-radius: var(--r-input);
    overflow: hidden;
  }
  .seg-btn {
    flex: 1;
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 6px;
    padding: 6px 0;
    font: 700 13px var(--ui);
    color: var(--ink2);
    background: transparent;
    border: 0;
    cursor: pointer;
  }
  .seg-btn.on {
    background: var(--ink);
    color: var(--bg);
  }
  .seg-btn.dashed {
    border-left: 1.5px dashed var(--edge);
  }
  .tag {
    font: 500 10px var(--mono);
    border: 1px solid currentColor;
    border-radius: var(--r-chip);
    padding: 0 5px;
  }
  .close {
    width: 30px;
    height: 30px;
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 15px;
    color: var(--muted);
    background: transparent;
    border: 0;
    border-radius: 8px;
    cursor: pointer;
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 16px;
  }
  .body.off {
    display: none;
  }
  .foot {
    padding: 12px;
    border-top: 1px solid var(--line);
  }
  .backstage {
    width: 100%;
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 8px;
    padding: 10px 0;
    font-size: 14px;
    font-weight: 700;
    color: var(--bg);
    background: var(--ink);
    border: 0;
    border-radius: var(--r-input);
    cursor: pointer;
  }
</style>
