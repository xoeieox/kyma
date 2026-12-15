<script lang="ts">
  // The Scene tab: the setting card, then what is coming up (staged entrances,
  // and in the designer view the beats still waiting for their cue), then what
  // was set backstage. Set facts are not in play yet, so they say so.
  import type { SessionView } from '$lib/kyma/chat';
  import { backstageGet, type SetFact, type StagedEntrance } from '$lib/kyma/backstage';
  import { proseHtml } from '$lib/kyma/prose';
  import { sceneBeats, type BeatNow } from '$lib/kyma/stage';
  import type { SceneNow } from '$lib/kyma/scenes/api';
  import { lorePulls, type Pull } from '$lib/kyma/lore';

  interface Props {
    session: SessionView;
    sceneNow: SceneNow | null;
    /** The scenario text of the character cards, when the session has no scene. */
    scenario: string;
    designer: boolean;
  }

  let { session, sceneNow, scenario, designer }: Props = $props();

  let coming = $state<BeatNow[]>([]);
  /** Entrances on deck for a cue, and facts set backstage. */
  let staged = $state<StagedEntrance[]>([]);
  let setFacts = $state<SetFact[]>([]);
  /** The lore pulled for the last reply (L1), so you can see what reached the model. */
  let lastPull = $state<Pull | null>(null);
  let loadSeq = 0;

  // Read what is coming as the session moves. Only the designer sees the beats.
  $effect(() => {
    const sid = session.id;
    void session;
    const mine = ++loadSeq;
    backstageGet(sid)
      .then((v) => {
        if (mine !== loadSeq) return;
        staged = v.staged.filter((e) => e.state === 'waiting' || e.state === 'due');
        setFacts = v.set;
      })
      .catch(() => {});
    lorePulls(sid)
      .then((p) => {
        if (mine === loadSeq) lastPull = p[0] ?? null;
      })
      .catch(() => (lastPull = null));
    if (!designer) {
      coming = [];
      return;
    }
    sceneBeats(sid)
      .then((list) => {
        if (mine === loadSeq) coming = list.filter((b) => b.state === 'waiting');
      })
      .catch(() => {});
  });
</script>

<div class="scene">
  <b class="scene-title">{session.title}</b>
  {#if sceneNow}
    {#if sceneNow.logline}<span class="sub">{sceneNow.logline}</span>{/if}
    {#if sceneNow.place || sceneNow.time}<span class="sub">{[sceneNow.place, sceneNow.time, sceneNow.mood].filter(Boolean).join(' · ')}</span>{/if}
    <span class="k-label">Turn {Math.min(sceneNow.turn + 1, sceneNow.turns)} of {sceneNow.turns}</span>
    {#if sceneNow.situations.length}<span class="sub">{sceneNow.situations.join(', ')} press {sceneNow.pressing}.</span>{/if}
    {#each sceneNow.tracks as t (t.id)}
      {@const span = t.max - t.min || 1}
      <div class="track">
        <span class="track-name">{t.name}<span class="track-band">{t.band ?? ''}</span></span>
        <span class="track-bar" role="meter" aria-label={t.name} aria-valuemin={t.min} aria-valuemax={t.max} aria-valuenow={t.value}
          ><span style:width="{Math.max(0, Math.min(100, ((t.value - t.min) / span) * 100))}%" class:low={t.band === 'low' || t.band === 'empty'} class:high={t.band === 'high'}></span></span
        >
      </div>
    {/each}
    <a aria-label="Edit the scene" class="sub edit-scene" href="/create/scene?id={encodeURIComponent(sceneNow.scene_id)}">Edit the scene</a>
  {:else if scenario}
    <div class="voices scene-text">{@html proseHtml(scenario)}</div>
  {:else}
    <span class="sub">These cards don't set a scenario.</span>
  {/if}

  <span class="k-label block-label">Coming up</span>
  {#each staged as e (e.id)}
    <div class="coming">
      <span><b>{e.name}</b>{e.what ? `, ${e.what}` : ''}</span>
      <span class="sub">cue · {e.cue}</span>
    </div>
  {/each}
  {#if designer}
    {#each coming as b (b.key)}
      <div class="coming">
        <span><b>{b.name}</b></span>
        <span class="sub">cue · {b.cue}</span>
      </div>
    {/each}
  {/if}
  {#if staged.length === 0 && (!designer || coming.length === 0)}
    <span class="sub">Nothing is waiting for its cue.</span>
  {/if}

  <span class="k-label block-label">Set backstage · {setFacts.length}</span>
  {#each setFacts as f (f.id)}
    <div class="set">
      <span class="set-text">{f.text}</span>
      <span class="sub"><span class="not-yet">not in play yet</span> · knows: {f.knows.length ? f.knows.map((k) => k.name).join(', ') : 'nobody yet'}</span>
    </div>
  {:else}
    <span class="sub">Nothing yet. Anything you set backstage shows here, never in the log.</span>
  {/each}

  <span class="k-label block-label">Lore this turn{lastPull ? ` · ${lastPull.fired.length}` : ''}</span>
  {#if lastPull && lastPull.fired.length}
    <span class="sub">For {session.cast.find((c) => c.id === lastPull?.speaker_id)?.name ?? 'the last speaker'}'s reply:</span>
    {#each lastPull.fired as f (f.source + f.uid)}
      <div class="set">
        <span class="set-text">{f.title}</span>
        <span class="sub">{f.why} · {f.source_name}</span>
      </div>
    {/each}
  {:else}
    <span class="sub">No lore reached the last reply. Entries come in when a line names them, or when they're always on.</span>
  {/if}

  <span class="k-label block-label">Started</span>
  <span class="sub">{new Date(session.created_at).toLocaleString()}</span>
</div>

<style>
  .scene {
    display: flex;
    flex-direction: column;
    gap: 8px;
    font-size: 13px;
    line-height: 1.45;
    color: var(--ink2);
  }
  .scene-title {
    font-size: 15px;
    color: var(--ink);
  }
  .sub {
    font-size: 12px;
    color: var(--muted);
  }
  .scene .k-label {
    margin-top: 4px;
    font-size: 10px;
  }
  .block-label {
    margin-top: 8px;
    border-top: 1px solid var(--line);
    padding-top: 12px;
  }
  .coming {
    display: flex;
    flex-direction: column;
    gap: 1px;
    color: var(--ink);
  }
  .set {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 2px 0 2px 10px;
    border-left: 2px solid var(--kyma);
  }
  .set-text {
    color: var(--ink);
  }
  .not-yet {
    font-weight: 700;
    color: var(--acc);
  }
  .scene-text {
    color: var(--ink2);
    font-family: var(--prose);
    font-size: 14px;
    line-height: 1.5;
  }
  .track {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 13px;
  }
  .track-name {
    display: flex;
    justify-content: space-between;
  }
  .track-band {
    font: 500 10.5px var(--mono);
    letter-spacing: 0.1em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .track-bar {
    height: 6px;
    border-radius: 3px;
    background: var(--line);
    overflow: hidden;
  }
  .track-bar span {
    display: block;
    height: 100%;
    background: var(--ink2);
  }
  .track-bar span.low {
    background: var(--hostile);
  }
  .track-bar span.high {
    background: var(--hp);
  }
  .edit-scene {
    margin-top: 4px;
    text-decoration: underline dotted;
  }
</style>
