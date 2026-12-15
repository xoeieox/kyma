// Library state for Play home (Svelte 5 runes; the handoff's `library` store).

import * as api from './library';
import { needsALook } from './create/api';
import { growUnfollow } from './grow';
import type { CardView, Flag, ImportResult, Resolution } from './library';

export type ShelfKey = 'all' | 'fav' | 'play' | string;

export interface Shelf {
  key: ShelfKey;
  icon: string;
  label: string;
  /** A user flag shelf (drops onto it tag the imported cards). */
  isFlag: boolean;
}

class LibraryStore {
  cards = $state<CardView[]>([]);
  flags = $state<Flag[]>([]);
  loaded = $state(false);
  error = $state('');

  shelf = $state<ShelfKey>('all');
  /** Whose roster: everyone, what you made or imported, or who a story brought in (D-294). */
  origin = $state<'all' | 'mine' | 'met'>('all');
  view = $state<'grid' | 'list'>('grid');
  query = $state('');
  tag = $state<string | null>(null);
  reader = $state<string | null>(null);
  /** Roster selection, in click order: the cast for the next session. */
  selected = $state<string[]>([]);

  importMenu = $state(false);
  shelfMenu = $state(false);
  tagMenu = $state(false);
  dragOver = $state(false);
  importing = $state(false);
  lastImport = $state<ImportResult | null>(null);
  /** Of the last import's added cards, the ones the import check would flag. */
  lookIds = $state<string[]>([]);

  portraits = $state<Record<string, string | null>>({});

  isEmpty = $derived(this.loaded && this.cards.length === 0);

  /** The filter row appears once the story has brought someone in; before that there is nothing to filter. */
  hasMet = $derived(this.cards.some((c) => c.met_in !== null));

  shelves = $derived<Shelf[]>([
    { key: 'all', icon: '▦', label: 'All', isFlag: false },
    { key: 'fav', icon: '★', label: 'Favourites', isFlag: false },
    { key: 'play', icon: '◐', label: 'I like to play', isFlag: false },
    ...this.flags.map((f) => ({ key: f.id, icon: f.icon, label: f.label, isFlag: true }))
  ]);

  currentShelf = $derived(this.shelves.find((s) => s.key === this.shelf) ?? this.shelves[0]);

  allTags = $derived(
    [...new Set(this.cards.flatMap((c) => c.tags))].sort((a, b) => a.localeCompare(b))
  );

  visible = $derived(
    this.cards.filter((c) => {
      if (!inShelf(this.shelf, c)) return false;
      if (this.hasMet && this.origin !== 'all' && (c.met_in !== null) !== (this.origin === 'met')) return false;
      if (this.tag && !c.tags.includes(this.tag)) return false;
      const q = this.query.trim().toLowerCase();
      if (!q) return true;
      return c.name.toLowerCase().includes(q) || c.tags.some((t) => t.toLowerCase().includes(q));
    })
  );

  readerCard = $derived(this.cards.find((c) => c.id === this.reader) ?? null);

  selectedCards = $derived(
    this.selected.map((id) => this.cards.find((c) => c.id === id)).filter((c): c is CardView => !!c)
  );

  isSelected(id: string) {
    return this.selected.includes(id);
  }

  toggleSelect(id: string) {
    this.selected = this.isSelected(id) ? this.selected.filter((s) => s !== id) : [...this.selected, id];
  }

  clearSelection() {
    this.selected = [];
  }

  /** How many of the roster each chip would show (the shelf is not applied). */
  countOrigin(o: 'all' | 'mine' | 'met') {
    return this.cards.filter((c) => o === 'all' || (c.met_in !== null) === (o === 'met')).length;
  }

  /** An age set from the roster is a new version; show it in its place. */
  async setAge(id: string, years: number) {
    const edit = await api.setAge(id, years);
    await this.load();
    if (this.reader === id) this.reader = edit.id;
    return edit;
  }

  countOn(key: ShelfKey) {
    return this.cards.filter((c) => inShelf(key, c)).length;
  }

  async load() {
    try {
      const [cards, flags] = await Promise.all([api.listCards(), api.listFlags()]);
      this.cards = cards;
      this.flags = flags;
      this.error = '';
    } catch (e) {
      this.error = String(e);
    } finally {
      this.loaded = true;
    }
    for (const c of this.cards) {
      if (c.has_portrait && !(c.id in this.portraits)) this.loadPortrait(c.id);
    }
  }

  async loadPortrait(id: string) {
    this.portraits[id] = null;
    try {
      this.portraits[id] = await api.portrait(id);
    } catch {
      // A missing portrait falls back to the initial; nothing to report.
    }
  }

  async openReader(id: string) {
    this.reader = id;
    const card = this.cards.find((c) => c.id === id);
    if (card?.is_new) {
      card.is_new = false;
      await api.markSeen(id).catch(() => {});
    }
  }

  closeReader() {
    this.reader = null;
  }

  /** The flag to tag new cards with, when the current shelf is a user flag. */
  get dropShelf(): string | null {
    return this.currentShelf.isFlag ? this.currentShelf.key : null;
  }

  async importPaths(paths: string[]) {
    if (!paths.length) return;
    await this.runImport(() => api.importPaths(paths, this.dropShelf));
  }

  async importText(text: string) {
    await this.runImport(() => api.importText(text, this.dropShelf));
  }

  private async runImport(go: () => Promise<ImportResult>) {
    this.importing = true;
    this.lookIds = [];
    this.carryAnswers = {};
    try {
      this.lastImport = await go();
      const added = this.lastImport.added.map((a) => a.id);
      if (added.length) this.lookIds = await needsALook(added).catch(() => []);
      await this.load();
    } catch (e) {
      this.lastImport = {
        added: [],
        conflicts: [],
        unchanged: [],
        failed: [{ file: 'the import', reason: String(e) }],
        skipped: 0,
        shelf: null
      };
    } finally {
      this.importing = false;
    }
  }

  async resolve(action: Resolution) {
    const pending = this.lastImport?.conflicts.map((c) => c.incoming.id) ?? [];
    if (pending.length) await api.resolveImports(pending, action).catch((e) => (this.error = String(e)));
    this.lastImport = null;
    await this.load();
  }

  /** Who's answered each carry-over fork of the last import (REVIEW-D 4.3),
   *  keyed by the recompile's incoming (import) version id. */
  carryAnswers = $state<Record<string, 'carried' | 'stayed'>>({});

  /** The person answers the fork: carry puts their Kyma edits back on top,
   *  stay leaves them in history. Unanswered is stay (the safe side). */
  async carryResolve(sourceVersionId: string, carry: boolean) {
    await api.carryResolve(sourceVersionId, carry).catch((e) => (this.error = String(e)));
    this.carryAnswers = { ...this.carryAnswers, [sourceVersionId]: carry ? 'carried' : 'stayed' };
    await this.load();
  }

  /** Undo a card taking a grown character as its version: keep both (D-263). */
  async unfollow(cardId: string) {
    await growUnfollow(cardId).catch((e) => (this.error = String(e)));
    if (this.lastImport) this.lastImport = { ...this.lastImport, followed: (this.lastImport.followed ?? []).filter((f) => f.id !== cardId) };
    await this.load();
  }

  dismissToast() {
    if (this.lastImport?.conflicts.length) {
      // ✕ with a conflict waiting keeps what's already in the library.
      void this.resolve('dismiss');
    } else {
      this.lastImport = null;
      this.lookIds = [];
    }
  }

  async newFlag(label: string) {
    const f = await api.createFlag(label);
    this.flags = [...this.flags, f];
    this.shelf = f.id;
  }

  closeMenus() {
    this.importMenu = false;
    this.shelfMenu = false;
    this.tagMenu = false;
  }
}

function inShelf(key: ShelfKey, c: CardView) {
  if (key === 'all') return true;
  if (key === 'fav') return c.favorite;
  if (key === 'play') return c.like_to_play;
  return c.flags.includes(key);
}

export const library = new LibraryStore();
