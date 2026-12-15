<script lang="ts">
  // Share (slice 8): one button beside the provenance line of a character, bundle or world. It
  // shows what would be sent before anything is: the kind, the label, and, if this is a copy you
  // took, that it goes out as a changed version of that work, with what changed and how it came
  // about (played in a session, or edited by hand). Then you press Share. What the node answers
  // is shown as it came, a refusal included; a fork the node cannot say yes to is not sent, and
  // the words say why.
  import { communityPreview, communityShare, words, type Preview, type ShareOut } from '$lib/kyma/seams';

  interface Props {
    kind: 'character' | 'bundle' | 'world';
    id: string;
    /** Bump the provenance line after a send. */
    onsent?: () => void;
  }
  let { kind, id, onsent }: Props = $props();

  let open = $state(false);
  let prev = $state<Preview | null>(null);
  let out = $state<ShareOut | null>(null);
  let err = $state('');
  let busy = $state(false);

  async function look() {
    open = true;
    out = null;
    err = '';
    prev = null;
    try {
      prev = await communityPreview(kind, id);
    } catch (e) {
      err = words(e);
    }
  }
  async function send() {
    busy = true;
    err = '';
    try {
      out = await communityShare(kind, id);
      onsent?.();
    } catch (e) {
      err = words(e);
    } finally {
      busy = false;
    }
  }
</script>

<span class="share">
  <button type="button" class="k-outline b" onclick={look} aria-label="Share this {kind} with the community" disabled={open && !out && !err}>Share…</button>
  {#if open}
    <div class="panel" role="group" aria-label="Share this {kind}">
      {#if err}
        <p class="bad">{err}</p>
      {:else if !prev}
        <p class="muted">Reading what would be sent…</p>
      {:else if out}
        {#if out.node.includes('test fork')}<p class="tf" data-test-fork>{out.node}</p>{/if}
        {#if out.state === 'shared' && out.outcome}
          <p class="ok">Shared as a {out.outcome.wire_kind}: receipt {out.outcome.receipt}{out.outcome.creator_verified ? ', creator verified' : ', creator NOT verified'}{out.outcome.duplicate ? ' (the node already had exactly this)' : ''}.</p>
        {:else if out.state === 'refused' && out.outcome}
          <p class="bad">Refused by the node: {out.outcome.http} {out.outcome.code} — {out.outcome.words}</p>
          <p class="muted">Nothing was stored. Kyma did not relabel it to get past the gate.</p>
        {:else if out.state === 'blocked'}
          <p class="bad">{out.blocked}</p>
        {/if}
        <button type="button" class="k-outline b" aria-label="Close" onclick={() => (open = false)}>Close</button>
      {:else}
        <p>
          <b>{prev.label}</b> goes out as a <b>{prev.kind}</b>
          {#if prev.fork}, a <b>changed version</b> of what you took from {prev.taken_from}{/if}.
        </p>
        {#if prev.fork}
          <p class="small">
            {prev.delta ?? ''}. {prev.origin === 'played' ? `It changed through play (${prev.session_ref}).` : 'You changed it by hand.'}
            Publishing a fork asks the node first; if it cannot say yes, nothing is sent.
          </p>
          {#if prev.changes.length}
            <ul class="small ch">
              {#each prev.changes.slice(0, 8) as c}
                <li><code>{c.path}</code>: {JSON.stringify(c.before)} → {JSON.stringify(c.after)}</li>
              {/each}
            </ul>
          {/if}
        {:else}
          <p class="small">It is yours, so Kyma asks the node nothing first. Making something does not publish it; this button does.</p>
        {/if}
        <button type="button" class="k-primary b" aria-label="Share or publish" onclick={send} disabled={busy}>{busy ? 'Sending…' : prev.fork ? 'Publish my version' : 'Share'}</button>
        <button type="button" class="k-outline b" aria-label="Cancel" onclick={() => (open = false)}>Cancel</button>
      {/if}
    </div>
  {/if}
</span>

<style>
  .share { display: inline-block; }
  .b { padding: 4px 12px; font-size: 12.5px; margin-right: 6px; }
  .b:disabled { opacity: 0.5; }
  .panel { margin-top: 6px; padding: 8px 10px; border: 1px solid var(--line); border-radius: 8px; background: var(--panel); font-size: 13px; max-width: 520px; }
  .panel p { margin: 0 0 6px; }
  .small { font-size: 12px; color: var(--ink2); }
  .muted { color: var(--muted); }
  .ok { color: var(--kyma); }
  .bad { color: var(--hostile); }
  .tf { font-weight: 700; color: var(--hostile); }
  .ch { margin: 0 0 6px; padding-left: 16px; }
  code { font-size: 11.5px; }
</style>
