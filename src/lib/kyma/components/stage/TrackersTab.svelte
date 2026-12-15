<script lang="ts">
  // Metric trackers (slice 3): the numbers the story leans on. The player's
  // view shows what is shown to the player; the GM's view shows everything
  // (GM-only and hidden ones too), each with its history. A click here is a
  // claim through the same gate as the cast's: out of range or not yours to
  // move, it comes back with the reason, and the seat's table authority may set
  // aside "not yours" (never a limit). "New tracker type" defines your own.
  import type { SessionView } from '$lib/kyma/chat';
  import {
    fill,
    nudge,
    rowName,
    strip,
    trackerMove,
    trackerTypeRemove,
    trackerTypeSave,
    trackersUse,
    trackersView,
    type Owner,
    type Shape,
    type Shown,
    type TrackerRow,
    type TrackerType,
    type TrackersView
  } from '$lib/kyma/trackers';

  interface Props {
    /** Bumped when a reply\'s put-off reading ended, so what it moved is read again. */
    rev?: number;
    session: SessionView;
  }

  let { session, rev = 0 }: Props = $props();

  let view = $state<TrackersView | null>(null);
  let err = $state('');
  let busy = $state(false);
  let gm = $state(false);
  let refused = $state<{ what: string; reason: string; say: string; claim: string } | null>(null);
  let openId = $state<string | null>(null);
  let step = $state(5);

  let seq = 0;
  $effect(() => {
    const sid = session.id;
    void session.messages.length;
    void rev;
    const mine = ++seq;
    trackersView(sid)
      .then((v) => {
        if (mine === seq) {
          view = v;
          err = '';
        }
      })
      .catch((e) => {
        if (mine === seq) err = String(e);
      });
  });

  const rows = $derived<TrackerRow[]>(view ? (gm ? view.rows : strip(view)) : []);
  const key = (r: TrackerRow) => r.id + '|' + r.owner;

  async function move(r: TrackerRow, dir: 1 | -1, force = false) {
    const claim = nudge(session.user_name, r, dir, step);
    await send(claim, rowName(r), force);
  }

  async function send(claim: string, what: string, force = false) {
    busy = true;
    refused = null;
    try {
      const res = await trackerMove(session.id, claim, force);
      view = res.view;
      window.dispatchEvent(new CustomEvent('kyma-trackers', { detail: session.id }));
      if (res.refusal) refused = { what, claim, ...res.refusal };
      err = '';
    } catch (e) {
      err = String(e);
    }
    busy = false;
  }

  async function toggleUse(t: TrackerType) {
    if (!view) return;
    const on = view.types.filter((x) => x.in_play).map((x) => x.id);
    const next = t.in_play ? on.filter((i) => i !== t.id) : [...on, t.id];
    try {
      view = await trackersUse(session.id, next.join(','));
      window.dispatchEvent(new CustomEvent('kyma-trackers', { detail: session.id }));
    } catch (e) {
      err = String(e);
    }
  }

  // ---- the form that defines a tracker type
  let making = $state(false);
  let f = $state({ id: '', label: '', shape: 'number' as Shape, min: '0', max: '100', start: '', unit: '', steps: '', owner: 'world' as Owner, shown: 'player' as Shown, meaning: '', thresholds: '' });
  let formErr = $state('');

  /** One threshold per line: "60 up on edge: They are wound tight." (value, up or down, label, then ":" and the line). */
  function thresholds(text: string) {
    return text
      .split('\n')
      .map((l) => l.trim())
      .filter(Boolean)
      .map((l) => {
        const [head, ...rest] = l.split(':');
        const [at, dir = 'up', ...label] = head.trim().split(/\s+/);
        const num = Number(at);
        return { at: Number.isFinite(num) && f.shape !== 'steps' ? num : at, dir: dir === 'down' ? 'down' : 'up', label: label.join(' '), line: rest.join(':').trim() };
      });
  }

  async function saveType() {
    formErr = '';
    const t: Record<string, unknown> = { id: f.id.trim(), label: f.label.trim(), shape: f.shape, owner: f.owner, shown: f.shown, meaning: f.meaning.trim() };
    if (f.shape === 'number') {
      t.min = Number(f.min);
      t.max = Number(f.max);
      if (f.start.trim()) t.start = Number(f.start);
    } else if (f.shape === 'stock') {
      if (f.unit.trim()) t.unit = f.unit.trim();
      if (f.max.trim()) t.max = Number(f.max);
      if (f.start.trim()) t.start = Number(f.start);
    } else {
      t.steps = f.steps.split(',').map((s) => s.trim()).filter(Boolean);
      if (f.start.trim()) t.start = f.start.trim();
    }
    const th = thresholds(f.thresholds);
    if (th.length) t.thresholds = th;
    try {
      await trackerTypeSave(t);
      view = await trackersView(session.id);
      making = false;
    } catch (e) {
      formErr = String(e);
    }
  }
</script>

<div class="trackers">
  {#if err}<p class="err" role="alert">{err}</p>{/if}

  <div class="bar-row">
    <div class="seg" role="group" aria-label="Whose view">
      <button type="button" class="seg-btn" class:on={!gm} aria-pressed={!gm} aria-label="Player's view of the trackers" onclick={() => (gm = false)}>Player</button>
      <button type="button" class="seg-btn" class:on={gm} aria-pressed={gm} aria-label="GM's view of the trackers: everything, with history" onclick={() => (gm = true)}>GM</button>
    </div>
    <label class="by">
      <span>Click moves by</span>
      <input type="number" min="1" max="1000" aria-label="How much a plus or minus click moves a number or a stock" bind:value={step} />
    </label>
  </div>

  {#if refused}
    <div class="refused" role="alert">
      <b>{refused.what}: not moved ({refused.reason}).</b>
      {refused.say}
      {#if refused.reason === 'not-yours'}
        <button type="button" aria-label="Move it anyway with the table's authority" onclick={() => send(refused!.claim, refused!.what, true)}>Move it anyway</button>
      {/if}
    </div>
  {/if}

  {#if view && !view.on}
    <p class="muted">No trackers are in play in this story. Pick which below, or run a bundle that sets them.</p>
  {/if}

  <ul class="list">
    {#each rows as r (key(r))}
      {@const bar = fill(r)}
      <li class="row" class:open={openId === key(r)}>
        <div class="head">
          <span class="name">{rowName(r)}</span>
          {#if r.shown !== 'player'}<span class="tag">{r.shown === 'gm' ? 'GM only' : 'hidden'}</span>{/if}
          <span class="val">{r.show}</span>
          {#if r.band && r.shape !== 'steps'}<span class="band">{r.band}</span>{/if}
        </div>
        {#if r.shape === 'steps'}
          <div class="steps" aria-hidden="true">
            {#each r.steps as s, i (s)}
              <span class="pip" class:on={i <= r.value} class:here={i === r.value}>{s}</span>
            {/each}
          </div>
        {:else if bar !== null}
          <div class="meter" aria-hidden="true"><span style:width={`${Math.round(bar * 100)}%`}></span></div>
        {/if}
        <p class="meaning">{r.meaning}</p>
        <div class="acts">
          <button type="button" aria-label={`Lower ${rowName(r)}`} disabled={busy} onclick={() => move(r, -1)}>−</button>
          <button type="button" aria-label={`Raise ${rowName(r)}`} disabled={busy} onclick={() => move(r, 1)}>+</button>
          <button type="button" aria-label={`${openId === key(r) ? 'Hide' : 'Show'} the history of ${rowName(r)}`} aria-expanded={openId === key(r)} onclick={() => (openId = openId === key(r) ? null : key(r))}>History ({r.history.length})</button>
        </div>
        {#if openId === key(r)}
          <ol class="hist">
            {#each r.history as h (h.n)}
              <li class={h.kind}>
                <span class="turn">turn {h.turn}</span>
                <span class="by">{h.by}</span>
                <span class="text">{h.text}</span>
                {#if h.why}<span class="why">{h.why}</span>{/if}
              </li>
            {:else}
              <li class="muted">Nothing has moved it yet.</li>
            {/each}
          </ol>
        {/if}
      </li>
    {/each}
  </ul>

  {#if view}
    <details class="types">
      <summary aria-label="Which tracker types this story keeps">Tracker types ({view.types.filter((t) => t.in_play).length} of {view.types.length} in play)</summary>
      <ul>
        {#each view.types as t (t.id)}
          <li>
            <label>
              <input type="checkbox" checked={t.in_play} aria-label={`Keep ${t.label} in this story`} onchange={() => toggleUse(t)} />
              <b>{t.label}</b> <span class="muted">{t.shape}, for {t.owner}, {t.shown === 'player' ? 'shown to the player' : t.shown === 'gm' ? 'GM only' : 'hidden'}; starts {t.start}</span>
            </label>
            <div class="meaning">{t.meaning}</div>
            <button type="button" class="link" aria-label={`Remove ${t.label} from your own tracker types`} onclick={() => trackerTypeRemove(t.id).then(() => trackersView(session.id)).then((v) => (view = v)).catch((e) => (err = String(e)))}>Remove from mine</button>
          </li>
        {/each}
      </ul>
      {#each view.warnings as w (w)}<p class="muted">{w}</p>{/each}
    </details>
  {/if}

  {#if !making}
    <button type="button" class="new" aria-label="Define a new tracker type" onclick={() => (making = true)}>New tracker type</button>
  {:else}
    <form class="form" onsubmit={(e) => { e.preventDefault(); saveType(); }}>
      <h4>New tracker type</h4>
      <label>Id <input aria-label="Tracker id: lowercase letters, digits, dash and underscore" placeholder="guild_patience" bind:value={f.id} /></label>
      <label>Name <input aria-label="Tracker name" placeholder="Guild patience" bind:value={f.label} /></label>
      <label>
        Shape
        <select aria-label="Shape: a number in a range, a stock that never goes below zero, or named steps" bind:value={f.shape}>
          <option value="number">number (a range)</option>
          <option value="stock">stock (a count, never below 0)</option>
          <option value="steps">steps (named levels)</option>
        </select>
      </label>
      {#if f.shape === 'number'}
        <label>Lowest <input type="number" aria-label="Lowest value" bind:value={f.min} /></label>
        <label>Highest <input type="number" aria-label="Highest value" bind:value={f.max} /></label>
      {:else if f.shape === 'stock'}
        <label>Units <input aria-label="Units, such as loads or crowns" placeholder="loads" bind:value={f.unit} /></label>
        <label>Capacity (optional) <input type="number" aria-label="Capacity, optional" bind:value={f.max} /></label>
      {:else}
        <label>Levels, lowest first <input aria-label="Level names separated by commas, lowest first" placeholder="hostile, wary, neutral, warm, devoted" bind:value={f.steps} /></label>
      {/if}
      <label>Starts at <input aria-label="Starting value, or a level name for steps" bind:value={f.start} /></label>
      <label>
        Belongs to
        <select aria-label="Who or what it belongs to" bind:value={f.owner}>
          {#each ['world', 'party', 'character', 'pair', 'faction', 'place'] as o (o)}<option value={o}>{o}</option>{/each}
        </select>
      </label>
      <label>
        Shown to
        <select aria-label="Who sees it: the player, the GM only, or hidden" bind:value={f.shown}>
          <option value="player">the player (and told to the model)</option>
          <option value="gm">the GM only (moves by rules)</option>
          <option value="hidden">hidden (rules and event lines only)</option>
        </select>
      </label>
      <label>What its values mean here <textarea rows="3" aria-label="One line the model is told: what a value of this tracker means in this story" placeholder="How well the guilds will put up with the levy. 50 is grumbling; under 20 they shut their shutters." bind:value={f.meaning}></textarea></label>
      <label>
        Lines when it crosses a value (optional, one per line)
        <textarea rows="3" aria-label="Thresholds, one per line: value, up or down, a label, a colon and the line the story hears" placeholder="20 down shuttered: The guilds close their shutters." bind:value={f.thresholds}></textarea>
      </label>
      {#if formErr}<p class="err" role="alert">{formErr}</p>{/if}
      <div class="acts">
        <button type="submit" aria-label="Save this tracker type to my own trackers">Save</button>
        <button type="button" aria-label="Cancel defining a tracker type" onclick={() => (making = false)}>Cancel</button>
      </div>
    </form>
  {/if}
</div>

<style>
  .trackers {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 10px;
    font-size: 0.88rem;
  }
  .bar-row {
    display: flex;
    gap: 12px;
    align-items: center;
    justify-content: space-between;
  }
  .by input {
    width: 4.5em;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .row {
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 8px 10px;
  }
  .head {
    display: flex;
    gap: 8px;
    align-items: baseline;
    flex-wrap: wrap;
  }
  .name {
    font-weight: 600;
  }
  .val {
    margin-left: auto;
    font-weight: 600;
  }
  .band,
  .tag {
    font-size: 0.72rem;
    font-style: italic;
    opacity: 0.8;
  }
  .meter {
    height: 5px;
    border-radius: 3px;
    background: var(--line);
    margin: 6px 0;
    overflow: hidden;
  }
  .meter span {
    display: block;
    height: 100%;
    background: var(--pc);
  }
  .steps {
    display: flex;
    gap: 4px;
    margin: 6px 0;
    flex-wrap: wrap;
  }
  .pip {
    padding: 1px 7px;
    border-radius: 10px;
    border: 1px solid var(--line);
    font-size: 0.72rem;
    opacity: 0.55;
  }
  .pip.on {
    opacity: 0.85;
  }
  .pip.here {
    background: var(--pc);
    color: #fff;
    opacity: 1;
  }
  .meaning {
    margin: 4px 0;
    opacity: 0.78;
  }
  .acts {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .hist {
    margin: 8px 0 0;
    padding-left: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .hist li {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
    font-size: 0.8rem;
  }
  .hist .refused,
  .hist .refused .text {
    color: var(--hostile);
  }
  .hist .caused .by,
  .hist .cross .by {
    font-style: italic;
  }
  .turn,
  .why {
    opacity: 0.7;
  }
  .refused {
    position: sticky;
    top: 0;
    z-index: 2;
    background: var(--raise);
    border: 1.5px solid var(--hostile);
    border-radius: 8px;
    padding: 8px 10px;
    box-shadow: 0 2px 8px var(--shadow);
  }
  .err {
    color: var(--hostile);
  }
  .muted {
    opacity: 0.7;
  }
  .form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .form label {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .types ul {
    list-style: none;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .types label {
    flex-direction: row;
    gap: 6px;
    align-items: baseline;
  }
  .link {
    border: 0;
    background: none;
    padding: 0;
    text-decoration: underline;
    cursor: pointer;
    font-size: 0.75rem;
  }
  .acts button {
    min-width: 32px;
    min-height: 28px;
    padding: 2px 10px;
    border: 1.5px solid var(--edge);
    border-radius: 8px;
    background: var(--raise);
    color: var(--ink);
    font-size: 14px;
    cursor: pointer;
  }
  .refused button {
    display: block;
    margin-top: 6px;
    padding: 5px 12px;
    border: 1.5px solid var(--hostile);
    border-radius: 8px;
    background: var(--hostile);
    color: var(--bg);
    font-weight: 700;
    cursor: pointer;
  }
  .acts button:disabled {
    opacity: 0.5;
  }
  .seg {
    display: flex;
    border: 1.5px solid var(--edge);
    border-radius: 8px;
    overflow: hidden;
  }
  .seg-btn {
    padding: 5px 12px;
    font-size: 12.5px;
    font-weight: 700;
    color: var(--ink2);
  }
  .seg-btn.on {
    background: var(--ink);
    color: var(--bg);
  }
</style>
