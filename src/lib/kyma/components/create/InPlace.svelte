<script lang="ts">
  // A field on a Create profile that reads as itself and turns into a box when
  // you click it (Erah 10-23, D-193): the profile is where you work, beside
  // Kyma, with no separate By hand form. Click away or Tab keeps what you
  // typed; Escape puts back what was there. Typing is kept as a draft on disk
  // (drafts.ts) until it is kept or dropped, and a field left mid-edit by a
  // crash opens again with it.
  import { tick, untrack, type Snippet } from 'svelte';
  import { clearDraft, getDraftScope, readDraft, writeDraft } from '$lib/kyma/drafts';

  let {
    value,
    id,
    label,
    multiline = true,
    placeholder = '',
    empty = 'Not written yet.',
    font = 'prose',
    big = false,
    view,
    onchange
  }: {
    value: string;
    /** Lets the page open this field from elsewhere ("write" in To finish). */
    id?: string;
    label: string;
    multiline?: boolean;
    placeholder?: string;
    /** What an empty field reads as. */
    empty?: string;
    font?: 'prose' | 'ui' | 'mono';
    /** A title (the name). */
    big?: boolean;
    /** How the value reads when you're not editing it; plain text otherwise. */
    view?: Snippet;
    onchange: (value: string) => void;
  } = $props();

  let editing = $state(false);
  let draft = $state('');
  let box = $state<HTMLTextAreaElement | HTMLInputElement>();

  const scope = getDraftScope();
  const draftKey = $derived.by(() => {
    const s = scope?.();
    return s ? `${s}:${id ?? label}` : null;
  });

  // A draft typed over this same saved value: open the field with it.
  $effect(() => {
    const k = draftKey;
    const v = value;
    if (!k || untrack(() => editing)) return;
    const text = readDraft(k, v);
    if (text === null || text === v) return;
    draft = text;
    editing = true;
  });

  function typed() {
    if (draftKey) writeDraft(draftKey, draft, value);
  }

  function done() {
    if (draftKey) clearDraft(draftKey);
  }

  export async function open() {
    if (editing) return box?.focus();
    draft = value;
    editing = true;
    await tick();
    box?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
    box?.focus();
    if (box) box.selectionStart = box.selectionEnd = box.value.length;
  }

  // Leaving the page while typing keeps what you typed.
  $effect(() => () => {
    if (editing && draft !== value) {
      onchange(draft);
      done();
    }
  });

  function keep() {
    if (!editing) return;
    editing = false;
    if (draft !== value) onchange(draft);
    done();
  }

  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      draft = value;
      editing = false;
      done();
    } else if (e.key === 'Enter' && (!multiline || e.metaKey || e.ctrlKey)) {
      e.preventDefault();
      keep();
    }
  }

  /** Grow the box with its text. */
  function autosize(el: HTMLTextAreaElement) {
    const fit = () => {
      el.style.height = 'auto';
      el.style.height = `${el.scrollHeight + 3}px`;
    };
    fit();
    el.addEventListener('input', fit);
    return { destroy: () => el.removeEventListener('input', fit) };
  }
</script>

{#if editing}
  {#if multiline}
    <textarea
      bind:this={box}
      {id}
      class="box {font}"
      class:big
      bind:value={draft}
      {placeholder}
      aria-label={label}
      rows="2"
      use:autosize
      oninput={typed}
      onblur={keep}
      onkeydown={key}
    ></textarea>
  {:else}
    <input bind:this={box} {id} class="box {font}" class:big bind:value={draft} {placeholder} aria-label={label} oninput={typed} onblur={keep} onkeydown={key} />
  {/if}
{:else}
  <div
    class="read"
    class:big
    class:blank={!value.trim()}
    role="button"
    tabindex="0"
    id={id ? `${id}-view` : undefined}
    aria-label="Edit {label}"
    title="Click to edit"
    onclick={open}
    onkeydown={(e) => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        open();
      }
    }}
  >
    {#if !value.trim()}
      <span class="missing">{placeholder || empty}</span>
    {:else if view}
      {@render view()}
    {:else}
      <span class="plain {font}">{value}</span>
    {/if}
  </div>
{/if}

<style>
  .read {
    cursor: text;
    border-radius: 6px;
    margin: -4px -8px;
    padding: 4px 8px;
    min-height: 1.6em;
    transition: background 0.12s;
  }
  .read:hover,
  .read:focus-visible {
    background: var(--raise);
    outline: none;
    box-shadow: inset 0 0 0 1px var(--edge);
  }
  .missing {
    font: italic 14.5px/1.5 var(--prose);
    color: var(--muted);
  }
  .plain {
    white-space: pre-wrap;
    color: var(--ink);
  }
  .plain.prose {
    font: 15px/1.55 var(--prose);
  }
  .plain.ui {
    font: 14px var(--ui);
  }
  .plain.mono {
    font: 13px/1.5 var(--mono);
  }
  .big,
  .big .plain,
  .big .missing {
    font: 400 30px/1.2 var(--prose);
  }
  .box {
    box-sizing: border-box;
    margin: -4px -8px;
    width: calc(100% + 16px);
    padding: 4px 8px;
    border: 1px solid var(--kyma);
    border-radius: 6px;
    background: var(--raise);
    color: var(--ink);
    resize: none;
    outline: none;
  }
  .box.prose {
    font: 15px/1.55 var(--prose);
  }
  .box.ui {
    font: 14px var(--ui);
  }
  .box.mono {
    font: 13px/1.5 var(--mono);
  }
  .box.big {
    font: 400 30px/1.2 var(--prose);
  }
</style>
