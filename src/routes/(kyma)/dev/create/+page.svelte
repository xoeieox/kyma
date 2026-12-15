<script lang="ts">
  // /dev/create: the Create screens on the design handoff's fixtures (Maud,
  // Lenore), for screenshot parity with design_handoff_kyma_create. Nothing
  // here reads or writes your library.
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import { setPref, prefs } from '$lib/kyma/prefs.svelte';
</script>

<TopBar active="create" crumb="· dev fixtures" />
<main class="dev">
  <h1>Create fixtures</h1>
  <p>Screens on the handoff’s placeholder content. Skin: <b>{prefs.skin === 'dark' ? 'Graphite' : 'Paper'}</b>
    <button aria-label="Switch the skin" class="k-outline" onclick={() => setPref('skin', prefs.skin === 'dark' ? 'light' : 'dark')}>Switch</button></p>
  <ul>
    <li><a aria-label="Front page" href="/create">Front page</a> (live library; type to see results)</li>
    <li><a aria-label="Workbench, by hand: Maud" href="/create/workbench?fixture=maud">Workbench, By hand · Maud</a> (frame 1h)</li>
    <li><a aria-label="Import check: Lenore" href="/create/import?fixture=lenore">Import check · Lenore</a> (frame 1i)</li>
  </ul>
</main>

<style>
  .dev {
    padding: 32px 40px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    font-size: 15px;
  }
  h1 {
    margin: 0;
    font: 400 30px var(--prose);
  }
  p {
    margin: 0;
    display: flex;
    gap: 10px;
    align-items: center;
  }
  button {
    padding: 4px 10px !important;
    font-size: 13px;
  }
  ul {
    margin: 0;
    padding-left: 20px;
    line-height: 1.9;
  }
</style>
