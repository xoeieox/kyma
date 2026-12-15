<script lang="ts">
  // The entity tracker (D-171): the body mod's state as a panel. Every edit
  // here is a claim through the same gate as the cast's replies and the
  // player's lines; a refused one says why, and you may do it anyway.
  import type { SessionView } from '$lib/kyma/chat';
  import {
    bodyAnchor,
    bodyAttr,
    bodyDo,
    bodyAge,
    bodyEase,
    bodyPartAdd,
    bodyPartRemove,
    bodyPort,
    bodyScene,
    bodyPack,
    bodySettle,
    bodyItemAccept,
    bodyItemDecline,
    bodyTrack,
    bodyView,
    regionWords,
    covering,
    coverWords,
    wornUnder,
    RANGE_WORDS,
    SOURCE_WORDS,
    type BodyCard,
    type BodyView,
    type PackView,
    type Range
  } from '$lib/kyma/body';
  import Silhouette from './Silhouette.svelte';

  interface Props {
    /** Bumped when a reply\'s put-off reading ended, so what it moved is read again. */
    rev?: number;
    session: SessionView;
  }

  let { session, rev = 0 }: Props = $props();

  let view = $state<BodyView | null>(null);
  let pack = $state<PackView | null>(null);
  let err = $state('');
  let busy = $state(false);
  /** A refused edit: what was tried and why not. */
  let refused = $state<{ claim: string; say: string; reason: string } | null>(null);
  /** The open card, and the region picked on each silhouette. */
  let openId = $state<string | null>(null);
  let picked = $state<Record<string, string>>({});
  let claimText = $state('');
  let anchorText = $state('');
  // Per card: the add-forms' choices.
  let wearItem = $state('');
  let drawItem = $state('');
  let drawHands = $state('auto');
  let touchVerb = $state('grab');
  let touchLimb = $state('hand_r');
  let touchTarget = $state('');
  let touchRegion = $state('');
  // Per card: a part to add ("tail", "shoulder" with 4 for four arms), and an attribute to set.
  let partText = $state('');
  let partCount = $state(1);
  let attrPart = $state('');
  let attrKey = $state('');
  let attrValue = $state('');

  let loadSeq = 0;
  $effect(() => {
    const sid = session.id;
    void session.messages.length;
    void rev;
    const mine = ++loadSeq;
    bodyView(sid)
      .then((v) => {
        if (mine === loadSeq) view = v;
      })
      .catch((e) => (err = String(e)));
  });
  $effect(() => {
    bodyPack()
      .then((p) => (pack = p))
      .catch(() => {});
  });

  const METHODS: Record<string, string> = {
    '': 'Everyday',
    guard: 'Fighting guards',
    fencing: 'Fencing',
    japanese: 'Japanese',
    martial: 'Martial',
    grappling: 'Grappling'
  };
  const postureGroups = $derived(
    pack
      ? Object.entries(METHODS)
          .map(([k, label]) => ({ label, items: pack!.postures.filter((p) => p.method === k) }))
          .filter((g) => g.items.length)
      : []
  );
  const heightOf = (slug: string) => {
    const p = pack?.postures.find((x) => x.slug === slug);
    const h: Record<string, string> = { standing: 'high', sitting: 'mid', kneeling: 'mid', crouching: 'mid', prone: 'low', supine: 'low', pinned: 'low', held: 'high', all_fours: 'low' };
    return p ? (h[p.base] ?? 'high') : 'high';
  };
  const nameOf = (id: string | null) => {
    if (!id) return '';
    if (id.startsWith('anchor:')) return 'the ' + id.slice(7);
    return view?.bodies.find((b) => b.id === id)?.name ?? id;
  };
  const LIMBS = ['hand_r', 'hand_l', 'foot_r', 'foot_l', 'knee_r', 'knee_l', 'elbow_r', 'elbow_l', 'head', 'back', 'shoulder_r', 'shoulder_l', 'waist'];

  async function act(claim: string, force = false) {
    if (!session) return;
    busy = true;
    err = '';
    try {
      const r = await bodyDo(session.id, claim, force);
      view = r.view;
      refused = r.refusal ? { claim, ...r.refusal } : null;
    } catch (e) {
      err = String(e);
    } finally {
      busy = false;
    }
  }
  async function track(on: boolean) {
    busy = true;
    try {
      view = await bodyTrack(session.id, on);
    } catch (e) {
      err = String(e);
    } finally {
      busy = false;
    }
  }
  async function settle(n: number, allow: boolean) {
    try {
      view = await bodySettle(session.id, n, allow);
    } catch (e) {
      err = String(e);
    }
  }
  async function item(slug: string, accept: boolean) {
    try {
      view = await (accept ? bodyItemAccept(session.id, slug) : bodyItemDecline(session.id, slug));
    } catch (e) {
      err = String(e);
    }
  }
  async function addAnchor() {
    const name = anchorText.trim();
    if (!name) return;
    try {
      view = await bodyAnchor(session.id, name);
      anchorText = '';
    } catch (e) {
      err = String(e);
    }
  }

  function setPosture(b: BodyCard, slug: string) {
    act(`${b.name}: assume(${slug})`);
  }
  /** Lift a supporting region off the ground, or put it back. */
  function toggleLift(b: BodyCard, r: string) {
    const lifted = b.lifted.includes(r) ? b.lifted.filter((x) => x !== r) : [...b.lifted, r];
    act(`${b.name}: assume(${[b.posture, ...lifted].join(' - ')})`);
  }
  function face(b: BodyCard, to: string, away: boolean) {
    if (!to) return;
    act(`${b.name}: ${away ? 'turn_away' : 'face'}(${nameOf(to).replace(/^the /, '')})`);
  }
  function wear(b: BodyCard) {
    const item = pack?.items.find((i) => i.slug === wearItem);
    if (!item) return;
    const region = picked[b.id] || item.usual;
    act(`${b.name}: wear(${item.slug}@${region})`);
  }
  function draw(b: BodyCard) {
    if (!drawItem) return;
    act(`${b.name}: draw(${drawItem}${drawHands === 'auto' ? '' : ', ' + drawHands})`);
  }
  function touch(b: BodyCard) {
    if (!touchTarget) return;
    const anchor = touchTarget.startsWith('anchor:');
    const target = anchor ? touchTarget.slice(7) : `${nameOf(touchTarget)}${touchRegion ? '.' + touchRegion : ''}`;
    act(`${b.name}: ${touchVerb}(${touchLimb} -> ${target})`);
  }
  function setRange(a: string, b: string, r: Range) {
    if (r === 'contact') return;
    act(`${nameOf(a)}: move(to=${nameOf(b)}, range=${r})`);
  }
  function setCapacity(b: BodyCard, kg: number) {
    if (!(kg > 0)) return;
    act(`${b.name}: capacity(${kg})`);
  }
  async function edit(f: () => Promise<BodyView>) {
    busy = true;
    err = '';
    try {
      view = await f();
    } catch (e) {
      err = String(e);
    } finally {
      busy = false;
    }
  }
  const sid = () => session.id;
  function declare(id: string, on: boolean) {
    if (!view) return;
    const fams = view.scene.families.filter((f) => f !== id).concat(on ? [id] : []);
    edit(() => bodyScene(sid(), fams, view!.scene.out));
  }
  function keepOut(b: BodyCard, out: boolean) {
    if (!view) return;
    const outs = view.scene.out.filter((x) => x !== b.id).concat(out ? [b.id] : []);
    edit(() => bodyScene(sid(), view!.scene.families, outs));
  }
  function addPart(b: BodyCard) {
    const part = partText.trim().replace(/\s+/g, '_').toLowerCase();
    if (!part) return;
    edit(() => bodyPartAdd(sid(), b.id, { part, count: partCount }));
    partText = '';
  }
  function dropPart(b: BodyCard, def: string) {
    edit(() => bodyPartRemove(sid(), b.id, def));
  }
  function setAttr(b: BodyCard) {
    if (!attrPart || !attrKey.trim()) return;
    edit(() => bodyAttr(sid(), b.id, attrPart, attrKey.trim(), attrValue.trim() || null));
    attrKey = '';
    attrValue = '';
  }
  const gatedFamilies = $derived(view?.families.filter((f) => f.gated) ?? []);

  function pick(b: BodyCard, r: string) {
    picked = { ...picked, [b.id]: picked[b.id] === r ? '' : r };
  }
</script>

<div class="bodies">
  {#if err}<p class="err" role="alert">{err}</p>{/if}
  {#if !view}
    <span class="sub">Reading bodies…</span>
  {:else if !view.on}
    <p class="lead">Track bodies: who stands, kneels or lies where, what they hold and wear, who has hold of whom, and which way they face.</p>
    <p class="sub">Kyma keeps the record and the cast reads it every reply, so nobody is narrated somewhere they aren't. Their moves come back as claims Kyma checks; what can't happen is refused with a reason.</p>
    <button aria-label="Track bodies in this session" type="button" class="primary" disabled={busy} onclick={() => track(true)}>Track bodies in this session</button>
  {:else}
    {#if refused}
      <div class="refused" role="status">
        <span><b>Kyma says no:</b> {refused.say} <span class="code">{refused.reason}</span></span>
        <span class="row">
          <button aria-label="Do it anyway" type="button" onclick={() => refused && act(refused.claim, true)}>Do it anyway</button>
          <button aria-label="Leave it" type="button" class="quiet" onclick={() => (refused = null)}>Leave it</button>
        </span>
      </div>
    {/if}

    {#each view.new_items ?? [] as it (it.slug)}
      <div class="refused" role="status">
        <span><b>New item?</b> {it.label}: {it.claims.map((c) => c.who).filter((x, i, a) => a.indexOf(x) === i).join(', ')} handled it. If you add it, Kyma tracks it from now on ({it.guess.basis}).</span>
        <span class="row">
          <button aria-label="Add {it.label} to my items" type="button" onclick={() => item(it.slug, true)}>Add to my items</button>
          <button aria-label="Leave {it.label} as narration" type="button" class="quiet" onclick={() => item(it.slug, false)}>Not tracked</button>
        </span>
      </div>
    {/each}
    {#each (view.item_notes ?? []).slice(0, 3) as n (n.n)}
      <p class="sub">{n.label}: {n.state === 'added' ? 'added to my items' : 'not tracked'}</p>
    {/each}

    {#each view.waiting.filter((w) => w.reason !== 'new-item') as w (w.n)}
      <div class="refused" role="status">
        <span><b>{nameOf(w.actor)} tried</b> <span class="code">{w.claim.split(':').slice(1).join(':').trim()}</span>: {w.say}</span>
        <span class="sub">from {SOURCE_WORDS[w.source] ?? w.source}</span>
        <span class="row">
          <button aria-label="Allow waiting claim {w.n}" type="button" onclick={() => settle(w.n, true)}>Allow it</button>
          <button aria-label="Let waiting claim {w.n} go" type="button" class="quiet" onclick={() => settle(w.n, false)}>Let it go</button>
        </span>
      </div>
    {/each}

    {#each view.bodies as b (b.id)}
      {@const isOpen = openId === b.id}
      <section class="card" class:open={isOpen}>
        <button aria-label={b.name} type="button" class="card-head" aria-expanded={isOpen} onclick={() => (openId = isOpen ? null : b.id)}>
          <b>{b.name}</b>
          <span class="posture">{b.posture_label}{b.pinned_by ? `, pinned by ${nameOf(b.pinned_by)}` : ''}</span>
          {#if b.held.length}<span class="sub">holds {b.held.map((h) => h.label).join(', ')}</span>{/if}
          {#each view.contacts.filter((c) => c.from === b.id || c.to === b.id) as c (c.words)}<span class="sub">{c.words}</span>{/each}
          {#each (view.ties ?? []).filter((t) => t.bodies.includes(b.id)) as t (t.words)}<span class="sub">{t.words}</span>{/each}
          {#if b.sensing}<span class="sub">feels: {b.sensing}</span>{/if}
        </button>
        {#if isOpen}
          <Silhouette body={b} contacts={view.contacts} height={heightOf(b.posture)} selected={picked[b.id] || null} onpick={(r) => pick(b, r)} />
          {#if picked[b.id]}<span class="sub center">Picked: {regionWords(picked[b.id])}</span>{/if}
          <span class="sub center">Filled: bears weight · ringed: worn · red ring: worn somewhere odd · blue: touching · red: held or pinned there</span>

          <label class="field"
            ><span class="k-label">Posture</span>
            <select aria-label="{b.name}: posture" value={b.posture} disabled={busy} onchange={(e) => setPosture(b, e.currentTarget.value)}>
              {#each postureGroups as g (g.label)}
                <optgroup label={g.label}>
                  {#each g.items as p (p.slug)}<option value={p.slug}>{p.label}</option>{/each}
                </optgroup>
              {/each}
            </select>
          </label>
          {#if b.support.length || b.lifted.length}
            <div class="chips" aria-label="What bears weight: click to lift or set down">
              {#each [...b.support, ...b.lifted] as r (r)}
                <button aria-label="{b.name}: {regionWords(r)}" type="button" class="chip" class:off={b.lifted.includes(r)} aria-pressed={!b.lifted.includes(r)} onclick={() => toggleLift(b, r)}>
                  {b.lifted.includes(r) ? '↑' : '▪'} {regionWords(r)}
                </button>
              {/each}
            </div>
          {/if}

          <div class="two">
            <label class="field"
              ><span class="k-label">Faces</span>
              <select aria-label="{b.name}: faces" value={b.face ?? ''} onchange={(e) => face(b, e.currentTarget.value, false)}>
                <option value="">nobody in particular</option>
                {#each view.bodies.filter((x) => x.id !== b.id) as o (o.id)}<option value={o.id}>{o.name}</option>{/each}
                {#each view.anchors as a (a)}<option value={'anchor:' + a}>the {a}</option>{/each}
              </select>
            </label>
            <label class="field"
              ><span class="k-label">Back to</span>
              <select aria-label="{b.name}: back to" value={b.back_to ?? ''} onchange={(e) => face(b, e.currentTarget.value, true)}>
                <option value="">nobody</option>
                {#each view.bodies.filter((x) => x.id !== b.id) as o (o.id)}<option value={o.id}>{o.name}</option>{/each}
                {#each view.anchors as a (a)}<option value={'anchor:' + a}>the {a}</option>{/each}
              </select>
            </label>
          </div>

          <span class="k-label">Holds</span>
          {#each b.held as h (h.item)}
            <div class="line">
              <span>{h.profile}, in the {h.hands.length > 1 ? 'both hands' : regionWords(h.hands[0])}</span>
              <span class="row">
                <button aria-label="{b.name}: put away {h.label}" type="button" class="mini" onclick={() => act(`${b.name}: sheathe(${h.item})`)}>Put away</button>
                <button aria-label="{b.name}: drop {h.label}" type="button" class="mini" onclick={() => act(`${b.name}: drop(${h.item})`)}>Drop</button>
              </span>
            </div>
          {:else}
            <span class="sub">Nothing in hand.</span>
          {/each}
          <div class="add">
            <select bind:value={drawItem} aria-label="{b.name}: item to take in hand">
              <option value="">Take in hand…</option>
              {#each pack?.items.filter((i) => i.weapon || i.tags.includes('tool')) ?? [] as i (i.slug)}<option value={i.slug}>{i.label}</option>{/each}
            </select>
            <select bind:value={drawHands} aria-label="{b.name}: which hand">
              <option value="auto">free hand</option><option value="hand_r">right</option><option value="hand_l">left</option><option value="both">both</option>
            </select>
            <button aria-label="{b.name}: take in hand" type="button" class="mini" disabled={!drawItem || busy} onclick={() => draw(b)}>Take</button>
          </div>

          <span class="k-label">Wears</span>
          {#each [...b.worn].sort((x, y) => (y.layer ?? 0) - (x.layer ?? 0)) as w (w.item + w.region)}
            {@const under = wornUnder(b.worn, w)}
            <div class="line" class:weird={w.weird}>
              <span>{w.label} · {coverWords(covering(w))}{under ? ` · over the ${under.label}` : ''}{w.weird ? ' (odd place)' : ''}</span>
              <button type="button" class="mini" aria-label="Take off {w.label}" onclick={() => act(`${b.name}: take_off(${w.item})`)}>Take off</button>
            </div>
          {:else}
            <span class="sub">Nothing recorded.</span>
          {/each}
          <div class="add">
            <select bind:value={wearItem} aria-label="{b.name}: item to wear">
              <option value="">Put on…</option>
              {#each pack?.items ?? [] as i (i.slug)}<option value={i.slug}>{i.label}</option>{/each}
            </select>
            <span class="sub">on {picked[b.id] ? regionWords(picked[b.id]) : 'its usual place'}</span>
            <button aria-label="{b.name}: wear" type="button" class="mini" disabled={!wearItem || busy} onclick={() => wear(b)}>Wear</button>
          </div>

          <span class="k-label">Contacts</span>
          {#each view.contacts.filter((c) => c.from === b.id || c.to === b.id) as c (c.from + c.limb)}
            <div class="line">
              <span>{c.words}</span>
              {#if c.from === b.id}<button aria-label="{b.name}: let go with {c.limb}" type="button" class="mini" onclick={() => act(`${b.name}: release(${c.limb})`)}>Let go</button>{/if}
            </div>
          {:else}
            <span class="sub">Touching nothing and nobody.</span>
          {/each}
          {#each (view.ties ?? []).filter((t) => t.bodies.includes(b.id)) as t (t.words)}
            <div class="line">
              <span>{t.words}</span>
              <button aria-label="{b.name}: untie {t.words}" type="button" class="mini" onclick={() => act(t.untie)}>Untie</button>
            </div>
          {/each}
          <div class="add wrap">
            <select bind:value={touchVerb} aria-label="{b.name}: how">
              <option value="grab">grab</option><option value="touch">touch</option><option value="pin">pin</option><option value="lean">lean on</option><option value="stand_on">stand on</option>
              {#if view.bodies.some((x) => x.parts.some((p) => p.in_play))}<option value="insert">in</option>{/if}
            </select>
            <select bind:value={touchLimb} aria-label="{b.name}: with">
              {#each LIMBS as l (l)}<option value={l}>{regionWords(l)}</option>{/each}
              {#each b.parts.filter((x) => x.in_play) as x (x.id)}<option value={x.id}>{x.label}</option>{/each}
            </select>
            <select bind:value={touchTarget} aria-label="{b.name}: whom or what">
              <option value="">whom or what…</option>
              {#each view.bodies.filter((x) => x.id !== b.id) as o (o.id)}<option value={o.id}>{o.name}</option>{/each}
              {#each view.anchors as a (a)}<option value={'anchor:' + a}>the {a}</option>{/each}
            </select>
            {#if touchTarget && !touchTarget.startsWith('anchor:')}
              <select bind:value={touchRegion} aria-label="{b.name}: where on them">
                <option value="">anywhere</option>
                {#each pack?.regions ?? [] as r (r)}<option value={r}>{regionWords(r)}</option>{/each}
                {#each view.bodies.find((x) => x.id === touchTarget)?.parts.filter((x) => x.in_play) ?? [] as x (x.id)}<option value={x.id}>{x.label}</option>{/each}
              </select>
            {/if}
            <button aria-label="{b.name}: do the touch" type="button" class="mini" disabled={!touchTarget || busy} onclick={() => touch(b)}>Do</button>
          </div>

          <span class="k-label">Own parts</span>
          {#each b.parts as x (x.id)}
            <div class="line" class:dim={!x.in_play}>
              <span>
                {x.label}{Object.keys(x.attrs).length ? ' · ' + Object.entries(x.attrs).map(([k, v]) => `${k.replace(/_/g, ' ')} ${v}`).join(', ') : ''}
                {#if !x.in_play}<span class="sub"> (not in this scene)</span>{/if}
                {#if x.card}<span class="sub" title={x.card}> · from the card</span>{/if}
              </span>
              <button type="button" class="mini" aria-label="Remove {x.label}" onclick={() => dropPart(b, x.def)}>Remove</button>
            </div>
          {:else}
            <span class="sub">Only the usual body.</span>
          {/each}
          <form class="add" onsubmit={(e) => (e.preventDefault(), addPart(b))}>
            <input bind:value={partText} placeholder="a part from a pack, or shoulder for more arms" aria-label="{b.name}: a part to add" />
            <input type="number" min="1" max="8" bind:value={partCount} aria-label="{b.name}: how many" class="num" />
            <button aria-label="{b.name}: add the part" type="submit" class="mini" disabled={!partText.trim() || busy}>Add</button>
          </form>
          {#if b.sensing}
            <div class="row">
              <span class="sub">Feels: {b.sensing}</span>
              <button aria-label="{b.name}: back to rest" type="button" class="mini" disabled={busy} onclick={() => edit(() => bodyEase(sid(), b.id))}>Back to rest</button>
            </div>
          {/if}
          {#if b.parts.length || picked[b.id]}
            <form class="add wrap" onsubmit={(e) => (e.preventDefault(), setAttr(b))}>
              <select bind:value={attrPart} aria-label="{b.name}: which part">
                <option value="">part…</option>
                {#if picked[b.id]}<option value={picked[b.id]}>{regionWords(picked[b.id])} (picked)</option>{/if}
                {#each b.parts.filter((x) => x.in_play) as x (x.id)}<option value={x.id}>{x.label}</option>{/each}
              </select>
              <input bind:value={attrKey} placeholder="attribute" aria-label="{b.name}: attribute" />
              <input bind:value={attrValue} placeholder="value (blank clears)" aria-label="{b.name}: value" />
              <button aria-label="{b.name}: set the attribute" type="submit" class="mini" disabled={!attrPart || !attrKey.trim() || busy}>Set</button>
            </form>
          {/if}
          <button aria-label="{b.name}: read the card's parts again" type="button" class="quiet mini" onclick={() => edit(() => bodyPort(sid(), b.id))}>Read the card's parts again</button>
          {#if view.adult_ok}
            <label class="field inline"
              ><span class="k-label">Age</span>
              <input
                type="number"
                min="0"
                step="1"
                value={b.age ?? ''}
                disabled={busy}
                aria-label="Age of {b.name}"
                onchange={(e) => {
                  const t = e.currentTarget.value.trim();
                  const n = t === '' ? null : Math.floor(Number(t));
                  if (n === null || (Number.isFinite(n) && n >= 0)) edit(() => bodyAge(sid(), b.id, n));
                }}
              />
              <span class="sub"
                >{b.adult ? 'Adult (18 or over).' : b.age === null ? `No age stated${b.age_note && b.age_note !== 'not stated' ? `: ${b.age_note}` : ''}. Until one is, nothing in a gated family touches ${b.name}.` : `Under 18: nothing in a gated family touches ${b.name}.`}</span
              ></label
            >
            {#if gatedFamilies.some((f) => f.declared)}
              <label class="check-row">
                <input aria-label="Keep {b.name} out" type="checkbox" checked={b.out} disabled={busy} onchange={(e) => keepOut(b, e.currentTarget.checked)} />
                <span>Keep {b.name} out of the gated families in this scene</span>
              </label>
            {/if}
          {/if}

          <label class="field inline"
            ><span class="k-label">Load</span>
            <span class:over={b.tier === 'overloaded'}>{b.load_kg.toFixed(1)} kg of</span>
            <input type="number" min="1" max="500" value={b.capacity_kg} onchange={(e) => setCapacity(b, Number(e.currentTarget.value))} aria-label="What {b.name} can carry, in kg" />
            <span>kg · {b.tier}</span>
          </label>
        {/if}
      </section>
    {/each}

    {#if view.adult_ok && gatedFamilies.length}
      <span class="k-label block-label">In this scene</span>
      <span class="sub">Gated families are trackable once allowed in Settings; tick one to bring it into this scene. Only adults not kept out take part.</span>
      {#each gatedFamilies as f (f.id)}
        <label class="check-row">
          <input aria-label="Declare {f.label}" type="checkbox" checked={f.declared} disabled={busy} onchange={(e) => declare(f.id, e.currentTarget.checked)} />
          <span>{f.label}{f.parts.length ? ` · ${f.parts.join(', ')}` : ''}</span>
        </label>
      {/each}
    {/if}

    {#if view.distances.length}
      <span class="k-label block-label">Distances</span>
      {#each view.distances as d (d.a + d.b)}
        <label class="line">
          <span>{nameOf(d.a)} – {nameOf(d.b)}</span>
          <select aria-label="Distance between {nameOf(d.a)} and {nameOf(d.b)}" value={d.range} onchange={(e) => setRange(d.a, d.b, e.currentTarget.value as Range)}>
            {#each ['contact', 'adjacent', 'near', 'far'] as const as r (r)}<option value={r} disabled={r === 'contact'}>{RANGE_WORDS[r]}</option>{/each}
          </select>
        </label>
      {/each}
    {/if}

    <span class="k-label block-label">In the room</span>
    <div class="chips">
      {#each view.anchors as a (a)}<span class="chip static">{a}</span>{/each}
    </div>
    <form class="add" onsubmit={(e) => (e.preventDefault(), addAnchor())}>
      <input bind:value={anchorText} placeholder="wall, table, rail…" aria-label="A thing in the room" />
      <button aria-label="Add the thing to the room" type="submit" class="mini" disabled={!anchorText.trim()}>Add</button>
    </form>

    <span class="k-label block-label">Claim</span>
    <form class="add" onsubmit={(e) => (e.preventDefault(), claimText.trim() && act(claimText.trim()))}>
      <input bind:value={claimText} placeholder="Name: verb(…)" aria-label="A claim, as the cast writes them" />
      <button aria-label="Do the claim" type="submit" class="mini" disabled={!claimText.trim() || busy}>Do</button>
    </form>
    {#if pack}
      <details>
        <summary aria-label="The verbs" class="sub">The verbs</summary>
        <pre class="mono">{pack.verbs}</pre>
      </details>
    {/if}

    <details>
      <summary aria-label="What the cast reads" class="sub">What the cast reads</summary>
      <pre class="mono">{view.block}</pre>
    </details>
    <details>
      <summary aria-label="Record" class="sub">Record ({view.log.length})</summary>
      {#each view.log as l (l.n)}
        <div class="log" class:refusedline={l.refused}><span>{l.words}</span><span class="sub">{SOURCE_WORDS[l.source] ?? l.source}</span></div>
      {/each}
    </details>
    {#if view.overrides?.length}
      <details>
        <summary aria-label="Forced" class="sub">Forced ({view.overrides.length})</summary>
        {#each view.overrides as o (o.n)}
          <div class="log"><span>{o.claim}{o.say ? `, though ${o.say}` : ''}</span><span class="sub">forced by {o.by_name}</span></div>
        {/each}
      </details>
    {/if}

    <button aria-label="Stop tracking bodies" type="button" class="quiet off-btn" onclick={() => track(false)}>Stop tracking bodies</button>
  {/if}
</div>

<style>
  .dim {
    opacity: 0.55;
  }
  .num {
    width: 4em;
  }
  .check-row {
    display: flex;
    gap: 8px;
    align-items: flex-start;
  }
  .bodies {
    display: flex;
    flex-direction: column;
    gap: 8px;
    font-size: 13px;
    color: var(--ink);
  }
  .lead {
    margin: 0;
    font-size: 14px;
  }
  .sub {
    font-size: 12px;
    color: var(--muted);
  }
  .center {
    text-align: center;
  }
  .err {
    margin: 0;
    color: var(--hostile);
  }
  .primary {
    padding: 9px 0;
    font-weight: 700;
    color: var(--bg);
    background: var(--ink);
    border: 0;
    border-radius: var(--r-input);
    cursor: pointer;
  }
  .refused {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 10px;
    border-left: 3px solid var(--kyma);
    background: color-mix(in srgb, var(--kyma) 8%, transparent);
    border-radius: 4px;
  }
  .code {
    font: 500 11px var(--mono);
    color: var(--muted);
  }
  .row {
    display: flex;
    gap: 6px;
  }
  button {
    font: inherit;
    color: var(--ink);
    background: var(--raise);
    border: 1.5px solid var(--edge);
    border-radius: 8px;
    padding: 3px 9px;
    cursor: pointer;
  }
  button.quiet {
    border-color: transparent;
    background: transparent;
    color: var(--ink2);
    text-decoration: underline dotted;
  }
  button.mini {
    font-size: 12px;
    padding: 2px 8px;
  }
  .card {
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .card.open {
    padding-bottom: 10px;
  }
  .card > :not(.card-head) {
    margin: 0 10px;
  }
  .card-head {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 1px;
    width: 100%;
    text-align: left;
    border: 0;
    border-radius: 10px;
    background: transparent;
    padding: 8px 10px;
  }
  .posture {
    color: var(--ink2);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .field.inline {
    flex-direction: row;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }
  .field.inline input {
    width: 64px;
  }
  .over {
    color: var(--hostile);
    font-weight: 700;
  }
  .two {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }
  select,
  input {
    font: inherit;
    font-size: 12.5px;
    color: var(--ink);
    background: var(--raise);
    border: 1.5px solid var(--edge);
    border-radius: 8px;
    padding: 3px 6px;
    min-width: 0;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .chip {
    font-size: 11.5px;
    padding: 1px 8px;
    border-radius: var(--r-chip, 10px);
  }
  .chip.off {
    border-style: dashed;
    color: var(--muted);
  }
  .chip.static {
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 1px 8px;
    font-size: 12px;
  }
  .line {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 6px;
  }
  .line.weird span {
    color: var(--hostile);
  }
  .add {
    display: flex;
    gap: 4px;
    align-items: center;
  }
  .add.wrap {
    flex-wrap: wrap;
  }
  .add input {
    flex: 1;
  }
  .block-label {
    margin-top: 6px;
    border-top: 1px solid var(--line);
    padding-top: 10px;
  }
  .mono {
    font: 11px/1.45 var(--mono);
    white-space: pre-wrap;
    color: var(--ink2);
    margin: 4px 0 0;
  }
  .log {
    display: flex;
    flex-direction: column;
    padding: 3px 0;
    border-bottom: 1px solid var(--line);
  }
  .refusedline span:first-child {
    color: var(--muted);
  }
  .off-btn {
    align-self: flex-start;
    margin-top: 6px;
  }
</style>
