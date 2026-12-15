// The stage's own calls and copy: beats for a scene (designer view) and the
// wrap line that ends a session. Shapes mirror src-tauri/src/scenes.rs.

import { invoke, isTauri } from '@tauri-apps/api/core';
import type { CanonView, SessionView } from '$lib/kyma/chat';

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri()
    ? invoke<T>(cmd, args)
    : Promise.reject(new Error('Sessions run in the Kyma app, not a plain browser tab.'));

/** A scene's beat as the session stands: waiting for its cue, told, or told as a test. */
export interface BeatNow {
  key: string;
  name: string;
  /** The cue in plain words: "turn 8", "when Food Supply is low". */
  cue: string;
  state: 'waiting' | 'fired' | 'test-fired';
  /** The line that told the beat, once it has. */
  message_id: string | null;
}

export const sceneBeats = (sessionId: string) => call<BeatNow[]>('scene_beats', { sessionId });
/** Tell a beat now, as the engine would. `test`: the line is tagged ◇ TEST. */
export const sceneBeatFire = (sessionId: string, key: string, test: boolean) =>
  call<SessionView>('scene_beat_fire', { sessionId, key, test });

const NUM = [
  'no', 'one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight', 'nine', 'ten',
  'eleven', 'twelve', 'thirteen', 'fourteen', 'fifteen', 'sixteen', 'seventeen', 'eighteen', 'nineteen', 'twenty'
];

const cap = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

/** A count in words up to twenty, digits after that. */
export function numberWord(n: number): string {
  return NUM[n] ?? String(n);
}

/** The subject most accepted facts are about: the most often named, the first to appear on a tie. */
/** What waits for the player: suggested facts outside a two-versions pair, plus each pair once. */
export function waitingOf(v: CanonView): number {
  const paired = new Set(v.contradictions.flat());
  return v.facts.filter((f) => f.state === 'suggested' && !paired.has(f.id)).length + v.contradictions.length;
}

export function topSubject(subjects: string[]): string | null {
  const counts = new Map<string, number>();
  for (const s of subjects) counts.set(s, (counts.get(s) ?? 0) + 1);
  let best: string | null = null;
  let most = 0;
  for (const [s, n] of counts) {
    if (n > most) {
      best = s;
      most = n;
    }
  }
  return best;
}

/** A subject inside a sentence: kept when every word is capitalised (a name), else lowercase at the front ("the bell"). */
function inSentence(subject: string): string {
  const allCaps = subject.split(/\s+/).every((w) => /^[A-Z]/.test(w));
  if (allCaps) return subject;
  const s = subject.charAt(0).toLowerCase() + subject.slice(1);
  // "about bell" reads as a slip; "about the bell" doesn't. A subject with its own article or owner keeps it.
  return /^(the|a|an|his|her|its|their|my|your|our)\s/.test(s) ? s : `the ${s}`;
}

/**
 * The wrap's one line from Kyma: how many facts are true now, what most of
 * them are about, and how many still wait for the player.
 */
export function wrapLine(accepted: number, waiting: number, subject: string | null): string {
  if (accepted === 0 && waiting === 0) return 'Nothing new was written down this session.';

  const waits = waiting === 0 ? '' : ` ${cap(numberWord(waiting))} ${waiting === 1 ? 'is' : 'are'} still waiting for you.`;
  const about = subject ? inSentence(subject) : '';

  if (accepted === 0) return `Nothing is true yet.${waits}`;
  if (accepted === 1) return `One thing is true now${about ? `, about ${about}` : ''}.${waits}`;
  const head = `${cap(numberWord(accepted))} things are true now${about ? `, most of them about ${about}` : ''}.`;
  return `${head}${waits}`;
}
