<script lang="ts">
  // The Aa reading menu (handoff screen 5): text size, line length, long
  // replies, reply length; plus dialogue colour and page skin. Used as the
  // session popover and inside Settings.
  import Seg from './Seg.svelte';
  import { prefs, setPref, type ReadingPrefs } from '$lib/kyma/prefs.svelte';

  const {
    length = prefs.replyLength,
    onlength
  }: {
    /** "Ask the model for", which the session keeps per session. */
    length?: ReadingPrefs['replyLength'];
    onlength?: (v: ReadingPrefs['replyLength']) => void;
  } = $props();
</script>

<div class="rows">
  <div class="row">
    <span class="lbl">Text size</span>
    <Seg label="Text size" value={prefs.textSize} onpick={(v) => setPref('textSize', v)}
      options={[{ v: 'smaller', n: 'Smaller' }, { v: 'book', n: 'Book' }, { v: 'larger', n: 'Larger' }]} />
  </div>
  <div class="row">
    <span class="lbl">Line length</span>
    <Seg label="Line length" value={prefs.measure} onpick={(v) => setPref('measure', v)}
      options={[{ v: 'narrow', n: 'Narrow' }, { v: 'book', n: 'Book' }, { v: 'wide', n: 'Wide' }]} />
  </div>
  <div class="row">
    <span class="lbl">Long replies</span>
    <Seg label="Long replies" value={prefs.longReplies} onpick={(v) => setPref('longReplies', v)}
      options={[{ v: 'short', n: 'Short preview' }, { v: 'preview', n: 'Preview' }, { v: 'all', n: 'Show all' }]} />
    <span class="note">Long replies fold to a preview with "Read on". Your own words never fold.</span>
  </div>
  <div class="row">
    <span class="lbl">Ask the model for</span>
    <Seg label="Ask the model for" value={length}
      onpick={(v) => (onlength ? onlength(v) : setPref('replyLength', v))}
      options={[{ v: 'brief', n: 'Brief' }, { v: 'measured', n: 'Measured' }, { v: 'long', n: 'Long' }]} />
    <span class="note">
      {onlength ? 'Sent as a length hint with each turn. Saved per session.' : 'The default for new sessions.'}
    </span>
  </div>
  <div class="row">
    <span class="lbl">Dialogue</span>
    <Seg label="Dialogue" value={prefs.voices} onpick={(v) => setPref('voices', v)}
      options={[{ v: 'colour', n: 'Coloured speech' }, { v: 'plain', n: 'Plain' }]} />
    <span class="note">Actions are always italic and speech keeps its quotes.</span>
  </div>
  <div class="row">
    <span class="lbl">Page</span>
    <Seg label="Page" value={prefs.skin} onpick={(v) => setPref('skin', v)}
      options={[{ v: 'light', n: 'Paper' }, { v: 'dark', n: 'Graphite' }]} />
  </div>
</div>

<style>
  .rows {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .row {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .lbl {
    font-size: 13px;
    font-weight: 700;
  }
  .note {
    font-size: 11.5px;
    color: var(--muted);
  }
</style>
