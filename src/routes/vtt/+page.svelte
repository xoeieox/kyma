<script lang="ts">
  // Dev-only surface: serves the recovered Kyma design-pass (VTT) inside the
  // dev shell so the annotator toolbar can mount on it. The files under
  // dev/vtt/ are served by the `vtt-dev-surface` middleware in vite.config.js
  // and are never part of the production build.
  const dev = import.meta.env.DEV;

  /**
   * Dev-only, iframe-aware mounting (landing 2026-10-08): with
   * VITE_ANNOTATOR=1, inject a module script into the same-origin VTT
   * iframe so a second annotator instance mounts INSIDE the iframe
   * document (see src/lib/dev/annotator-iframe-inject.js). The literal
   * import.meta.env.DEV guard lets the production build dead-code-eliminate
   * the whole injection.
   */
  function injectIframeAnnotator(e: Event) {
    if (import.meta.env.DEV && import.meta.env.VITE_ANNOTATOR === "1") {
      const iframe = e.currentTarget as HTMLIFrameElement;
      const doc = iframe.contentDocument;
      const win = iframe.contentWindow as
        | (Window & { __annotatorInFrame?: unknown })
        | null;
      if (!doc || !win || win.__annotatorInFrame) return;
      if (doc.getElementById("__kyma-annotator-inject")) return;
      const script = doc.createElement("script");
      script.id = "__kyma-annotator-inject";
      script.type = "module";
      script.src = "/src/lib/dev/annotator-iframe-inject.js";
      doc.head.appendChild(script);
    }
  }
</script>

{#if dev}
  <div class="vtt-wrap">
    <iframe
      title="Recovered Kyma design-pass (VTT)"
      src="/dev-vtt/kyma-table-recovered.dc.html"
      onload={injectIframeAnnotator}
    ></iframe>
  </div>
{:else}
  <p>Not found.</p>
{/if}

<style>
  .vtt-wrap {
    position: fixed;
    inset: 0;
    background: #0b0b10;
  }
  iframe {
    width: 100%;
    height: 100%;
    border: 0;
  }
</style>
