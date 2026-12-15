<script lang="ts">
  // Something to watch while the engine and the model work (Erah, 10-15):
  // a d20 tumbling through random faces until the real result lands in the
  // log. The faces are only for show; the engine's die is seeded elsewhere.
  import { onDestroy } from 'svelte';

  const { label }: { label: string } = $props();

  const still = typeof matchMedia !== 'undefined' && matchMedia('(prefers-reduced-motion: reduce)').matches;
  let face = $state(20);
  const timer = still ? undefined : setInterval(() => (face = 1 + Math.floor(Math.random() * 20)), 90);
  onDestroy(() => clearInterval(timer));
</script>

<div class="rolling" role="status" aria-live="polite">
  <span class="die" class:still aria-hidden="true">
    <svg viewBox="0 0 40 40" width="38" height="38">
      <polygon points="20,2 36,11 36,29 20,38 4,29 4,11" />
      <polyline points="20,2 12,24 28,24 20,2" />
      <polyline points="4,11 12,24 4,29" />
      <polyline points="36,11 28,24 36,29" />
      <polyline points="12,24 20,38 28,24" />
    </svg>
    <b>{still ? '?' : face}</b>
  </span>
  <span class="label">{label}<span class="dots"><i>.</i><i>.</i><i>.</i></span></span>
</div>

<style>
  .rolling {
    display: flex;
    align-items: center;
    gap: 12px;
    font: 12px var(--mono);
    color: var(--muted);
    padding: 4px 0;
  }
  .die {
    position: relative;
    width: 38px;
    height: 38px;
    display: grid;
    place-items: center;
  }
  .die svg {
    animation: tumble 0.9s var(--ease-settle) infinite;
  }
  .die.still svg {
    animation: none;
  }
  svg {
    position: absolute;
    inset: 0;
    fill: var(--raise);
    stroke: var(--edge);
    stroke-width: 1.3;
    stroke-linejoin: round;
  }
  polyline {
    fill: none;
    opacity: 0.55;
  }
  b {
    position: relative;
    font: 700 12px var(--mono);
    color: var(--ink);
    margin-top: 6px;
  }
  .dots i {
    font-style: normal;
    animation: blink 1.2s infinite;
  }
  .dots i:nth-child(2) {
    animation-delay: 0.2s;
  }
  .dots i:nth-child(3) {
    animation-delay: 0.4s;
  }
  @keyframes tumble {
    0% {
      transform: rotate(0deg) translateY(0);
    }
    30% {
      transform: rotate(140deg) translateY(-3px);
    }
    60% {
      transform: rotate(250deg) translateY(1px);
    }
    100% {
      transform: rotate(360deg) translateY(0);
    }
  }
  @keyframes blink {
    0%,
    100% {
      opacity: 0.2;
    }
    50% {
      opacity: 1;
    }
  }
</style>
