<script lang="ts">
  // The budget view (slice 6): what the newest turns cost the player's wait, from the model-call
  // log. Per turn: the calls in the wait, the time, the characters sent; the calls that ran after
  // it are listed apart. Per stage: how long the median call took and how much reply budget it
  // asked for against the reply it got, so a call that over-asks shows.
  import { onMount } from 'svelte';
  import { budgetGet, type Budget } from '$lib/kyma/budget';

  interface Props {
    /** Only this session's turns; none lists them all. */
    sessionId?: string | null;
  }
  let { sessionId = null }: Props = $props();

  let b = $state<Budget | null>(null);
  let err = $state('');
  let busy = $state(false);
  let open = $state<string | null>(null);

  async function load() {
    busy = true;
    err = '';
    try {
      b = await budgetGet(sessionId, 20);
    } catch (e) {
      err = String(e);
    } finally {
      busy = false;
    }
  }
  onMount(load);

  const secs = (ms: number) => (ms >= 10_000 ? `${Math.round(ms / 1000)} s` : `${(ms / 1000).toFixed(1)} s`);
  const kchars = (n: number) => (n >= 1000 ? `${(n / 1000).toFixed(1)}k` : `${n}`);
  const at = (s: string) => (s ? s.slice(11, 19) : '');
</script>

<div class="budget">
  <div class="head">
    <b>Turn budget</b>
    <button class="btn" type="button" onclick={load} disabled={busy} aria-label="Read the model-call log again">{busy ? 'Reading…' : 'Read again'}</button>
  </div>
  {#if err}
    <p class="lead warn">{err}</p>
  {:else if !b || b.turns.length === 0}
    <p class="lead">No turns in the model-call log yet. Play a turn, then read again.</p>
  {:else}
    <p class="lead">
      The last {b.turns.length} turns: the middle one waited {secs(b.median_wall_ms)} and made {b.median_calls}
      {b.median_calls === 1 ? 'call' : 'calls'} in the wait. Calls marked <em>after</em> ran once the reply was shown
      and did not hold you up.
    </p>
    <table class="t" aria-label="Newest turns">
      <thead>
        <tr><th>When</th><th>Turn</th><th class="n">Wait</th><th class="n">Calls</th><th class="n">After</th><th class="n">Sent</th><th class="n">Written</th></tr>
      </thead>
      <tbody>
        {#each b.turns as t (t.turn)}
          <tr class:on={open === t.turn} onclick={() => (open = open === t.turn ? null : t.turn)} aria-label="Turn {t.turn}: open its stages">
            <td class="mono">{at(t.at)}</td>
            <td>{t.kind}{t.retries ? ` · ${t.retries} again` : ''}</td>
            <td class="n">{secs(t.wall_ms)}</td>
            <td class="n">{t.calls}</td>
            <td class="n">{t.background_calls ? `${t.background_calls} (${secs(t.background_ms)})` : '–'}</td>
            <td class="n">{kchars(t.chars_in)}</td>
            <td class="n">{kchars(t.chars_out)}</td>
          </tr>
          {#if open === t.turn}
            <tr class="sub">
              <td colspan="7">
                {#each t.stages as s (s.stage + s.background)}
                  <span class="chip" class:bg={s.background}>{s.stage}{s.background ? ' · after' : ''} · {s.calls}× · {secs(s.median_ms)}</span>
                {/each}
              </td>
            </tr>
          {/if}
        {/each}
      </tbody>
    </table>
    <table class="t" aria-label="Stages over those turns">
      <thead>
        <tr><th>Stage</th><th>Kind</th><th class="n">Calls</th><th class="n">Median</th><th class="n">Total</th><th class="n">Asked</th><th class="n">Longest reply</th></tr>
      </thead>
      <tbody>
        {#each b.stages as s (s.stage + s.kind + s.background)}
          <tr class:bg={s.background}>
            <td><code>{s.stage}</code>{s.background ? ' · after' : ''}</td>
            <td>{s.kind || '–'}</td>
            <td class="n">{s.calls}</td>
            <td class="n">{secs(s.median_ms)}</td>
            <td class="n">{secs(s.total_ms)}</td>
            <td class="n">{s.max_tokens} tok</td>
            <td class="n">{kchars(s.chars_out)} chars</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</div>

<style>
  .budget { display: flex; flex-direction: column; gap: 10px; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .lead { margin: 0; color: var(--ink2); font-size: 14px; line-height: 1.5; }
  .warn { color: var(--hostile); }
  .t { width: 100%; border-collapse: collapse; font-size: 13px; }
  .t th, .t td { padding: 4px 6px; text-align: left; border-bottom: 1px solid var(--edge); vertical-align: top; }
  .t th { color: var(--ink2); font-weight: 600; }
  .t .n { text-align: right; font-variant-numeric: tabular-nums; white-space: nowrap; }
  .t tbody tr[aria-label^='Turn'] { cursor: pointer; }
  .t tr.on { background: var(--raise); }
  .t tr.bg td { color: var(--ink2); }
  .sub td { background: var(--raise); }
  .mono { font-family: var(--mono, ui-monospace, monospace); }
  .chip { display: inline-block; margin: 2px 6px 2px 0; padding: 1px 8px; border: 1px solid var(--edge); border-radius: 999px; font-size: 12px; }
  .chip.bg { color: var(--ink2); border-style: dashed; }
  .btn { padding: 4px 10px; border: 1px solid var(--edge); border-radius: 6px; background: none; cursor: pointer; color: inherit; font-size: 13px; }
  .btn:disabled { opacity: 0.5; cursor: default; }
  @media (max-width: 640px) { .t { display: block; overflow-x: auto; } }
</style>
