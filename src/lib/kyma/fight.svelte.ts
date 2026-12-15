// One fight's state for the session screen (handoff §6: the screen morphs,
// it never opens a window). The party column, the opposition column, the
// strip and the composer all read this; the engine decides every number.
import {
  getEncounter,
  startEncounter,
  sayInEncounter,
  declareEncounter,
  resolveEncounter,
  handEncounter,
  asideInEncounter,
  endEncounter,
  restEncounter,
  setSheet,
  activeId,
  listMonsters,
  keepMonster,
  saveMonster,
  forgetMonster,
  placeMonsters,
  draftMonsters,
  overlayDraft,
  overlayAccept,
  type OverlayDraft,
  type EncounterView,
  type MonsterIn,
  type MonsterDraft,
  type Monster,
  type Monsters,
  type CombatSheet,
  type Fighter
} from '$lib/kyma/encounter';
import { listKinds, draftFacet, type Kind } from '$lib/kyma/monsters/api';
import { getRules, setRule, applyPreset, type TableRules, type RuleChange } from '$lib/kyma/rules';

const snap = <T>(v: T): T => JSON.parse(JSON.stringify(v));

export class Fight {
  view = $state<EncounterView | null>(null);
  mons = $state<Monsters>({ here: [], saved: [] });
  /** Your monster kinds on your roster (Create › Monster). */
  kinds = $state<Kind[]>([]);
  /** Kyma's suggestions, waiting for Accept. */
  drafts = $state<MonsterDraft[]>([]);
  /** Who will be on the opposition side when the fight begins. */
  lineup = $state<MonsterDraft[]>([]);
  /** Party numbers being edited before the fight. */
  sheets = $state<Record<string, CombatSheet>>({});
  reading = $state<OverlayDraft[]>([]);
  /** This session's table rules (what its mods let it switch), and what the last preset changed. */
  rules = $state<TableRules | null>(null);
  ruleChanges = $state<RuleChange[]>([]);
  error = $state('');
  busy = $state(false);
  drafting = $state(false);
  converting = $state(false);
  /** The columns are open to choose who fights. */
  setup = $state(false);
  asDm = $state(false);
  /** The card open for its numbers: a party id, or `foe:<index>` in the lineup. */
  editing = $state<string | null>(null);
  /** Whose full sheet is open (double-click in a fight). */
  sheetOf = $state<string | null>(null);
  /** The side whose column widens for the open sheet. */
  get sheetSide(): 'party' | 'opposition' | null {
    return this.st?.fighters.find((f) => f.entrant.id === this.sheetOf)?.entrant.side ?? null;
  }
  /** Each column wide, with every fighter's details (D-155). Both can be wide at once. */
  wide = $state<{ party: boolean; opposition: boolean }>({ party: false, opposition: false });
  /** A column is wide: by its toggle, or for the sheet open in it. */
  isWide(side: 'party' | 'opposition') {
    return this.wide[side] || this.sheetSide === side;
  }
  /** What the engine is doing now: the others deciding, or the round resolving. */
  resolving = $state<'declare' | 'resolve' | null>(null);
  private original: Record<string, string> = {};
  private suggested = false;

  constructor(
    readonly sessionId: string,
    private hooks: { settled: () => Promise<void>; voice: () => void }
  ) {}

  get st() {
    return this.view?.state ?? null;
  }
  get active() {
    return !!this.st?.active;
  }
  /** The columns are showing: choosing who fights, or fighting. */
  get open() {
    return this.setup || this.active;
  }
  /** Whose action the engine resolves next. */
  get now() {
    return this.st ? activeId(this.st) : null;
  }
  /** Whose turn the screen marks: the fighter resolving, or whom you choose for. */
  get marked() {
    return this.resolving === 'resolve' ? this.now : (this.view?.choosing ?? null);
  }
  /** Whom you choose for: your character, or as DM a monster. */
  get actor(): Fighter | undefined {
    return this.st?.fighters.find((f) => f.entrant.id === this.view?.choosing);
  }
  /** It's your move to choose (D-139: you choose only your own). */
  get mine() {
    return !!this.view?.acting && !!this.actor;
  }
  /** What the fight is doing while you wait, in words. */
  get working(): string {
    if (this.resolving === 'declare') return `Everyone is deciding round ${this.st?.round ?? ''}…`;
    if (this.resolving === 'resolve') return `Resolving round ${this.st?.round ?? ''} in initiative order…`;
    return this.busy ? 'Kyma is reading your move…' : '';
  }
  /** What a fighter means to do this round, telegraphed (D-144). */
  intentOf(id: string) {
    return this.view?.intents.find((i) => i.actor === id) ?? null;
  }
  get party() {
    return this.st?.fighters.filter((f) => f.entrant.side === 'party') ?? [];
  }
  get foes() {
    return this.st?.fighters.filter((f) => f.entrant.side === 'opposition') ?? [];
  }
  get plain() {
    return (this.view?.candidates ?? []).filter((c) => c.id !== 'player' && !c.source);
  }

  async load() {
    try {
      this.view = await getEncounter(this.sessionId);
      this.mons = await listMonsters(this.sessionId);
      this.kinds = (await listKinds()).filter((k) => k.saved);
      this.rules = await getRules(this.sessionId);
      this.sheets = Object.fromEntries(this.view.candidates.map((c) => [c.id, snap(c.sheet)]));
    } catch (e) {
      this.error = String(e);
    }
  }

  private async run(f: () => Promise<void>) {
    if (this.busy) return;
    this.busy = true;
    this.error = '';
    try {
      await f();
    } catch (e) {
      this.error = String(e);
      await this.load();
    } finally {
      this.busy = false;
      this.resolving = null;
    }
  }

  /** Open the columns to set up a fight; Kyma reads the story for who's against you. */
  openSetup() {
    this.setup = true;
    this.load().then(() => {
      if (!this.suggested && !this.lineup.length && !this.drafts.length) {
        this.suggested = true;
        this.draft('', false);
      }
    });
  }
  closeSetup() {
    this.setup = false;
    this.editing = null;
  }

  /**
   * Rounds (F1, D-138): the others declare, you choose, the engine resolves
   * in initiative order, and one reply narrates the round once the next
   * round's intents are shown. Stops where you have to choose.
   */
  private async carryOn() {
    let voice = false;
    for (let guard = 0; guard < 12 && this.view?.state.active; guard++) {
      const phase = this.view.phase;
      if (phase === 'declare') {
        this.resolving = 'declare';
        this.view = await declareEncounter(this.sessionId);
      } else if (phase === 'resolve') {
        this.resolving = 'resolve';
        const r = await resolveEncounter(this.sessionId);
        this.view = r.view;
        voice ||= r.voice;
      } else break;
      await this.hooks.settled();
    }
    this.resolving = null;
    if (voice) this.hooks.voice();
  }

  begin = () =>
    this.run(async () => {
      this.view = await startEncounter(this.sessionId, snap(this.lineup).map(this.asIn), this.asDm);
      this.setup = false;
      this.editing = null;
      this.lineup = [];
      await this.hooks.settled();
      await this.carryOn();
    });

  /**
   * Your move, in your own words. Kyma reads its kind, which move, on whom
   * and how well it's described; nothing rolls until everyone has chosen.
   * 'talk' when the line isn't a move, so the caller sends it as a line.
   */
  async say(text: string, move: string | null, target: string | null): Promise<'acted' | 'talk' | 'failed'> {
    let acted = true;
    await this.run(async () => {
      const r = await sayInEncounter(this.sessionId, text, move, target);
      this.view = r.view;
      acted = r.acted;
      if (!acted) return;
      await this.hooks.settled();
      await this.carryOn();
    });
    return this.error ? 'failed' : acted ? 'acted' : 'talk';
  }

  stop = () =>
    this.run(async () => {
      this.view = await endEncounter(this.sessionId);
      await this.hooks.settled();
    });

  resume = () => this.run(() => this.carryOn());

  setRule = (rule: string, value: string | null) =>
    this.run(async () => {
      this.ruleChanges = [];
      this.rules = await setRule(this.sessionId, rule, value);
    });

  usePreset = (preset: string) =>
    this.run(async () => {
      const r = await applyPreset(this.sessionId, preset);
      this.rules = r.rules;
      this.ruleChanges = r.changed;
    });

  /** Anyone on the party side who was hurt in the last fight (HP carries over). */
  get hurt() {
    return !this.active && (this.st?.fighters ?? []).some((f) => f.entrant.side === 'party' && f.hp < f.entrant.sheet.hp);
  }

  /** Rest between fights: everyone mends, wounds included. */
  rest = () =>
    this.run(async () => {
      this.view = await restEncounter(this.sessionId, null, 'a rest');
      await this.hooks.settled();
    });

  /** Out of character: to Kyma, never the cast (r4 §2.2). Kyma may take monsters over for a DM. */
  aside = (text: string) =>
    this.run(async () => {
      this.view = await asideInEncounter(this.sessionId, text);
      await this.hooks.settled();
      await this.carryOn();
    });

  /** As DM, hand a monster to Kyma or take it back (D-153). */
  hand = (id: string, kyma: boolean) =>
    this.run(async () => {
      this.view = await handEncounter(this.sessionId, [id], kyma);
      await this.hooks.settled();
      await this.carryOn();
    });

  asIn = (m: MonsterDraft | Monster): MonsterIn => ({ name: m.name, hp: m.sheet.hp, ac: m.sheet.ac, init: m.sheet.init ?? 0, actions: snap(m.sheet.actions), note: m.note, kind_id: m.kind_id ?? null });
  /** Into the lineup; a second of the same name becomes "Goblin 2". */
  add = (m: MonsterDraft | Monster) => {
    const base = m.name.replace(/ \d+$/, '');
    const taken = new Set(this.lineup.map((x) => x.name));
    let name = m.name;
    for (let n = 2; taken.has(name); n++) name = `${base} ${n}`;
    this.lineup = [...this.lineup, { name, note: m.note, sheet: snap(m.sheet), kind_id: m.kind_id ?? null }];
  };
  /** One more of a kind. A kind with no stat block yet gets one drafted by
   *  Kyma from its words, waiting for you to accept like any draft. */
  placeKind = (k: Kind) =>
    this.run(async () => {
      try {
        this.mons = await placeMonsters(this.sessionId, k.id, 1);
        const m = [...this.mons.here].reverse().find((x) => x.kind_id === k.id);
        if (m) this.add(m);
      } catch (e) {
        if (!String(e).includes('no combat sheet')) throw e;
        const core = (await draftFacet(k.id, 'combat', 'core')) as Partial<CombatSheet>;
        const sheet = { hp: 10, ac: 11, init: 0, actions: [], ...core } as CombatSheet;
        this.drafts = [...this.drafts, { name: k.name, note: k.words.what, sheet, kind_id: k.id }];
      }
    });
  drop = (i: number) => {
    this.lineup = this.lineup.filter((_, j) => j !== i);
    this.editing = null;
  };

  async draft(wish: string, fromRoster: boolean) {
    if (this.drafting) return;
    this.drafting = true;
    this.error = '';
    try {
      this.drafts = [...this.drafts, ...(await draftMonsters(this.sessionId, wish, fromRoster))];
    } catch (e) {
      this.error = String(e);
    } finally {
      this.drafting = false;
    }
  }

  blank = () => {
    this.drafts = [...this.drafts, { name: '', note: '', sheet: { hp: 10, ac: 11, init: 0, actions: [{ name: 'Strike', bonus: 2, amount: 4, dice: '1d6+1', reach: 'engaged' }] } }];
  };

  accept = (i: number) =>
    this.run(async () => {
      const d = this.drafts[i];
      this.mons = await keepMonster(this.sessionId, snap(d));
      this.drafts = this.drafts.filter((_, j) => j !== i);
      this.add(d);
    });
  setAside = (i: number) => (this.drafts = this.drafts.filter((_, j) => j !== i));

  keepSaved = (m: Monster) =>
    this.run(async () => {
      this.mons = await saveMonster(this.sessionId, m.id, !m.saved);
    });
  forget = (m: Monster) =>
    this.run(async () => {
      this.mons = await forgetMonster(this.sessionId, m.id);
    });

  saveSheet = (id: string) =>
    this.run(async () => {
      this.sheets[id] = await setSheet(id, snap(this.sheets[id]));
      this.editing = null;
      await this.load();
    });

  async convert(ids: string[] | null = null) {
    if (this.converting) return;
    this.converting = true;
    this.error = '';
    try {
      const got = await overlayDraft(this.sessionId, ids);
      this.original = { ...this.original, ...Object.fromEntries(got.map((d) => [d.id, JSON.stringify(d.sheet)])) };
      this.reading = [...this.reading.filter((r) => !got.some((g) => g.id === r.id)), ...got];
    } catch (e) {
      this.error = String(e);
    } finally {
      this.converting = false;
    }
  }
  take = (d: OverlayDraft) =>
    this.run(async () => {
      const sheet = snap(d.sheet);
      await overlayAccept(d.id, sheet, d.why, JSON.stringify(sheet) !== this.original[d.id]);
      this.reading = this.reading.filter((r) => r.id !== d.id);
      await this.load();
    });
  skip = (d: OverlayDraft) => (this.reading = this.reading.filter((r) => r.id !== d.id));
}

/** How dangerous a foe reads, from its numbers. */
export function threat(s: CombatSheet): 'Low' | 'Mid' | 'High' {
  const hit = Math.max(0, ...s.actions.map((a) => a.amount + a.bonus));
  const score = s.hp / 4 + hit + (s.ac - 10);
  return score >= 14 ? 'High' : score >= 8 ? 'Mid' : 'Low';
}

/** HP as the party can judge it of a foe: in quarters. */
export function roughly(hp: number, max: number): string {
  if (hp <= 0) return 'down';
  const q = Math.ceil((hp / (max || 1)) * 4);
  return q >= 4 ? '~full' : q === 3 ? '~¾' : q === 2 ? '~½' : '~¼';
}
