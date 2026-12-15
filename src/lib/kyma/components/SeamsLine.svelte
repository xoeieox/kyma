<script lang="ts">
  // The provenance line (slice 7): one sentence under a card, bundle, world or session row that
  // says where it stands with Seams. Four states: local only, deposited (verified, receipt),
  // refused (the node's own code and words), not checked. It reads the ledger; it asks the node
  // nothing. "Lineage" opens the one screen that sets Kyma's chain beside what the node holds.
  import { seamsLines, type Line } from '$lib/kyma/seams';

  interface Props {
    kind: 'character' | 'bundle' | 'world' | 'session';
    id: string;
    /** Bump to read again after a send. */
    nonce?: number;
    /** Hide the lineage link (on the lineage screen itself). */
    bare?: boolean;
    /** A span, for use inside a button or a line of text. */
    inline?: boolean;
  }
  let { kind, id, nonce = 0, bare = false, inline = false }: Props = $props();

  let line = $state<Line | null>(null);
  $effect(() => {
    nonce;
    seamsLines([{ kind, id }])
      .then((r) => (line = r[0] ?? null))
      .catch(() => (line = null));
  });
  const href = $derived(`/lineage?kind=${encodeURIComponent(kind)}&id=${encodeURIComponent(id)}`);
</script>

{#if line && inline}
  <span class="prov inline {line.state}" title={line.detail} data-seams-state={line.state}>
    <span class="dot" aria-hidden="true"></span>
    <span class="t">{line.text}</span>
  </span>
{:else if line}
  <p class="prov {line.state}" title={line.detail} data-seams-state={line.state}>
    <span class="dot" aria-hidden="true"></span>
    <span class="t">{line.text}</span>
    {#if !bare}<a href={href} aria-label="Lineage of this {kind} beside what Seams holds">Lineage</a>{/if}
  </p>
  {#if line.taken}<p class="prov taken" data-seams-taken>{line.taken}</p>{/if}
{/if}

<style>
  .prov { margin: 4px 0 0; display: flex; align-items: baseline; gap: 6px; flex-wrap: wrap; font-size: 12px; color: var(--ink2); line-height: 1.4; }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: var(--muted); display: inline-block; flex: none; transform: translateY(-1px); }
  .deposited .dot { background: var(--kyma); }
  .refused .dot { background: var(--hostile); }
  .notchecked .dot { background: transparent; border: 1.5px solid var(--muted); }
  .local .dot { background: transparent; border: 1.5px solid var(--ink2); }
  .refused .t { color: var(--hostile); }
  .prov.taken { margin-top: 2px; color: var(--ink2); font-style: italic; }
  .prov.inline { display: flex; margin: 2px 0 0; }
  a { font-size: 12px; text-decoration: underline; }
</style>
