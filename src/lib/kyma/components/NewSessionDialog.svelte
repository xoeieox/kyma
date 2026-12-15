<script lang="ts">
  // Session setup, thinnest slice: the cast picked on the roster, an opening
  // scene from any member's greetings (or none), and who you are. Begin
  // creates the session and opens Converse.
  import { goto } from '$app/navigation';
  import Portrait from './Portrait.svelte';
  import ConnectOverlay from './ConnectOverlay.svelte';
  import type { CardView } from '$lib/kyma/library';
  import { connectLead } from '$lib/kyma/connect';
  import { createSession, laneBind, llmStatus, message, type ModelSetup, type Opener } from '$lib/kyma/chat';
  import { plainText, resolveMacros } from '$lib/kyma/prose';
  import { library } from '$lib/kyma/library-store.svelte';
  import Limits from './Limits.svelte';
  import { consentFor, type Holds } from '$lib/kyma/encounter';
  import { bindWorld, listWorlds, type WorldSummary } from '$lib/kyma/worlds/api';

  const { cast, onclose }: { cast: CardView[]; onclose: () => void } = $props();

  const NAME_KEY = 'kyma.userName';
  const PLAY_AS_KEY = 'kyma.playAs';
  let userName = $state(readName());
  /** A roster character you play as ('' = just a name). Remembered between sessions. */
  let playAs = $state(readPlayAs());
  let busy = $state(false);
  let error = $state('');
  let modelMissing = $state(false);
  /** The Connect card is open over this dialog. */
  let connecting = $state(false);

  interface Scene {
    key: string;
    opener: Opener;
    who: string;
    label: string;
    text: string;
  }

  const scenes = $derived<Scene[]>(
    cast.flatMap((c) =>
      [c.first_mes, ...c.alternate_greetings]
        .map((text, index) => ({ text, index }))
        .filter((g) => g.text.trim())
        .map((g) => ({
          key: `${c.id}:${g.index}`,
          opener: { character_id: c.id, index: g.index },
          who: c.name,
          label: g.index === 0 ? 'Greeting' : `Alternate ${g.index}`,
          text: g.text
        }))
    )
  );

  /** Worlds with a center can be played in (W5); '' plays in none. */
  let worlds = $state<WorldSummary[]>([]);
  let worldId = $state('');
  $effect(() => {
    listWorlds()
      .then((l) => (worlds = l.filter((w) => w.center.trim())))
      .catch(() => {});
  });

  // svelte-ignore state_referenced_locally
  let choice = $state<string>(scenes[0]?.key ?? 'none');

  $effect(() => {
    llmStatus()
      .then((s) => (modelMissing = !s.chat.configured))
      .catch(() => {});
  });

  /** Characters of yours you could play as: not already in this cast. */
  const players = $derived(library.cards.filter((c) => !cast.some((m) => m.id === c.id)));
  const pc = $derived(players.find((c) => c.id === playAs) ?? null);
  let holds = $state<Holds[]>([]);
  $effect(() => {
    consentFor([...(pc ? [pc.id] : []), ...cast.map((c) => c.id)])
      .then((h) => (holds = h))
      .catch(() => (holds = []));
  });
  const yourName = $derived(pc?.name ?? (userName.trim() || 'You'));

  function readPlayAs() {
    try {
      return localStorage.getItem(PLAY_AS_KEY) ?? '';
    } catch {
      return '';
    }
  }

  function readName() {
    try {
      return localStorage.getItem(NAME_KEY) ?? '';
    } catch {
      return '';
    }
  }

  const preview = (t: string, who: string) =>
    plainText(resolveMacros(t, who, yourName));

  async function begin(e: Event) {
    e.preventDefault();
    busy = true;
    error = '';
    try {
      localStorage.setItem(NAME_KEY, userName.trim());
      localStorage.setItem(PLAY_AS_KEY, pc ? pc.id : '');
    } catch {
      // Not remembered; still used for this session.
    }
    try {
      const opener = scenes.find((s) => s.key === choice)?.opener ?? null;
      const s = await createSession(
        cast.map((c) => c.id),
        opener,
        userName,
        pc ? pc.id : null
      );
      if (worldId) await bindWorld(s.id, worldId);
      await goto(`/session?id=${encodeURIComponent(s.id)}`);
    } catch (err) {
      error = message(err);
      busy = false;
    }
  }

  /** A setup saved on the Connect card: bind it to Chat and re-read the status. */
  async function connected(s: ModelSetup) {
    connecting = false;
    try {
      await laneBind('chat', s.id);
      modelMissing = !(await llmStatus()).chat.configured;
    } catch (err) {
      error = message(err);
    }
  }

  function onKey(e: KeyboardEvent) {
    // While the Connect card is open, Escape belongs to it: its Cancel is the only way out.
    if (e.key === 'Escape' && !connecting) onclose();
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="scrim" role="presentation" onclick={onclose}></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="ns-title">
<form class="body" onsubmit={begin}>
  <h2 id="ns-title">New session</h2>

  <div class="cast">
    {#each cast as c (c.id)}
      <span class="member"><Portrait card={c} size={34} /> {c.name}</span>
    {/each}
  </div>

  <div class="dlg-limits"><span class="k-label">On the table</span><Limits {holds} compact /></div>
    <fieldset>
    <legend class="k-label">Opening scene</legend>
    <div class="scenes">
      {#each scenes as s (s.key)}
        <label class="scene" class:on={choice === s.key}>
          <input aria-label="Opening scene: {cast.length > 1 ? `${s.who} · ` : ''}{s.label}" type="radio" name="scene" value={s.key} bind:group={choice} />
          <span class="scene-head">{cast.length > 1 ? `${s.who} · ` : ''}{s.label}</span>
          <span class="scene-text">{preview(s.text, s.who)}</span>
        </label>
      {/each}
      <label class="scene" class:on={choice === 'none'}>
        <input aria-label="Opening scene: No opener" type="radio" name="scene" value="none" bind:group={choice} />
        <span class="scene-head">No opener</span>
        <span class="scene-text">Start with an empty page and say the first line yourself.</span>
      </label>
    </div>
  </fieldset>

  <div class="you">
    <span class="k-label">You're playing as</span>
    {#if players.length}
      <select bind:value={playAs} aria-label="Play as one of your characters">
        <option value="">Just a name</option>
        {#each players as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
      </select>
    {/if}
    {#if pc}
      <span class="as-pc"><Portrait card={pc} size={30} /> {pc.name}, one of your characters. The cast will know who they are.</span>
    {:else}
      <!-- svelte-ignore a11y_autofocus -->
      <input bind:value={userName} placeholder="You" maxlength="60" autofocus aria-label="Your name" />
    {/if}
  </div>

  {#if worlds.length}
    <div class="you">
      <span class="k-label">Played in a world</span>
      <select bind:value={worldId} aria-label="Play this story in a world">
        <option value="">No world</option>
        {#each worlds as w (w.id)}<option value={w.id}>{w.name || 'Untitled world'}</option>{/each}
      </select>
      {#if worldId}<span class="as-pc">The cast knows its center and what comes up from it. The story reads the world as it stands now.</span>{/if}
    </div>
  {/if}

  {#if modelMissing}
    <div class="note">
      <p>No model is connected yet. You can start the session, but replies need one.</p>
      <button aria-label="Connect a model" type="button" class="k-primary connect-btn" onclick={() => (connecting = true)}>Connect a model</button>
    </div>
  {/if}
  {#if error}<p class="error">✕ {error}</p>{/if}

  <div class="actions">
    <button aria-label="Cancel the new session" type="button" class="k-outline cancel" onclick={onclose}>Cancel</button>
    <button aria-label="Begin the session" type="submit" class="k-primary begin" disabled={busy}>{busy ? 'Starting…' : 'Begin'}</button>
  </div>
</form>
</div>

{#if connecting}
  <ConnectOverlay lead={connectLead(cast.map((c) => c.name))} ondone={connected} oncancel={() => (connecting = false)} />
{/if}

<style>
  .scrim {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.35);
    z-index: 40;
  }
  .dialog {
    position: fixed;
    z-index: 41;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(620px, calc(100vw - 32px));
    max-height: calc(100vh - 48px);
    overflow: auto;
    background: var(--panel);
    border: 1.5px solid var(--edge);
    border-radius: var(--r-panel);
    padding: 22px 24px;
    box-shadow: 0 20px 50px rgba(0, 0, 0, 0.25);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  h2 {
    margin: 0;
    font-family: var(--prose);
    font-weight: 500;
    font-size: 22px;
  }
  .cast {
    display: flex;
    flex-wrap: wrap;
    gap: 14px;
  }
  .member {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 700;
  }
  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .scenes {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 320px;
    overflow: auto;
    padding: 2px;
  }
  .scene {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 2px 10px;
    padding: 10px 12px;
    border: 1.5px solid var(--line);
    border-radius: var(--r-card);
    cursor: pointer;
    background: var(--raise);
  }
  .scene.on {
    border-color: var(--pc);
  }
  .scene input {
    grid-row: span 2;
    margin-top: 3px;
    accent-color: var(--pc);
  }
  .scene-head {
    font-weight: 700;
    font-size: 13px;
  }
  .scene-text {
    font-family: var(--prose);
    font-size: 14px;
    color: var(--ink2);
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .you {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .you select {
    height: 38px;
    padding: 0 12px;
    border-radius: 10px;
    border: 1.5px solid var(--edge);
    background: var(--raise);
    color: var(--ink);
    font: inherit;
    max-width: 280px;
  }
  .as-pc {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13.5px;
    color: var(--ink2);
  }
  .you input {
    height: 38px;
    padding: 0 12px;
    border-radius: 10px;
    border: 1.5px solid var(--edge);
    background: var(--raise);
    color: var(--ink);
    font: inherit;
    max-width: 280px;
  }
  .note {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px 14px;
    font-size: 13px;
    color: var(--ink2);
    border-left: 3px solid var(--kyma);
    padding: 4px 10px;
  }
  .note p {
    margin: 0;
  }
  .connect-btn {
    padding: 7px 14px;
    font-size: 13.5px;
  }
  .error {
    margin: 0;
    color: var(--hostile);
    font-size: 13px;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
  }
  .cancel,
  .begin {
    padding: 8px 18px;
    font-size: 14px;
  }
  .begin:disabled {
    opacity: 0.6;
    cursor: default;
  }
  .dlg-limits {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-bottom: 10px;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
  }
</style>
