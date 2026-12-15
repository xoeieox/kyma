<script lang="ts">
  import { onMount } from "svelte";

  const { children } = $props();

  // Dev-only UI annotator (agent-ui-annotation). Enabled with VITE_ANNOTATOR=1
  // when starting the dev server; the dynamic import below is guarded by a
  // literal import.meta.env.DEV check so it is dead-code-eliminated from
  // production builds.
  const annotatorEnabled =
    import.meta.env.DEV && import.meta.env.VITE_ANNOTATOR === "1";

  let Annotator = $state<any>(null); // eslint-disable-line @typescript-eslint/no-explicit-any
  let annotatorInstance = $state<any>(null); // eslint-disable-line @typescript-eslint/no-explicit-any

  onMount(async () => {
    if (import.meta.env.DEV && import.meta.env.VITE_ANNOTATOR === "1") {
      const mod = await import("agent-ui-annotation/svelte");
      Annotator = mod.AgentUIAnnotation;
    }
  });

  $effect(() => {
    if (annotatorInstance) {
      // Dev-only test/debug handle (never present in production builds).
      (window as any).__annotator = annotatorInstance;
    }
  });
</script>

{@render children()}

{#if annotatorEnabled && Annotator}
  <Annotator
    bind:this={annotatorInstance}
    theme="auto"
    outputLevel="forensic"
    onAnnotationCreate={(a: unknown) =>
      console.log("[annotator] create:", JSON.stringify(a))}
    onCopy={(content: string, level: string) =>
      console.log(`[annotator] copy (${level}):\n${content}`)}
  />
{/if}
