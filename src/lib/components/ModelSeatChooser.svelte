<script lang="ts">
  import { onMount } from 'svelte';
  import { getModelSeats, setModelSeat } from '$lib/tauri';
  import type { SeatListing } from '$lib/tauri';

  // ST-style chat-selector (design §2.5, intent 2): one dropdown bound to
  // the optional seat registry (KYMA_REGISTRY_URL) through Rust. Registry is truth — rows,
  // labels, and live status arrive from the registry listing; nothing here
  // hardcodes a seat list. Greyed rows are down-but-selectable (exit-B:
  // flagged, never removed); an unreachable registry degrades to a single
  // flagged default-lane row — never a crash, never a fake green.
  export let sessionId: string | null = null;

  let listing: SeatListing | null = null;
  let selectedPort = ''; // '' = registry default (auto)
  let loading = true;

  function storageKey(): string {
    return `kyma:model-seat:${sessionId ?? 'global'}`;
  }

  function applyListing(l: SeatListing): void {
    listing = l;
    selectedPort = l.selected_port === null ? '' : String(l.selected_port);
    loading = false;
  }

  async function choose(): Promise<void> {
    const port = selectedPort === '' ? null : Number(selectedPort);
    applyListing(await setModelSeat(port));
    if (typeof localStorage !== 'undefined') {
      // per-session persistence (§2.5): this chat keeps its own pick
      localStorage.setItem(storageKey(), selectedPort);
    }
  }

  onMount(() => {
    const stored =
      typeof localStorage !== 'undefined'
        ? localStorage.getItem(storageKey())
        : null;
    const port = stored === null || stored === '' ? null : Number(stored);
    if (port !== null && Number.isFinite(port)) {
      // re-apply this session's stored pick, then registry has the last say
      void setModelSeat(port).then(applyListing);
    } else {
      void getModelSeats().then(applyListing);
    }
  });
</script>

<div
  class="seat-chooser"
  class:degraded={listing !== null && !listing.registry_reachable}
>
  <label class="seat-label" for="seat-select">model</label>
  <select id="seat-select" bind:value={selectedPort} onchange={choose} disabled={loading}>
    <option value="">registry default</option>
    {#if listing}
      {#each listing.seats as seat (seat.port)}
        <option value={String(seat.port)} class:greyed={seat.greyed}>
          {seat.label}{seat.greyed ? ' — down (selectable)' : ''}
        </option>
      {/each}
    {/if}
  </select>
  {#if listing && !listing.registry_reachable}
    <span class="seat-status">{listing.status}</span>
  {:else if listing}
    <span class="seat-status">{listing.reality ?? 'registry up'}</span>
  {/if}
</div>

<style>
  .seat-chooser {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .seat-label {
    font-size: 0.75rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: #888890;
  }
  select {
    background: #1b1b20;
    color: #e8e8ea;
    border: 1px solid #3a3a42;
    border-radius: 6px;
    padding: 4px 8px;
    font-size: 0.8rem;
    max-width: 260px;
  }
  .greyed {
    color: #77777f;
  }
  .seat-status {
    font-size: 0.72rem;
    color: #9a9aa4;
  }
  .degraded select {
    border-color: #b7791f;
  }
  .degraded .seat-status {
    color: #d69e2e;
  }
</style>
