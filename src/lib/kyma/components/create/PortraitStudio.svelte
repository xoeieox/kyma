<script lang="ts">
  // Make a portrait: a refine session in the Create layout (D-191). Left, the
  // conversation with Kyma and every round kept (step back to any of them);
  // right, the current round's pictures. Say what to change in words, or pick a
  // picture to vary; Accept puts the chosen one on the card. A request that would
  // break a guard (an age under 18, a word that reads young) is refused here with
  // its reason, in words. It never blocks play: it runs beside it.
  import { onDestroy, onMount, tick } from 'svelte';
  import {
    artifactUrl, portraitAccept, portraitBack, portraitGet, portraitLatest, portraitSay, portraitStart, portraitVary, words,
    type Round, type Session
  } from '$lib/kyma/render';

  interface Props {
    /** `draft:<id>` or `card:<id>`. */
    subjectKey: string;
    name: string;
    /** The subject already has a portrait; Accept then replaces it. */
    hasPortrait?: boolean;
    onclose: () => void;
    /** Called once a picture is on the card, with its hash. */
    onaccepted?: (sha: string) => void;
  }
  let { subjectKey, name, hasPortrait = false, onclose, onaccepted }: Props = $props();

  let session = $state<Session | null>(null);
  let err = $state('');
  let busy = $state(false);
  let say = $state('');
  let picked = $state<string | null>(null);
  let urls = $state<Record<string, string>>({});
  let timer: ReturnType<typeof setInterval> | undefined;
  let convo = $state<HTMLElement>();

  const round = $derived(session?.rounds.find((r) => r.n === session!.current) ?? null);
  const working = $derived(!!round && (round.state === 'queued' || round.state === 'running'));
  const accepted = $derived(session?.state === 'accepted');

  async function adopt(s: Session) {
    session = s;
    const r = s.rounds.find((x) => x.n === s.current);
    if (r && !r.tiles.some((t) => t.sha256 === picked)) picked = r.tiles[0]?.sha256 ?? null;
    for (const rd of s.rounds) {
      for (const t of rd.tiles) {
        if (!urls[t.sha256]) {
          const u = await artifactUrl(t.sha256).catch(() => null);
          if (u) urls[t.sha256] = u;
        }
      }
    }
    await tick();
    convo?.scrollTo({ top: convo.scrollHeight });
  }
  async function act(f: () => Promise<Session>) {
    err = '';
    busy = true;
    try {
      await adopt(await f());
    } catch (e) {
      err = words(e);
    } finally {
      busy = false;
    }
  }
  onMount(async () => {
    await act(async () => {
      const latest = await portraitLatest(subjectKey);
      return latest ? await portraitGet(latest) : await portraitStart(subjectKey);
    });
    timer = setInterval(async () => {
      if (!session || !working) return;
      try {
        await adopt(await portraitGet(session.id));
      } catch {
        /* the next tick tries again */
      }
    }, 700);
  });
  onDestroy(() => clearInterval(timer));

  async function send() {
    const text = say.trim();
    if (!text || !session || busy) return;
    say = '';
    await act(() => portraitSay(session!.id, text));
    // A refusal is kept on the round it came with, in words; keep the line to retry.
    if (round?.refusal) say = text;
  }
  const vary = () => session && picked && act(() => portraitVary(session!.id, picked!));
  const back = (r: Round) => session && act(() => portraitBack(session!.id, r.n));
  async function accept() {
    if (!session || !round || !picked) return;
    await act(() => portraitAccept(session!.id, round.n, picked!, hasPortrait));
    if (session?.state === 'accepted' && session.accepted_sha) onaccepted?.(session.accepted_sha);
  }
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') onclose();
  }
</script>

<svelte:window onkeydown={key} />

<div class="scrim" role="presentation" onclick={onclose}></div>
<div class="studio" role="dialog" aria-modal="true" aria-label={`Make a portrait for ${name}`}>
  <header>
    <h2>A portrait for {name}</h2>
    <button type="button" class="btn" aria-label="Close the portrait studio" onclick={onclose}>Close</button>
  </header>
  {#if err}<p class="warn" role="alert">{err}</p>{/if}
  {#if session}
    <div class="cols">
      <section class="convo" bind:this={convo} aria-label="Rounds and what was said">
        {#if session.gated_dropped > 0}
          <p class="note">{session.gated_dropped} adult detail{session.gated_dropped === 1 ? '' : 's'} on the card {session.gated_dropped === 1 ? 'is' : 'are'} left out of the picture; those are never sent.</p>
        {/if}
        {#each session.rounds as r (r.n)}
          <article class="round" class:cur={r.n === session.current}>
            <h3>
              Round {r.n}{r.parent ? ` (from ${r.parent})` : ''}
              {#if r.n !== session.current}<button type="button" class="lk" aria-label={`Step back to round ${r.n}`} onclick={() => back(r)}>Back to this one</button>{/if}
            </h3>
            {#if r.feedback}<p class="you"><b>You:</b> {r.feedback}</p>{/if}
            <p class="kyma"><b>Kyma:</b> {r.says || 'Here is the first look, drawn from the card.'}</p>
            <p class="look">{r.look.age} years old · {r.look.tail || r.look.noun}{r.look.clothing ? ` · ${r.look.clothing}` : ''}{r.look.details ? ` · ${r.look.details}` : ''}</p>
            {#if r.refusal}<p class="warn" role="alert">{r.refusal.words}</p>{/if}
            <p class="seeds">Seeds {r.seeds.join(', ')}</p>
          </article>
        {/each}
      </section>
      <section class="pics" aria-label="Pictures in this round">
        {#if working}<p class="note" role="status">Drawing…</p>{/if}
        {#if round?.state === 'failed'}<p class="warn" role="alert">The backend could not draw this round. Check Settings, Content, Plugins.</p>{/if}
        <ul class="tiles">
          {#each round?.tiles ?? [] as t (t.sha256)}
            <li>
              <button type="button" class="tile" class:on={picked === t.sha256} aria-pressed={picked === t.sha256} aria-label={`Picture with seed ${t.seed}`} onclick={() => (picked = t.sha256)}>
                {#if urls[t.sha256]}<img src={urls[t.sha256]} alt={`Portrait of ${name}, seed ${t.seed}`} />{:else}<span class="ph">…</span>{/if}
              </button>
            </li>
          {/each}
        </ul>
        <div class="actions">
          <button type="button" class="btn" aria-label="Make more like the picked picture" disabled={busy || working || !picked || accepted} onclick={vary}>More like this one</button>
          <button type="button" class="btn primary" aria-label="Use the picked picture as the portrait" disabled={busy || working || !picked || accepted} onclick={accept}>
            {hasPortrait ? 'Replace the portrait with this' : 'Use this as the portrait'}
          </button>
        </div>
        {#if accepted}<p class="note" role="status">Done: this picture is {name}'s portrait. Every round is kept.</p>{/if}
      </section>
    </div>
    <form class="say" onsubmit={(e) => { e.preventDefault(); send(); }}>
      <input type="text" bind:value={say} aria-label="Tell Kyma what to change" placeholder="What to change: older, a scar through the brow, no hat, evening light…" disabled={busy || working || accepted} />
      <button type="submit" class="btn" aria-label="Send" disabled={busy || working || !say.trim() || accepted}>Send</button>
    </form>
  {:else if !err}
    <p class="note" role="status">Reading the card…</p>
  {/if}
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgba(0, 0, 0, 0.45); z-index: 40; }
  .studio { position: fixed; z-index: 41; inset: 4vh 4vw; background: var(--panel); color: var(--ink); border: 1px solid var(--edge); border-radius: 10px; box-shadow: 0 8px 40px var(--shadow); display: flex; flex-direction: column; gap: 10px; padding: 14px 16px; min-height: 0; }
  header { display: flex; justify-content: space-between; align-items: center; gap: 10px; }
  h2 { margin: 0; font-size: 18px; font-family: var(--prose); }
  h3 { margin: 0; font-size: 13px; display: flex; gap: 10px; align-items: baseline; }
  .cols { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1.2fr); gap: 14px; flex: 1; min-height: 0; }
  .convo, .pics { overflow: auto; min-height: 0; display: flex; flex-direction: column; gap: 10px; }
  .round { border: 1px solid var(--line); border-radius: 8px; padding: 8px 10px; background: var(--raise); display: flex; flex-direction: column; gap: 3px; }
  .round.cur { border-color: var(--kyma); }
  .round p { margin: 0; font-size: 13.5px; line-height: 1.45; overflow-wrap: anywhere; }
  .look, .seeds { color: var(--ink2); font-size: 12.5px; }
  .note { margin: 0; font-size: 13px; color: var(--ink2); }
  .warn { margin: 0; font-size: 13px; color: var(--hostile); }
  .tiles { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 10px; }
  .tile { display: block; width: 100%; aspect-ratio: 2 / 3; padding: 0; border: 2px solid var(--edge); border-radius: 8px; overflow: hidden; background: var(--raise); cursor: pointer; }
  .tile.on { border-color: var(--pc); box-shadow: 0 0 0 2px var(--pc); }
  .tile img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .ph { color: var(--muted); }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; }
  .btn { padding: 5px 12px; border: 1px solid var(--edge); border-radius: 6px; background: none; cursor: pointer; color: inherit; font-size: 13px; }
  .btn.primary { background: var(--pc); color: var(--raise); border-color: var(--pc); }
  .btn:disabled { opacity: 0.5; cursor: default; }
  .lk { background: none; border: none; padding: 0; font-size: 12px; text-decoration: underline; cursor: pointer; color: var(--pc); }
  .say { display: flex; gap: 8px; }
  .say input { flex: 1; padding: 7px 10px; border: 1px solid var(--edge); border-radius: 6px; background: var(--raise); color: var(--ink); font: inherit; }
  :focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  @media (max-width: 720px) {
    .studio { inset: 0; border-radius: 0; }
    .cols { grid-template-columns: minmax(0, 1fr); overflow: auto; }
    .convo { max-height: 38vh; }
  }
</style>
