<script lang="ts">
  // Settings > Content > Plugins: the Images plugin's backend. A plugin lives
  // outside the engine; this only says where pictures are drawn. "Test backend"
  // draws colour blocks with no model, to try the flow. A ComfyUI address that
  // is not on this computer needs a one-time OK before anything is sent to it.
  import { onMount } from 'svelte';
  import { slotAck, slotGet, slotRaise, slotSave, slotValidate, words, type SlotView } from '$lib/kyma/render';

  let view = $state<SlotView | null>(null);
  let kind = $state<'stub' | 'comfyui'>('stub');
  let url = $state('http://127.0.0.1:8188');
  let checkpoint = $state('');
  let raisable = $state(false);
  let err = $state('');
  let busy = $state(false);

  function adopt(v: SlotView) {
    view = v;
    if (v.slot) {
      kind = v.slot.kind;
      url = v.slot.url || url;
      checkpoint = v.slot.checkpoint;
      raisable = v.slot.raisable;
    }
  }
  async function run(f: () => Promise<SlotView | void>) {
    err = '';
    busy = true;
    try {
      const v = await f();
      if (v) adopt(v);
      else adopt(await slotGet());
    } catch (e) {
      err = words(e);
    } finally {
      busy = false;
    }
  }
  onMount(() => run(slotGet));
</script>

<section class="images" aria-label="Images plugin">
  <p class="lead">{view?.plugin.about ?? 'Makes pictures from what Kyma recorded. What it makes comes back as input, the way a file you add would.'}</p>
  {#if view}<p class="small" role="status">{view.status}</p>{/if}
  {#if err}<p class="small warn" role="alert">{err}</p>{/if}
  <div class="form">
    <label>Backend
      <select bind:value={kind} aria-label="Image backend">
        <option value="stub">Test backend (colour blocks, no model)</option>
        <option value="comfyui">ComfyUI</option>
      </select>
    </label>
    {#if kind === 'comfyui'}
      <label>Address <input type="text" bind:value={url} aria-label="ComfyUI address" /></label>
      <label>Checkpoint <input type="text" bind:value={checkpoint} aria-label="Checkpoint name" placeholder="the model file ComfyUI should load" /></label>
      <label class="row"><input type="checkbox" bind:checked={raisable} aria-label="Kyma may start it when it is not running" /> Kyma may start it when it is not running</label>
    {/if}
  </div>
  <div class="actions">
    <button type="button" class="btn" aria-label="Save the image backend" disabled={busy} onclick={() => run(() => slotSave(kind, url, raisable, checkpoint))}>Save</button>
    {#if kind === 'comfyui'}
      <button type="button" class="btn" aria-label="Check the connection" disabled={busy || !view?.slot} onclick={() => run(slotValidate)}>Check the connection</button>
      <button type="button" class="btn" aria-label="Allow sending pictures' text to this address" disabled={busy || !view?.slot} onclick={() => run(slotAck)}>This address is OK to send to</button>
      {#if view?.validation?.state === 'down-but-raisable'}
        <button type="button" class="btn" aria-label="Start it" disabled={busy} onclick={() => run(() => slotRaise())}>Start it</button>
      {/if}
    {/if}
  </div>
  <p class="small">Nothing is sent to an address that is not on this computer until you say so above. Adult content details are never sent, whatever the settings.</p>
</section>

<style>
  .images { display: flex; flex-direction: column; gap: 10px; }
  .lead { margin: 0; color: var(--ink2); font-size: 14px; line-height: 1.5; }
  .small { margin: 0; font-size: 13px; overflow-wrap: anywhere; }
  .warn { color: var(--hostile); }
  .form { display: flex; flex-direction: column; gap: 8px; max-width: 460px; }
  label { display: flex; flex-direction: column; gap: 3px; font-size: 13px; color: var(--ink2); }
  label.row { flex-direction: row; align-items: center; gap: 8px; }
  input[type='text'], select { padding: 5px 8px; border: 1px solid var(--edge); border-radius: 6px; background: var(--raise); color: var(--ink); font: inherit; }
  .actions { display: flex; flex-wrap: wrap; gap: 8px; }
  .btn { padding: 5px 12px; border: 1px solid var(--edge); border-radius: 6px; background: none; cursor: pointer; color: inherit; font-size: 13px; }
  .btn:disabled { opacity: 0.5; cursor: default; }
</style>
