<script lang="ts">
  // The entity tracker's silhouette (v0.2 §5): a front-view figure from the
  // rig, its right side on the viewer's left. Weight-bearing regions are
  // filled, worn things ringed (a dashed red ring is worn somewhere odd),
  // held items marked on the hand, contacts outlined. Low postures lie the
  // figure down, mid ones fold the legs. Clicking a region selects it.
  import type { BodyCard, ContactView } from '$lib/kyma/body';
  import { regionWords, wornOn } from '$lib/kyma/body';

  interface Props {
    body: BodyCard;
    contacts: ContactView[];
    /** How high the posture stands: high, mid, low. */
    height: string;
    selected: string | null;
    onpick: (region: string) => void;
  }

  let { body, contacts, height, selected, onpick }: Props = $props();

  type Shape =
    | { k: 'c'; cx: number; cy: number; r: number }
    | { k: 'e'; cx: number; cy: number; rx: number; ry: number }
    | { k: 'r'; x: number; y: number; w: number; h: number; rx?: number };

  // Character's right on the viewer's left; `m` mirrors x for the left side.
  const m = (x: number, w = 0) => 120 - x - w;
  const paired = (
    id: string,
    s: Shape
  ): [string, Shape][] => {
    const left: Shape =
      s.k === 'r' ? { ...s, x: m(s.x, s.w) } : { ...s, cx: m(s.cx) };
    return [
      [`${id}_r`, s],
      [`${id}_l`, left]
    ];
  };
  const SHAPES: [string, Shape][] = [
    ['back', { k: 'r', x: 41, y: 42, w: 38, h: 50, rx: 8 }],
    ['head', { k: 'c', cx: 60, cy: 22, r: 14 }],
    ['face', { k: 'e', cx: 60, cy: 25, rx: 8, ry: 9 }],
    ...paired('ear', { k: 'c', cx: 45, cy: 23, r: 3 }),
    ['neck', { k: 'r', x: 55, y: 36, w: 10, h: 8, rx: 2 }],
    ...paired('shoulder', { k: 'c', cx: 40, cy: 50, r: 6 }),
    ['chest', { k: 'r', x: 44, y: 44, w: 32, h: 30, rx: 6 }],
    ['waist', { k: 'r', x: 46, y: 74, w: 28, h: 16, rx: 4 }],
    ...paired('upper_arm', { k: 'r', x: 31, y: 55, w: 9, h: 24, rx: 4 }),
    ...paired('elbow', { k: 'c', cx: 35.5, cy: 82, r: 4 }),
    ...paired('forearm', { k: 'r', x: 31, y: 86, w: 9, h: 21, rx: 4 }),
    ...paired('wrist', { k: 'r', x: 31, y: 108, w: 9, h: 5, rx: 2 }),
    ...paired('hand', { k: 'e', cx: 35.5, cy: 119, rx: 6, ry: 6.5 }),
    ...paired('fingers', { k: 'r', x: 31, y: 126, w: 9, h: 6, rx: 2 }),
    ...paired('thigh', { k: 'r', x: 46, y: 91, w: 13, h: 38, rx: 5 }),
    ...paired('knee', { k: 'c', cx: 52.5, cy: 134, r: 5 }),
    ...paired('calf', { k: 'r', x: 43, y: 142, w: 3.5, h: 30, rx: 1.5 }),
    ...paired('shin', { k: 'r', x: 47, y: 140, w: 11, h: 38, rx: 4 }),
    ...paired('ankle', { k: 'r', x: 47, y: 179, w: 11, h: 6, rx: 2 }),
    ...paired('foot', { k: 'e', cx: 51, cy: 191, rx: 8, ry: 5 })
  ];

  const LEGS = new Set(['thigh', 'knee', 'calf', 'shin', 'ankle', 'foot']);
  const isLeg = (id: string) => LEGS.has(id.replace(/_[lr]$/, ''));

  // Each region shows its outermost piece; a garment rings everything it covers.
  const worn = $derived(new Map(SHAPES.map(([id]) => [id, wornOn(body.worn, id)[0]] as const).filter(([, w]) => w)));
  const heldHands = $derived(new Set(body.held.flatMap((h) => h.hands)));
  const support = $derived(new Set(body.support));
  /** My limbs on something, and my regions someone else has hold of. */
  const using = $derived(new Set(contacts.filter((c) => c.from === body.id).map((c) => c.limb)));
  const takenBy = $derived(new Map(contacts.filter((c) => c.to === body.id && c.region).map((c) => [c.region as string, c])));

  function tip(id: string): string {
    const bits = [regionWords(id)];
    if (support.has(id)) bits.push('bears weight');
    const on = wornOn(body.worn, id);
    if (on.length) bits.push(`wears ${on.map((w) => w.label + (w.weird ? ' (odd place)' : '')).join(' over ')}`);
    const h = body.held.find((x) => x.hands.includes(id));
    if (h) bits.push(`holds ${h.label}`);
    if (using.has(id)) bits.push('in contact');
    const t = takenBy.get(id);
    if (t) bits.push(t.pin ? 'pinned here' : 'held here');
    return bits.join(' · ');
  }

  const legFold = $derived(height === 'mid' ? 'translate(0 90) scale(1 0.62) translate(0 -90)' : '');
  const lie = $derived(height === 'low' ? 'rotate(90 120 120)' : '');
</script>

<svg viewBox="0 0 240 240" class="sil" role="group" aria-label="{body.name}'s body">
  <g transform={lie}>
    <g transform="translate(60 18)">
      {#each SHAPES as [id, s] (id)}
        {@const cls = [
          'reg',
          id === 'back' ? 'back' : '',
          support.has(id) ? 'support' : '',
          worn.has(id) ? (worn.get(id)?.weird ? 'weird' : 'worn') : '',
          heldHands.has(id) ? 'held' : '',
          using.has(id) ? 'using' : '',
          takenBy.has(id) ? (takenBy.get(id)?.pin ? 'pinned' : 'taken') : '',
          selected === id ? 'sel' : ''
        ]
          .filter(Boolean)
          .join(' ')}
        <g transform={isLeg(id) ? legFold : ''}>
          {#if s.k === 'c'}
            <circle class={cls} cx={s.cx} cy={s.cy} r={s.r} role="button" tabindex="-1" aria-label={tip(id)} onclick={() => onpick(id)} onkeydown={(e) => e.key === 'Enter' && onpick(id)}><title>{tip(id)}</title></circle>
          {:else if s.k === 'e'}
            <ellipse class={cls} cx={s.cx} cy={s.cy} rx={s.rx} ry={s.ry} role="button" tabindex="-1" aria-label={tip(id)} onclick={() => onpick(id)} onkeydown={(e) => e.key === 'Enter' && onpick(id)}><title>{tip(id)}</title></ellipse>
          {:else}
            <rect class={cls} x={s.x} y={s.y} width={s.w} height={s.h} rx={s.rx ?? 0} role="button" tabindex="-1" aria-label={tip(id)} onclick={() => onpick(id)} onkeydown={(e) => e.key === 'Enter' && onpick(id)}><title>{tip(id)}</title></rect>
          {/if}
        </g>
      {/each}
    </g>
  </g>
  <text x="14" y="232" class="side">R</text>
  <text x="220" y="232" class="side">L</text>
</svg>

<style>
  .sil {
    width: 100%;
    max-width: 280px;
    display: block;
    margin: 0 auto;
  }
  .reg {
    fill: var(--line);
    stroke: var(--edge);
    stroke-width: 0.8;
    cursor: pointer;
  }
  .reg.back {
    fill: none;
    stroke-dasharray: 2 2;
  }
  .reg.support {
    fill: var(--ink2);
  }
  .reg.worn {
    stroke: var(--acc);
    stroke-width: 2;
  }
  .reg.weird {
    stroke: var(--hostile);
    stroke-width: 2;
    stroke-dasharray: 2 1.5;
  }
  .reg.held {
    fill: var(--acc);
  }
  .reg.using {
    stroke: var(--pc);
    stroke-width: 2.4;
  }
  .reg.taken {
    fill: color-mix(in srgb, var(--hostile) 45%, var(--line));
  }
  .reg.pinned {
    fill: var(--hostile);
  }
  .reg.sel {
    stroke: var(--focus);
    stroke-width: 2.6;
  }
  .side {
    font: 500 10px var(--mono);
    fill: var(--muted);
  }
</style>
