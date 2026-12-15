<script lang="ts">
  // The highlight bar: appears over words selected in the log. Keeping is
  // a choice of what the words become (a clue, a liked line, a note, or a
  // canon fact). It goes away on the next press in the log. The buttons
  // take mousedown without moving focus, so the selection survives the click.

  interface Props {
    /** The selection's box, in the coordinates of the log's positioned box. */
    rect: { left: number; top: number; width: number; height: number };
    /** Sandbox records nothing, so "as canon" is hidden. */
    sandbox: boolean;
    onpick: (kind: 'clue' | 'liked' | 'note' | 'canon') => void;
  }

  let { rect, sandbox, onpick }: Props = $props();

  /** Keep the selection: the press must not move focus or clear the words. */
  const hold = (e: MouseEvent) => e.preventDefault();
</script>

<div
  class="bar"
  role="group"
  aria-label="Keep these words"
  style="left: {rect.left + rect.width / 2}px; top: {rect.top}px;"
>
  <button aria-label="Mark as a clue" type="button" onmousedown={hold} onclick={() => onpick('clue')}>? clue</button>
  <button aria-label="Mark as liked" type="button" onmousedown={hold} onclick={() => onpick('liked')}>♡ liked</button>
  <button aria-label="Add a note" type="button" onmousedown={hold} onclick={() => onpick('note')}>✎ note</button>
  {#if !sandbox}
    <span class="rule" aria-hidden="true"></span>
    <button aria-label="Record as canon" type="button" onmousedown={hold} onclick={() => onpick('canon')}>as canon</button>
  {/if}
</div>

<style>
  .bar {
    position: absolute;
    z-index: 26;
    transform: translate(-50%, calc(-100% - 8px));
    display: flex;
    align-items: stretch;
    gap: 2px;
    padding: 3px;
    background: var(--ink);
    color: var(--bg);
    border-radius: 10px;
    box-shadow: 0 8px 22px var(--shadow);
    font: 700 12.5px var(--ui);
    white-space: nowrap;
    animation: bar-in 120ms ease-out;
  }
  button {
    padding: 5px 11px;
    border-radius: 7px;
    font: inherit;
    color: inherit;
    background: transparent;
  }
  button:hover {
    background: color-mix(in srgb, var(--bg) 14%, transparent);
  }
  button:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .rule {
    width: 1px;
    margin: 4px 3px;
    background: var(--muted);
  }
  @keyframes bar-in {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .bar {
      animation: none;
    }
  }
</style>
