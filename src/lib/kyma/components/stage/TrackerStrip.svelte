<script lang="ts">
  // The player's strip: every tracker shown to the player, in a fixed spot at
  // the top of the stage panel, whichever tab is open. Read-only; the Trackers
  // tab is where a value is moved. What it shows is the engine's own state.
  import { fill, rowName, strip, trackersView, type TrackerRow, type TrackersView } from '$lib/kyma/trackers';
  import type { SessionView } from '$lib/kyma/chat';

  interface Props {
    /** Bumped when a reply\'s put-off reading ended, so what it moved is read again. */
    rev?: number;
    session: SessionView;
    onopen: () => void;
  }

  let { session, onopen, rev = 0 }: Props = $props();

  let view = $state<TrackersView | null>(null);
  let seq = 0;
  /** The Trackers tab moved something: read again. */
  let bump = $state(0);
  $effect(() => {
    const on = (e: Event) => {
      if ((e as CustomEvent).detail === session.id) bump++;
    };
    window.addEventListener('kyma-trackers', on);
    return () => window.removeEventListener('kyma-trackers', on);
  });
  $effect(() => {
    const sid = session.id;
    void session.messages.length;
    void rev;
    void bump;
    const mine = ++seq;
    trackersView(sid)
      .then((v) => {
        if (mine === seq) view = v;
      })
      .catch(() => {
        if (mine === seq) view = null;
      });
  });

  const rows = $derived<TrackerRow[]>(view ? strip(view) : []);
</script>

{#if view?.on && rows.length}
  <div class="strip" role="group" aria-label="Trackers shown to the player">
    {#each rows as r (r.id + '|' + r.owner)}
      {@const f = fill(r)}
      <button type="button" class="chip" aria-label={`Open the ${rowName(r)} tracker, now ${r.show}${r.band ? ', ' + r.band : ''}`} onclick={onopen}>
        <span class="name">{rowName(r)}</span>
        <span class="val">{r.show}</span>
        {#if f !== null}
          <span class="bar" aria-hidden="true"><span class="fill" style:width={`${Math.round(f * 100)}%`}></span></span>
        {/if}
        {#if r.band && r.shape !== 'steps'}<span class="band">{r.band}</span>{/if}
      </button>
    {/each}
  </div>
{/if}

<style>
  .strip {
    display: flex;
    flex-wrap: nowrap;
    overflow-x: auto;
    gap: 6px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
  }
  .chip {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 0 0 auto;
    min-width: 88px;
    padding: 5px 8px;
    border: 1px solid var(--edge);
    border-radius: 8px;
    background: var(--panel);
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .chip:hover {
    border-color: var(--pc);
  }
  .name {
    font-size: 0.72rem;
    opacity: 0.75;
  }
  .val {
    font-weight: 600;
    font-size: 0.9rem;
  }
  .bar {
    display: block;
    height: 4px;
    border-radius: 2px;
    background: var(--line);
    overflow: hidden;
  }
  .fill {
    display: block;
    height: 100%;
    background: var(--pc);
  }
  .band {
    font-size: 0.7rem;
    font-style: italic;
    opacity: 0.8;
  }
</style>
