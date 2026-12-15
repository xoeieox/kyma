// Tauri doesn't have a Node.js server to do proper SSR
// so we use adapter-static with a fallback to index.html to put the site in SPA mode
// See: https://svelte.dev/docs/kit/single-page-apps
// See: https://v2.tauri.app/start/frontend/sveltekit/ for more info
import { initDrafts } from '$lib/kyma/drafts';

export const ssr = false;

// Unsent text in any box is read once, before the first screen draws.
export const load = async () => {
  await initDrafts();
  return {};
};
