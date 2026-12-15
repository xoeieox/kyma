// Background reading, shared by the roster and the cast view (Scene engine
// S2, SCENE-ENGINE §3.5). Listens once for `readings-changed`; `finished`
// counts completed reads so pages can reload what they show.

import * as api from './api';
import type { QueueView, ReadingLabel } from './contracts';

export type ReadState = ReadingLabel | 'reading' | 'queued' | 'waiting' | 'failed';

class ReadingQueue {
  q = $state<QueueView>({ reading: null, queued: [], failed: [], lane: null });
  /** Bumps each time a read finishes (or fails). */
  finished = $state(0);
  private started = false;
  private events = 0;

  start() {
    if (this.started) return;
    this.started = true;
    api.readingsStatus().then((q) => this.set(q), () => {});
    api.onReadingsChanged((q) => {
      this.events++;
      this.set(q);
    });
  }

  // A read finished when someone leaves the busy set (being read or queued).
  // Counting it this way also holds when a request's reply lands after the
  // worker's own event and briefly shows an older state.
  private set(q: QueueView) {
    const busy = (x: QueueView) => [x.reading, ...x.queued].filter(Boolean);
    const now = new Set(busy(q));
    if (busy(this.q).some((id) => !now.has(id))) this.finished++;
    this.q = q;
  }

  /** What to show for a character, given its stored reading label. */
  stateOf(id: string, label: ReadingLabel): ReadState {
    if (this.q.reading === id) return 'reading';
    if (this.q.failed.some((f) => f.character_id === id)) return 'failed';
    if (this.q.queued.includes(id)) return this.q.lane ? 'queued' : 'waiting';
    return label;
  }

  errorOf(id: string) {
    return this.q.failed.find((f) => f.character_id === id)?.error ?? '';
  }

  async request(ids: string[] | null, again = false) {
    const seen = this.events;
    const q = await api.requestReading(ids, again);
    // The worker may already have moved on; its event is the newer state.
    if (this.events === seen) this.set(q);
  }
}

export const readingQueue = new ReadingQueue();

/** The words for a reading state. */
export const READ_WORDS: Record<ReadState, string> = {
  reading: 'Reading…',
  queued: 'Waiting to be read',
  waiting: 'Not read yet',
  failed: 'Couldn’t read',
  none: 'Not read yet',
  inherited: 'Reading from an earlier version',
  authored: 'Your reading',
  assisted: 'Kyma’s reading, reviewed',
  unreviewed: 'Kyma’s reading, not reviewed'
};
