<script lang="ts">
  // The Connect card (handoff screen 3). One form for the first-run Connect,
  // "Add a setup" and Edit in Settings. Test checks what is on the form and
  // saves nothing: the backend tries the form's contents, taking the saved key
  // for the setup being edited when the form's key is blank. Save stays gated
  // on a passing test of the current contents, then creates or updates. The key
  // goes to the OS credential store through the backend, and this form keeps it
  // only while it is open.
  import { onMount, untrack } from 'svelte';
  import KymaNote from './KymaNote.svelte';
  import Seg from './Seg.svelte';
  import {
    llmStatus,
    message,
    setupCreate,
    setupTry,
    setupUpdate,
    type ModelSetup,
    type SetupInput
  } from '$lib/kyma/chat';

  const {
    setup = null,
    lead = '',
    doneLabel = 'Save',
    ondone,
    oncancel
  }: {
    /** The saved setup being edited; null for a new one. */
    setup?: ModelSetup | null;
    /** The Kyma line above the card. Without it the card gets a plain title. */
    lead?: string;
    /** Label of the primary button. */
    doneLabel?: string;
    ondone: (setup: ModelSetup) => void;
    oncancel: () => void;
  } = $props();

  const KINDS: { v: 'openai' | 'anthropic'; n: string }[] = [
    { v: 'openai', n: 'OpenAI-compatible' },
    { v: 'anthropic', n: 'Anthropic' }
  ];

  // The starting values come from `setup` once, when the form opens.
  const start = untrack(() => setup);
  let wire = $state<'openai' | 'anthropic'>(start?.wire ?? 'openai');
  let baseUrl = $state(start?.base_url ?? '');
  let model = $state(start?.model ?? '');
  let name = $state(start?.name ?? '');
  /** Write-only. Blank keeps the saved key. */
  let key = $state('');
  let keyEdits = $state(0);
  /** Auth scheme for the OpenAI wire (provider-lanes d1 §7). The Anthropic
   *  wire never consults it, so the form hides it there and sends bearer. */
  let auth = $state<'bearer' | 'raw'>(start?.auth ?? 'bearer');
  /** One row per extra header. For secret rows a blank value keeps the saved
   *  one, exactly like the Key field (which also starts empty, hint as the
   *  placeholder); an edit count stands in for the value in the staleness
   *  print so a typed secret still re-gates the test. */
  let headerRows = $state<{ name: string; value: string; secret: boolean }[]>(
    (start?.headers ?? []).map((h) => ({ name: h.name, value: h.secret ? '' : h.value, secret: h.secret }))
  );
  /** Collapsed by default whenever the scheme is bearer and no headers exist
   *  (provider-lanes d1 §7): the common case renders exactly today's form. */
  let headersOpen = $state(auth === 'raw' || headerRows.length > 0);
  let secretEdits = $state(0);
  /** The public Anthropic address, read from the provider catalog. */
  let anthropicUrl = $state('');
  /** The setup being edited, or null for a new one. Test never creates one. */
  const savedId = start?.id ?? null;
  let working = $state(false);
  let saving = $state(false);

  type Result = { print: string; status: 'testing' | 'ok' | 'fail'; text: string };
  let result = $state<Result | null>(null);

  const headerInputs = $derived(
    wire === 'openai'
      ? headerRows.map((h) => ({ name: h.name.trim(), value: h.value, secret: h.secret }))
      : []
  );
  const input = $derived<SetupInput>({
    name,
    wire,
    base_url: wire === 'anthropic' ? anthropicUrl : baseUrl,
    model,
    max_tokens: start?.max_tokens ?? null,
    api_key: key.trim() ? key : null,
    auth: wire === 'openai' ? auth : 'bearer',
    headers: headerInputs
  });
  // What a test checks. The key and every secret header value stay out of
  // it: edit counts stand in, so a new secret still makes the result stale.
  const print = $derived(
    JSON.stringify([
      name,
      wire,
      input.base_url,
      model,
      input.max_tokens,
      keyEdits,
      input.auth,
      headerRows.map((h) => [h.name.trim(), h.secret ? null : h.value, h.secret]),
      secretEdits
    ])
  );
  // A result counts only while the form still holds what was tested.
  const shown = $derived(result?.print === print ? result : null);
  const passed = $derived(shown?.status === 'ok');
  const anthropicReady = $derived(wire === 'openai' || anthropicUrl !== '');
  const hint = $derived(start?.key_hint ?? null);
  const keyPlaceholder = $derived(hint ?? (wire === 'anthropic' ? 'Paste the key' : 'Optional for a local server'));

  /** The saved hint for a secret header being edited, by name (never a value). */
  function secretHint(name: string): string {
    const saved = start?.headers.find((h) => h.secret && h.name === name.trim());
    return saved ? saved.value : 'Paste the header value';
  }

  function addHeader() {
    headerRows = [...headerRows, { name: '', value: '', secret: false }];
    headersOpen = true;
  }

  function dropHeader(i: number) {
    headerRows = headerRows.filter((_, n) => n !== i);
    secretEdits++;
  }

  onMount(() => {
    llmStatus()
      .then((s) => (anthropicUrl = s.catalog.find((p) => p.kind === 'anthropic')?.base_url ?? ''))
      .catch(() => {});
  });

  /** Test the form's contents. Nothing is saved. */
  async function test() {
    if (working || saving || !anthropicReady) return;
    working = true;
    const p = print;
    result = { print: p, status: 'testing', text: '' };
    try {
      await setupTry(input, savedId);
      result = { print: p, status: 'ok', text: '' };
    } catch (e) {
      result = { print: p, status: 'fail', text: message(e) };
    } finally {
      working = false;
    }
  }

  /** Save what passed: create the setup, or update the one being edited. */
  async function done() {
    if (!passed || working || saving) return;
    saving = true;
    const p = print;
    try {
      const data = input;
      const row = savedId ? await setupUpdate(savedId, data) : await setupCreate(data);
      ondone(row);
    } catch (e) {
      result = { print: p, status: 'fail', text: message(e) };
    } finally {
      saving = false;
    }
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (passed) done();
    else test();
  }
</script>

<form class="connect" onsubmit={submit}>
  {#if lead}
    <KymaNote><span class="line">{lead}</span></KymaNote>
  {:else}
    <h3 class="title">{start ? 'Edit setup' : 'New setup'}</h3>
  {/if}

  <Seg label="Kind" options={KINDS} value={wire} onpick={(v) => (wire = v)} />

  {#if wire === 'openai'}
    <label class="field">
      <span>Base URL</span>
      <input aria-label="Server address" type="text" bind:value={baseUrl} placeholder="http://localhost:8000/v1" autocomplete="off" spellcheck="false" />
    </label>

    <label class="field">
      <span>Auth</span>
      <select
        aria-label="Auth scheme"
        bind:value={auth}
        onchange={() => {
          if (auth === 'raw') headersOpen = true;
        }}
      >
        <option value="bearer">Bearer</option>
        <option value="raw">Raw (no "Bearer " prefix)</option>
      </select>
    </label>

    <details class="headers" open={headersOpen}>
      <summary aria-label="Extra request headers">
        Extra request headers{#if headerRows.length} ({headerRows.length}){/if}
      </summary>
      {#each headerRows as row, i (i)}
        <div class="header-row">
          <input
            aria-label="Header {i + 1} name"
            type="text"
            bind:value={row.name}
            placeholder="user-agent"
            autocomplete="off"
            spellcheck="false"
          />
          <input
            aria-label="Header {i + 1} value"
            type={row.secret ? 'password' : 'text'}
            bind:value={row.value}
            oninput={() => row.secret && secretEdits++}
            placeholder={row.secret ? secretHint(row.name) : 'Kyma/1.0 (Chat)'}
            autocomplete={row.secret ? 'new-password' : 'off'}
            spellcheck="false"
          />
          <label class="header-secret">
            <input aria-label="Mark header {i + 1} secret" type="checkbox" bind:checked={row.secret} />
            secret
          </label>
          <button aria-label="Remove header {i + 1}" type="button" class="drop" onclick={() => dropHeader(i)}>×</button>
        </div>
      {/each}
      <p class="header-note">
        Secret values go to the OS credential store beside the key; blank on an
        edit keeps what is saved.
      </p>
      <button aria-label="Add header" type="button" class="k-outline add" onclick={addHeader}>+ Add header</button>
    </details>
  {/if}
  <label class="field">
    <span>Key</span>
    <input aria-label="API key"
      type="password"
      bind:value={key}
      oninput={() => keyEdits++}
      placeholder={keyPlaceholder}
      autocomplete="new-password"
      spellcheck="false"
    />
  </label>
  <label class="field">
    <span>Model</span>
    <input aria-label="Model name" bind:value={model} placeholder="model name" autocomplete="off" spellcheck="false" />
  </label>
  <label class="field">
    <span>Call it</span>
    <input aria-label="Setup name" bind:value={name} placeholder="Home server" maxlength="60" autocomplete="off" />
  </label>

  {#if shown?.status === 'ok'}
    <div class="status ok" role="status"><b>✓ Connected.</b></div>
  {:else if shown?.status === 'fail'}
    <div class="status fail" role="alert"><b>✕</b> {shown.text}</div>
  {:else if working}
    <div class="status idle">Checking the connection…</div>
  {:else}
    <div class="status idle">Test the connection before you continue.</div>
  {/if}

  <div class="actions">
    <button aria-label="Cancel the setup" type="button" class="cancel" onclick={oncancel}>Cancel</button>
    <button aria-label="Test connection" type="button" class="test" onclick={test} disabled={working || !anthropicReady}>
      {working ? '◌ Testing…' : 'Test connection'}
    </button>
    <button aria-label={doneLabel} type="submit" class="done" disabled={!passed || saving}>{saving ? 'Saving…' : doneLabel}</button>
  </div>
</form>

<style>
  .connect {
    width: min(460px, 100%);
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 28px;
    background: var(--panel);
    border-radius: var(--r-door);
    box-shadow: 0 20px 60px color-mix(in srgb, var(--ink) 18%, transparent);
  }
  .title {
    margin: 0;
    font-family: var(--prose);
    font-weight: 500;
    font-size: 22px;
  }
  .line {
    display: block;
    font-family: var(--prose);
    font-size: 22px;
    line-height: 1.3;
    color: var(--ink);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .field > span {
    font-size: 13px;
    font-weight: 700;
    color: var(--ink2);
  }
  .field input {
    height: 40px;
    padding: 0 12px;
    border-radius: 8px;
    border: 1.5px solid var(--edge);
    background: var(--raise);
    color: var(--ink);
    font: 13px var(--mono);
  }
  .field select {
    height: 40px;
    padding: 0 12px;
    border-radius: 8px;
    border: 1.5px solid var(--edge);
    background: var(--raise);
    color: var(--ink);
    font: 13px var(--mono);
  }
  .headers {
    display: flex;
    flex-direction: column;
    gap: 8px;
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 10px 12px;
  }
  .headers > summary {
    font-size: 13px;
    font-weight: 700;
    color: var(--ink2);
    cursor: pointer;
  }
  .header-row {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .header-row input[type='text'],
  .header-row input[type='password'] {
    height: 34px;
    padding: 0 10px;
    border-radius: 8px;
    border: 1.5px solid var(--edge);
    background: var(--raise);
    color: var(--ink);
    font: 12.5px var(--mono);
  }
  .header-row input[type='text']:first-child {
    width: 34%;
  }
  .header-row input[type='text']:nth-child(2),
  .header-row input[type='password'] {
    flex: 1;
    min-width: 0;
  }
  .header-secret {
    display: flex;
    gap: 4px;
    align-items: center;
    font-size: 12px;
    color: var(--ink2);
    white-space: nowrap;
  }
  .headers .drop {
    border: none;
    background: none;
    color: var(--muted);
    font-size: 16px;
    cursor: pointer;
  }
  .headers .add {
    align-self: flex-start;
    font-size: 12.5px;
    padding: 4px 10px;
  }
  .header-note {
    margin: 0;
    font-size: 12px;
    color: var(--muted);
  }
  .field input::placeholder {
    color: var(--muted);
  }
  .status {
    border-radius: 10px;
    padding: 10px 12px;
    font-size: 13.5px;
    line-height: 1.45;
    overflow-wrap: anywhere;
  }
  .status.idle {
    border: 1px solid var(--line);
    color: var(--muted);
  }
  .status.ok {
    border: 2px solid var(--hp);
  }
  .status.fail {
    border: 2px dashed var(--hostile);
  }
  .status.fail b {
    color: var(--hostile);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
  }
  .actions button {
    padding: 8px 14px;
    font-size: 14px;
    font-weight: 700;
    border-radius: 8px;
    border: 1.5px solid var(--edge);
  }
  .actions button:disabled {
    color: var(--muted);
    border-color: var(--line);
    cursor: default;
  }
  .done {
    border-color: var(--pc) !important;
  }
  .done:not(:disabled) {
    background: var(--pc);
    color: var(--bg);
  }
  .done:disabled {
    border-color: var(--line) !important;
  }
</style>
