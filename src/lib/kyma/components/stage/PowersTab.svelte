<script lang="ts">
  // Powers (slice 5): what each person in the story can do, what it costs,
  // how often, and what has grown. A Use click is a claim through the same
  // gate as the cast's: out of what it needs or costs, it comes back in words.
  // What grew in this story is marked; "Save growth" writes it into each
  // character's next version, and the published card never changes in play.
  import type { SessionView } from '$lib/kyma/chat';
  import { powerClaim, powersView, powersWrap, useClaim, type AbilityRow, type PowersView, type WrapResult } from '$lib/kyma/powers';

  interface Props {
    /** Bumped when a reply\'s put-off reading ended, so what it moved is read again. */
    rev?: number;
    session: SessionView;
  }

  let { session, rev = 0 }: Props = $props();

  let view = $state<PowersView | null>(null);
  let pending = $state<string[]>([]);
  let err = $state('');
  let busy = $state(false);
  let refused = $state<{ what: string; say: string; effects: string[] } | null>(null);
  let wrapped = $state<WrapResult | null>(null);
  let openId = $state<string | null>(null);
  let target = $state('');

  let seq = 0;
  $effect(() => {
    const sid = session.id;
    void session.messages.length;
    void rev;
    const mine = ++seq;
    powersView(sid)
      .then((s) => {
        if (mine === seq) {
          view = s.view;
          pending = s.pending;
          err = '';
        }
      })
      .catch((e) => {
        if (mine === seq) err = String(e);
      });
  });

  const key = (who: string, id: string) => who + '|' + id;
  const detail = (a: AbilityRow) =>
    [a.needs.length ? `Needs ${a.needs.join('; ')}.` : '', a.costs.length ? `Costs ${a.costs.join(' and ')}.` : '', a.limit ? `${a.limit}${a.left !== null ? ` (${a.left} left)` : ''}.` : ''].filter(Boolean).join(' ');

  async function use(who: string, name: string, a: AbilityRow) {
    busy = true;
    refused = null;
    try {
      const res = await powerClaim(session.id, useClaim(name, a.id, target));
      view = res.view;
      const s = await powersView(session.id);
      pending = s.pending;
      window.dispatchEvent(new CustomEvent('kyma-trackers', { detail: session.id }));
      if (res.refusal || res.effect_refusals.length) refused = { what: `${name} using ${a.label}`, say: res.refusal?.say ?? '', effects: res.effect_refusals.map((r) => r.say) };
      err = '';
    } catch (e) {
      err = String(e);
    }
    busy = false;
  }

  async function wrap() {
    busy = true;
    try {
      wrapped = await powersWrap(session.id);
      const s = await powersView(session.id);
      view = s.view;
      pending = s.pending;
      err = '';
    } catch (e) {
      err = String(e);
    }
    busy = false;
  }
</script>

<div class="powers">
  {#if err}<p class="err" role="alert">{err}</p>{/if}

  {#if refused}
    <div class="refused" role="alert">
      <b>Turned back: {refused.what}</b>
      {#if refused.say}<p>{refused.say}</p>{/if}
      {#each refused.effects as e (e)}<p>Its effect was turned back: {e}</p>{/each}
      <button type="button" class="k-outline small" aria-label="Dismiss this refusal" onclick={() => (refused = null)}>OK</button>
    </div>
  {/if}

  {#if !view}
    <p class="muted">Looking…</p>
  {:else if !view.on || !view.people.length}
    <p class="muted">No abilities are in play. Put the Ambrel arts pack (or your own) in the packs folder and switch it on in Settings under Play, Powers.</p>
  {:else}
    <label class="by">
      Aimed at
      <input aria-label="Who or what a use is aimed at, optional" placeholder="a name" bind:value={target} />
    </label>

    {#each view.people as p (p.key)}
      <section class="person" aria-label={`${p.name}'s abilities`}>
        <h4>{p.name}</h4>
        <ul class="list">
          {#each p.abilities as a (a.id)}
            <li class="row" class:grew={a.grew}>
              <div class="head">
                <span class="name">{a.label}</span>
                <span class="kind">{a.kind}</span>
                {#if a.rank_text}<span class="rank">{a.rank_text}</span>{/if}
                {#if a.learned_here}<span class="mark">learned in this story</span>
                {:else if a.grew}<span class="mark">grew in this story</span>{/if}
              </div>
              <p class="meaning">{a.meaning}</p>
              {#if a.needs.length || a.costs.length || a.limit}
                <p class="detail">{detail(a)}</p>
              {/if}
              {#each a.progress as pr (pr.rule)}
                <p class="progress">{pr.words}: {pr.have} of {pr.count}</p>
              {/each}
              {#if !a.usable}<p class="why">Not now: {a.why_not}</p>{/if}
              <div class="acts">
                <button type="button" class="k-outline small" aria-label={`${p.name} uses ${a.label}`} disabled={busy} onclick={() => use(p.key, p.name, a)}>Use</button>
                <button type="button" class="k-outline small" aria-label={`${openId === key(p.key, a.id) ? 'Hide' : 'Show'} the history of ${a.label} for ${p.name}`} aria-expanded={openId === key(p.key, a.id)} onclick={() => (openId = openId === key(p.key, a.id) ? null : key(p.key, a.id))}>History</button>
              </div>
              {#if openId === key(p.key, a.id)}
                <ol class="hist">
                  {#each view.history.filter((h) => h.text.includes(p.name) && h.text.includes(a.label)) as h (h.n)}
                    <li class={h.kind}><span class="turn">turn {h.turn}</span> <span class="text">{h.text}</span>{#if h.why}<span class="why"> {h.why}</span>{/if}</li>
                  {:else}
                    <li class="muted">Nothing has happened with it yet.</li>
                  {/each}
                </ol>
              {/if}
            </li>
          {/each}
          {#each p.lost as l (l)}
            <li class="row lost"><span class="name">{l}</span> <span class="mark">lost in this story</span></li>
          {/each}
        </ul>
      </section>
    {/each}

    <section class="save" aria-label="Saving growth">
      {#if pending.length}
        <p>Grown or lost in this story, not yet on a card: {pending.join(', ')}. The published cards do not change; this writes each one's next version.</p>
        <button type="button" class="k-outline small" aria-label="Save what grew in this story into each character's next version" disabled={busy} onclick={wrap}>Save growth</button>
      {:else}
        <p class="muted">Nothing has grown that a card does not already carry.</p>
      {/if}
      {#if wrapped}
        {#each wrapped.saved as w (w.to)}<p>Saved {w.name}'s next version: {w.changes.join('; ')}.</p>{/each}
        {#each wrapped.unsaved as n (n)}<p class="muted">{n} has no card, so their growth stays in this story.</p>{/each}
        {#if !wrapped.saved.length && !wrapped.unsaved.length}<p class="muted">Nothing to save.</p>{/if}
      {/if}
    </section>

    <details class="log">
      <summary aria-label="Everything that happened with abilities in this story">History ({view.history.length})</summary>
      <ol class="hist">
        {#each view.history as h (h.n)}
          <li class={h.kind}><span class="turn">turn {h.turn}</span> <span class="text">{h.text}</span>{#if h.why}<span class="why"> {h.why}</span>{/if}</li>
        {/each}
      </ol>
    </details>
    {#each view.problems as w (w)}<p class="muted">{w}</p>{/each}
  {/if}
</div>

<style>
  .powers {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 10px;
    font-size: 0.88rem;
  }
  .by {
    display: flex;
    gap: 8px;
    align-items: baseline;
  }
  .by input {
    flex: 1;
    min-width: 0;
  }
  h4 {
    margin: 0 0 6px;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .row {
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 8px 10px;
  }
  .row.grew {
    border-color: var(--pc);
  }
  .row.lost {
    opacity: 0.7;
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
  .kind,
  .rank {
    font-size: 0.74rem;
    opacity: 0.8;
    font-style: italic;
  }
  .mark {
    margin-left: auto;
    font-size: 0.72rem;
    font-weight: 600;
    color: var(--pc);
  }
  .meaning,
  .detail,
  .progress {
    margin: 4px 0;
    opacity: 0.8;
  }
  .why {
    margin: 4px 0;
    color: var(--hostile);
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
    font-size: 0.8rem;
  }
  .hist .refused,
  .hist .refused .text {
    color: var(--hostile);
  }
  .hist .grew .text,
  .hist .learned .text {
    font-weight: 600;
  }
  .turn {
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
  .save {
    border-top: 1px solid var(--line);
    padding-top: 8px;
  }
  .small {
    padding: 2px 10px;
  }
  .err {
    color: var(--hostile);
  }
  .muted {
    opacity: 0.7;
  }
</style>
