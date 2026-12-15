// Dev-only iframe annotator (landing 2026-10-08).
//
// Injected as a type=module script into the same-origin /vtt iframe by
// src/routes/vtt/+page.svelte when the dev server runs with
// VITE_ANNOTATOR=1. It executes in the iframe realm, so the toolbar,
// listeners, popups and custom elements all belong to the recovered VTT
// document itself: clicks on elements inside the VTT produce real
// annotations (selector/rect/text; the recovered app is a single vanilla
// file, so no file:line is expected -- the file is one, resolvable).
//
// Never imported from app code: only referenced (inside a literal
// import.meta.env.DEV guard) as a dev-server URL string, so it is absent
// from production builds (verified by the leak scan).
import { mount } from "svelte";
import { AgentUIAnnotation } from "agent-ui-annotation/svelte";

const w = /** @type {any} */ (window); // eslint-disable-line @typescript-eslint/no-explicit-any

if (w.__annotatorInFrame) {
  throw new Error("kyma-annotator: already mounted in frame");
}

/** @type {unknown[]} */
const events = [];

// Mount into a private host element attached to <html> (not <body>) so a
// re-render of the recovered app body cannot clobber the toolbar.
const host = document.createElement("div");
host.setAttribute("data-kyma-annotator-host", "1");
document.documentElement.appendChild(host);

const instance = mount(AgentUIAnnotation, {
  target: host,
  props: {
    theme: "auto",
    outputLevel: "forensic",
    onAnnotationCreate: (/** @type {unknown} */ a) => {
      events.push(a);
      console.log("[annotator:iframe] create:", JSON.stringify(a));
    },
    onCopy: (/** @type {string} */ content, /** @type {string} */ level) =>
      console.log("[annotator:iframe] copy (" + level + "):\\n" + content),
  },
});

w.__annotatorInFrame = instance;
w.__annotatorInFrameEvents = events;
console.log("[annotator:iframe] mounted");
