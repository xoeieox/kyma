<script lang="ts">
  // The character's "Linked agent" group in the Reader (D-313, R6): where
  // this version differs from what its agent compiled, whether Kyma edits
  // carry over the next recompile, and what the character is left holding.
  // The held state shows for any character; the rest only for an agent's.
  import * as create from '$lib/kyma/create/api';
  import type { CardView } from '$lib/kyma/library';

  const { card }: { card: CardView } = $props();

  let carry = $state<create.CarryOver | null>(null);
  let held = $state<create.Held | null>(null);
  let holdOpen = $state(false);
  let holdText = $state('');
  let err = $state('');

  $effect(() => {
    const id = card.id;
    const agent = card.agent_source?.agent_id ?? null;
    if (!create.isTauri()) return;
    create.held(id).then((h) => (held = h)).catch(() => (held = null));
    if (agent) create.carryGet(agent).then((c) => (carry = c)).catch(() => (carry = null));
  });

  const choice = $derived(carry === null ? 'default' : carry.own === null ? 'default' : carry.own ? 'on' : 'off');

  async function setCarry(v: string) {
    const agent = card.agent_source?.agent_id;
    if (!agent) return;
    try {
      await create.carrySet(agent, v === 'default' ? null : v === 'on');
      carry = await create.carryGet(agent);
    } catch (e) {
      err = `✕ ${e}`;
    }
  }
  async function saveHold(e: SubmitEvent) {
    e.preventDefault();
    try {
      held = await create.hold(card.id, holdText);
      holdOpen = false;
      err = '';
    } catch (x) {
      err = `✕ ${x}`;
    }
  }
  async function releaseIt() {
    try {
      await create.release(card.id);
      held = null;
    } catch (x) {
      err = `✕ ${x}`;
    }
  }
</script>

{#if card.agent_source || held}
  <section class="linked" aria-label="Linked agent">
    {#if card.agent_source}
      <span class="k-label">Linked agent</span>
      <p class="line">
        Compiled by <b>{card.agent_source.agent_id}</b>, rev {card.agent_source.rev}{card.agent_source.compiler ? `, with ${card.agent_source.compiler}${card.agent_source.compiler_version ? ` ${card.agent_source.compiler_version}` : ''}` : ''}.
      </p>
      {#if card.diverged?.length}
        <p class="line diverged">Differs from {card.name}'s source in Kyma: {card.diverged.join('; ')}.</p>
      {:else}
        <p class="line">The same as {card.name}'s source.</p>
      {/if}
      <label class="line">
        When the agent sends a new version, my edits in Kyma
        <select aria-label="Carry Kyma edits over a recompile" value={choice} onchange={(e) => setCarry(e.currentTarget.value)}>
          <option value="default">follow Settings ({carry?.default ? 'carry over' : 'stay in history'})</option>
          <option value="on">carry over on top</option>
          <option value="off">stay in history</option>
        </select>
      </label>
    {/if}
    <span class="k-label">Held</span>
    {#if held}
      <p class="line held">“{held.text}” <span class="src">({held.source === 'card' ? `from ${card.name}'s agent` : held.source === 'player' ? 'set by you' : held.source})</span></p>
      <button class="k-outline small" aria-label="Release what {card.name} is holding" onclick={releaseIt}>Release</button>
    {:else}
      <p class="line">Holding nothing.</p>
    {/if}
    {#if holdOpen}
      <form onsubmit={saveHold}>
        <input aria-label="What {card.name} is left holding" bind:value={holdText} placeholder="Mending the net at the rail, still thinking about the letter." />
        <button class="k-outline small" type="submit" aria-label="Save what {card.name} is holding">Hold</button>
        <button class="k-outline small" type="button" aria-label="Cancel the hold" onclick={() => (holdOpen = false)}>Cancel</button>
      </form>
    {:else}
      <button class="k-outline small" aria-label="Leave {card.name} holding a state" onclick={() => ((holdOpen = true), (holdText = held?.text ?? ''))}>Leave holding…</button>
    {/if}
    {#if err}<p class="line err" role="status">{err}</p>{/if}
  </section>
{/if}

<style>
  .linked {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 12px 0;
  }
  .line {
    font-size: 14px;
    color: var(--ink2);
    margin: 0;
  }
  .diverged,
  .held {
    color: var(--ink);
  }
  .src {
    color: var(--ink2);
    font-size: 13px;
  }
  .err {
    color: var(--danger, #b00);
  }
  form {
    display: flex;
    gap: 6px;
  }
  form input {
    flex: 1;
  }
  .small {
    align-self: flex-start;
    font-size: 13px;
    padding: 2px 10px;
  }
</style>
