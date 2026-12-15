<script lang="ts">
  // Shell for the new Kyma surfaces (Launch, Play, Create). Older GM-companion
  // routes (/worlds, /playground, /vtt) keep their own layout during the pivot.
  import '$lib/kyma/styles/fonts';
  import '$lib/kyma/styles/tokens.css';
  import '$lib/kyma/styles/base.css';
  import { onMount } from 'svelte';
  import { prefs } from '$lib/kyma/prefs.svelte';
  import { bootGuiScenario } from '$lib/kyma/gui-scenario';

  const { children } = $props();

  // KYMA_GUI_SCENARIO: open on the screen the computer-use lane asked for.
  onMount(() => {
    void bootGuiScenario();
  });
</script>

<div
  class="kyma-app"
  data-skin={prefs.skin === 'dark' ? 'graphite' : 'paper'}
  data-text={prefs.textSize}
  data-measure={prefs.measure}
  data-voices={prefs.voices}
>
  {@render children()}
</div>
