<script lang="ts">
  // Workbench (Create handoff screen 2, build plan r5 C2), in the one Create
  // layout (D-191). Left: the draft in the Reader layout with the TO FINISH
  // box, where every field is edited in place (click it to type, D-193);
  // center: With Kyma, which talks about the draft and suggests fields you
  // accept, and each profile section has Ask Kyma. Right: Materials, what Kyma may draw on (Inspire: mood and style
  // only; Link: exactly as they are).
  // Every change is kept in the draft as you type; Save to roster writes a
  // character (or, for Reader Edit, a new version with the old one as parent).
  import { onMount, tick } from 'svelte';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import TopBar from '$lib/kyma/components/TopBar.svelte';
  import DraftProfile from '$lib/kyma/components/create/DraftProfile.svelte';
  import CardForm from '$lib/kyma/components/create/CardForm.svelte';
  import AssistPanel from '$lib/kyma/components/create/AssistPanel.svelte';
  import Materials from '$lib/kyma/components/create/Materials.svelte';
  import CreateShell from '$lib/kyma/components/create/CreateShell.svelte';
  import PortraitStudio from '$lib/kyma/components/create/PortraitStudio.svelte';
  import { listMaterials, type MaterialOption } from '$lib/kyma/create/materials';
  import { library } from '$lib/kyma/library-store.svelte';
  import * as api from '$lib/kyma/create/api';
  import { CHARACTER_ASSIST_LABELS, emptyFields, type AssistOps, type AssistView, type CharacterFields, type Draft, type FieldDefs } from '$lib/kyma/create/contracts';
  import { maudDraft } from '$lib/kyma/create/fixtures';
  import { setDraftScope } from '$lib/kyma/drafts';

  // Fields on this profile keep unsent typing per thing (drafts.ts).
  setDraftScope(() => (draft ? `character:${draft.id}` : null));

  const id = page.url.searchParams.get('draft') ?? '';
  const fixture = page.url.searchParams.get('fixture');
  /** What you typed on the front page, for Kyma to answer first. */
  const say = page.url.searchParams.get('say') ?? '';
  let panel = $state<ReturnType<typeof AssistPanel> | null>(null);
  let sheet = $state<ReturnType<typeof DraftProfile> | null>(null);

  let draft = $state<Draft | null>(null);
  let fields = $state<CharacterFields>(emptyFields());
  let provenance = $state<Draft['provenance']>({});
  let portraitSrc = $state<string | null>(null);
  let portraitName = $state('');
  let hot = $state(false);
  let matOpen = $state(true);
  let error = $state('');
  let studio = $state(false);
  let kept = $state<'kept' | 'keeping' | ''>('');
  let saving = $state(false);
  let leftCol = $state<HTMLElement>();
  let materials = $state<MaterialOption[]>([]);

  onMount(() => {
    load();
    listMaterials().then((m) => (materials = m)).catch(() => {});
    if (!api.isTauri() || fixture) return;
    // Tauri owns file drops: an image dropped on the draft column becomes the portrait.
    let unlisten: (() => void) | undefined;
    import('@tauri-apps/api/webview').then(async ({ getCurrentWebview }) => {
      unlisten = await getCurrentWebview().onDragDropEvent((ev) => {
        const p = ev.payload;
        if (p.type === 'leave') return void (hot = false);
        const inside = overLeft(p.position.x, p.position.y);
        if (p.type === 'enter' || p.type === 'over') hot = inside;
        if (p.type === 'drop') {
          hot = false;
          if (inside && p.paths[0]) setPortrait(p.paths[0]);
        }
      });
    });
    return () => unlisten?.();
  });

  function overLeft(x: number, y: number) {
    if (!leftCol) return false;
    const r = leftCol.getBoundingClientRect();
    const px = x / devicePixelRatio;
    const py = y / devicePixelRatio;
    return px >= r.left && px <= r.right && py >= r.top && py <= r.bottom;
  }

  async function load() {
    try {
      const d = fixture ? maudDraft() : await api.getDraft(id);
      draft = d;
      fields = { ...emptyFields(), ...d.fields };
      provenance = { ...d.provenance };
      if (d.status !== 'open') error = 'This draft was already saved or set aside. Changes here won’t be kept.';
      if (!fixture && d.has_portrait) portraitSrc = await api.draftPortrait(d.id);
      if (portraitSrc) portraitName = 'portrait set';
    } catch (e) {
      error = String(e);
    }
  }

  // Keep every change in the draft, a moment after typing stops.
  let timer: ReturnType<typeof setTimeout> | undefined;
  function changed() {
    if (fixture || !draft) return;
    kept = 'keeping';
    clearTimeout(timer);
    timer = setTimeout(flush, 400);
  }
  async function flush() {
    clearTimeout(timer);
    if (fixture || !draft || kept !== 'keeping') return;
    try {
      await api.updateDraft(draft.id, $state.snapshot(fields), $state.snapshot(provenance));
      kept = 'kept';
    } catch (e) {
      error = String(e);
    }
  }

  async function pickPortrait() {
    if (!api.isTauri() || fixture) return;
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ multiple: false, filters: [{ name: 'Images', extensions: ['png', 'jpg', 'jpeg', 'webp'] }] });
    if (typeof picked === 'string') setPortrait(picked);
  }
  /** A picture the person accepted in the portrait studio is now the draft's portrait. */
  async function studioDone() {
    if (!draft) return;
    try {
      portraitSrc = await api.draftPortrait(draft.id);
      portraitName = 'made in the studio';
    } catch (e) {
      error = String(e);
    }
  }
  async function setPortrait(path: string) {
    if (!draft) return;
    try {
      await api.setDraftPortrait(draft.id, path);
      portraitSrc = await api.draftPortrait(draft.id);
      portraitName = path.split(/[\\/]/).pop() ?? 'portrait set';
      error = '';
    } catch (e) {
      error = String(e);
    }
  }

  async function save() {
    if (!draft || saving) return;
    if (fixture) return;
    saving = true;
    error = '';
    try {
      kept = kept === '' ? '' : 'keeping';
      await api.updateDraft(draft.id, $state.snapshot(fields), $state.snapshot(provenance));
      const saved = await api.saveDraft(draft.id);
      await library.load();
      goto(`/play?read=${encodeURIComponent(saved.id)}`);
    } catch (e) {
      error = String(e);
      saving = false;
    }
  }

  /** Ask Kyma about fields, in the center. */
  async function askKyma(fieldKeys: string[], text = '') {
    await flush();
    await tick();
    panel?.ask(text, fieldKeys);
  }

  const charOps = (id: string): AssistOps => ({
    load: (open) => api.assist(id, open),
    send: (line, focus) => api.assistSend(id, line, focus),
    resolve: (pid, accept, value) => api.assistResolve(id, pid, accept, value)
  });

  /** Kyma accepted a suggestion into the draft: show it everywhere. */
  function fromKyma(d: Draft) {
    draft = d;
    fields = { ...emptyFields(), ...d.fields };
    provenance = { ...d.provenance };
    kept = 'kept';
  }

  async function close(to = '/create') {
    await flush();
    goto(to);
  }

  /** Open a field (or a group, then one of its boxes) on the profile. */
  async function focusField(key: string, inside = '') {
    sheet?.edit(key);
    if (!inside) return;
    await tick();
    const el = document.getElementById(inside) as HTMLElement | null;
    el?.scrollIntoView({ block: 'center', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
    el?.focus({ preventScroll: true });
  }

  /** A field edited in place on the profile. */
  function edit(key: keyof CharacterFields, value: unknown) {
    (fields as unknown as Record<string, unknown>)[key] = value;
    provenance[key as keyof typeof provenance] = 'authored';
    changed();
  }

  function skipLimits() {
    fields.limits = { wontDo: null, neverGoes: null, declared: false, by: 'author' };
    provenance.limits = 'authored';
    changed();
  }

  const editing = $derived(!!draft?.parent_id);
  const hasAge = $derived((fields.details ?? []).some((d) => d.id === 'age' && d.value.trim()));
  // The fields on offer (canonical, and each loaded pack's).
  let defs = $state<FieldDefs | null>(null);
  $effect(() => {
    api.fieldDefs().then((d) => (defs = d)).catch(() => {});
  });
  const answered = $derived(!!fields.limits && (fields.limits.wontDo !== null || fields.limits.neverGoes !== null));
  const skipped = $derived(!!fields.limits && !fields.limits.declared && !answered);
  type Check = { done: boolean; text: string; acts: { n: string; go: () => void }[] };
  const checks = $derived<Check[]>([
    {
      done: !!fields.name.trim() && !!fields.description.trim(),
      text: !fields.name.trim() ? 'No name yet' : !fields.description.trim() ? 'No description yet' : 'Name and description',
      acts: [{ n: 'write', go: () => focusField(!fields.name.trim() ? 'name' : 'description') }]
    },
    {
      done: hasAge,
      text: hasAge ? 'Age' : 'No age yet',
      acts: [{ n: 'write', go: () => focusField('Details', 'field-detail-age') }]
    },
    { done: !!portraitSrc, text: portraitSrc ? 'Portrait' : 'No portrait', acts: [{ n: 'drop one', go: pickPortrait }, ...(api.isTauri() && !fixture ? [{ n: 'make one', go: () => (studio = true) }] : [])] },
    {
      done: !!fields.first_mes.trim(),
      text: fields.first_mes.trim() ? 'First message' : 'No first message',
      acts: [{ n: 'write', go: () => focusField('first_mes') }]
    },
    {
      done: answered || skipped || !!draft?.author_limits,
      text: answered ? 'Limits answered' : skipped ? 'Limits skipped' : draft?.author_limits ? 'Limits, the author’s' : 'Limits not answered',
      acts: [
        {
          n: 'answer',
          go: () => askKyma(['limits'], 'Help me decide this character’s limits.')
        },
        { n: 'skip', go: skipLimits }
      ]
    }
  ]);
  const left = $derived(checks.filter((c) => !c.done).length);
  const crumb = $derived(
    draft ? `· ${fields.name.trim() || 'Untitled'} · ${editing ? 'editing, saves a new version' : 'character draft'}` : ''
  );
</script>

<TopBar active="create" {crumb} />

<CreateShell
  bind:profileEl={leftCol}
  bind:matOpen
  matCount={fields.uses.length}
  note="Kyma suggests, you accept · click any field on the left to edit it"
  material={draft ? materialCol : undefined}
>
  {#snippet bar()}
    <button aria-label="Back to Drafts" class="back" onclick={() => close('/create?panel=drafts')}>← Drafts</button>
    <span class="note">
      {editing ? 'editing · the current version stays' : 'draft · not in your roster yet'}{kept === 'kept' ? ' · kept' : ''}
    </span>
    <span class="spacer"></span>
    <button aria-label="Close the workbench" class="k-outline small" onclick={() => close()}>Close</button>
    <button aria-label={editing ? 'Save new version' : 'Save to roster'} class="k-primary small" onclick={save} disabled={saving || !draft || draft.status !== 'open'}>
      {editing ? 'Save new version' : 'Save to roster'}
    </button>
  {/snippet}

  {#snippet profile()}
    {#if error}<p class="error" role="alert">✕ {error}</p>{/if}

    {#if draft}
      <div class="checks">
        <div class="checks-head">
          <span class="k-label">{left ? `To finish · ${left} left` : 'Nothing left to finish'}</span>
          <span class="checks-sub">only name + description are required</span>
        </div>
        {#each checks as c}
          <div class="check" class:done={c.done}>
            <span class="g" aria-hidden="true">{c.done ? '✓' : '○'}</span>
            <span class="t">{c.text}</span>
            {#if !c.done}
              <span class="acts">{#each c.acts as a}<button aria-label="{c.text}: {a.n}" onclick={a.go}>{a.n}</button>{/each}</span>
            {/if}
          </div>
        {/each}
      </div>

      <DraftProfile
        bind:this={sheet}
        {fields}
        {provenance}
        {portraitSrc}
        editable
        portraitHot={hot}
        lorebook={draft.lorebook}
        authorLimits={draft.author_limits}
        onportrait={pickPortrait}
        onwrite={() => focusField('first_mes')}
        onedit={edit}
        {editor}
        onask={(k) => askKyma(k)}
      />
    {/if}
  {/snippet}


  {#snippet kyma()}
    {#if draft && !fixture}
      <AssistPanel
        bind:this={panel}
        ops={charOps(draft.id)} draftKey={`assist:character:${draft.id}`}
        labels={CHARACTER_ASSIST_LABELS}
        initial={say}
        beforeChange={flush}
        onchange={(v: AssistView) => fromKyma(v.draft)}
      />
    {:else if fixture}
      <p class="fixture">Kyma isn’t here in a fixture; edit the profile on the left.</p>
    {/if}
  {/snippet}
</CreateShell>

{#if studio && draft}
  <PortraitStudio subjectKey={`draft:${draft.id}`} name={fields.name || 'this character'} hasPortrait={!!portraitSrc} onclose={() => (studio = false)} onaccepted={studioDone} />
{/if}

{#snippet editor(group: string)}
  {#if draft}
    <CardForm
      only={group as 'Details' | 'Limits' | 'More'}
      bind:fields
      bind:provenance
      lorebook={draft.lorebook}
      authorLimits={draft.author_limits}
      keptKeys={draft.kept_keys}
      portraitLabel={portraitName}
      {defs}
      onportrait={pickPortrait}
      onchange={changed}
      onask={(k) => askKyma([k])}
    />
  {/if}
{/snippet}

{#snippet materialCol()}
  <Materials
    uses={fields.uses}
    options={materials.filter((m) => m.id !== draft?.parent_id)}
    selfName={fields.name}
    onchange={(u) => {
      fields.uses = u;
      changed();
    }}
  />
{/snippet}

<style>
  .fixture {
    color: var(--muted);
    font-size: 13.5px;
  }
  .back {
    font-size: 13px;
    color: var(--ink2);
    white-space: nowrap;
  }
  .note {
    flex: 1 1 auto;
    min-width: 0;
    font: 11px var(--mono);
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .spacer {
    flex: 0;
  }
  .small {
    font-size: 13px;
    padding: 5px 12px;
    white-space: nowrap;
  }
  .k-primary.small {
    padding: 6px 12px;
  }
  .k-primary:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .error {
    margin: 0;
    color: var(--hostile);
    border: 1.5px dashed var(--hostile);
    border-radius: 8px;
    padding: 8px 12px;
    font-size: 13.5px;
  }
  .checks {
    background: var(--raise);
    border: 1px solid var(--edge);
    border-radius: 10px;
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .checks-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    margin-bottom: 2px;
  }
  .checks-sub {
    font: 10.5px var(--mono);
    color: var(--muted);
  }
  .check {
    display: flex;
    align-items: baseline;
    gap: 10px;
    font-size: 13.5px;
  }
  .check.done {
    color: var(--muted);
  }
  .g {
    width: 14px;
    flex: none;
    color: var(--ink2);
  }
  .t {
    flex: 1;
  }
  .acts {
    display: flex;
    gap: 10px;
  }
  .acts button {
    font: 11.5px var(--mono);
    color: var(--pc);
  }
  .acts button:hover {
    color: var(--ink);
  }
</style>
