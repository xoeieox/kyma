// Kyma — Passive Voice Companion (STUB).
//
// HARD SEAM. The shell never calls AI directly and no companion logic lives in
// any component. The shell publishes TableEvent objects to a bus; this module
// subscribes and may emit CompanionSurface objects back. See COMPANION-CONTRACT.md.
//
// ── SWAP POINT ─────────────────────────────────────────────────────────────
// Replace createCompanion() with a client for the real service. Same contract:
// in TableEvent, out CompanionSurface[]. Nothing else in the app changes.
// ───────────────────────────────────────────────────────────────────────────

let seq = 0;
const sid = () => 'srf-' + (++seq) + '-' + Date.now().toString(36);

export function createCompanion({ pack, cards }) {
  const playerCards = () => cards.filter((c) => c.tier !== 'gm');

  const pick = (arr) => arr[Math.floor(Math.random() * arr.length)];

  const surface = (event, mode, weight, text, refs = []) => ({
    id: sid(),
    ts: Date.now(),
    inResponseTo: event.id,
    mode, // 'beat' | 'whisper' | 'ripple' | 'link'
    weight, // 'ambient' | 'notable' | 'pivotal'
    text,
    refs, // world-card ids
  });

  const oracleRow = (oracleId) => {
    const o = pack.oracles.find((x) => x.id === oracleId) || pack.oracles[0];
    if (!o) return null;
    const n = 1 + Math.floor(Math.random() * o.die);
    return o.rows.find((r) => n >= r.floor && n <= r.ceiling);
  };

  return {
    // TableEvent in → CompanionSurface[] out. Synchronous for the stub.
    handle(event) {
      const out = [];
      const cs = playerCards();

      if (event.type === 'dice.rolled') {
        const band = event.payload.band;
        if (band === 'miss') {
          const row = oracleRow('pay_the_price') || oracleRow(pack.oracles[0] && pack.oracles[0].id);
          const card = pick(cs);
          out.push(surface(event, 'beat', 'pivotal',
            (row ? row.result : 'The situation shifts against you.') +
            (card ? ' Nearest known pressure: ' + card.name + '.' : ''),
            card ? [card.id] : []));
        } else if (band === 'weak') {
          out.push(surface(event, 'whisper', 'notable',
            'Success, at cost. The margin was ' + event.payload.margin + '. Records note similar outcomes turning on supply.'));
        } else if (band === 'strong') {
          out.push(surface(event, 'whisper', 'ambient',
            'Clean result. No complications recorded.'));
        } else if (band === 'success') {
          out.push(surface(event, 'whisper', 'ambient',
            'Check passed, total ' + event.payload.total + ' vs DC ' + event.payload.dc + '.'));
        } else if (band === 'failure') {
          const card = pick(cs);
          out.push(surface(event, 'beat', 'notable',
            'Check failed by ' + Math.abs(event.payload.margin) + '.' +
            (card ? ' Complication involves ' + card.name + '.' : ''),
            card ? [card.id] : []));
        }
      }

      if (event.type === 'oracle.rolled') {
        const card = pick(cs);
        if (card) {
          out.push(surface(event, 'link', 'notable',
            '\u201C' + event.payload.result + '\u201D \u2014 cross-reference: ' + card.name + ' (' + card.type + '). ' + card.summary,
            [card.id]));
        }
      }

      if (event.type === 'token.moved') {
        const locs = cs.filter((c) => c.type === 'Location');
        const card = pick(locs.length ? locs : cs);
        if (card) {
          out.push(surface(event, 'ripple', 'ambient',
            'Position updated. In range of record: ' + card.name + '. ' + card.summary,
            [card.id]));
        }
      }

      if (event.type === 'sheet.changed') {
        if (event.payload.delta < 0) {
          out.push(surface(event, 'whisper', 'notable',
            event.payload.label + ' reduced to ' + event.payload.value + '. Threshold notes exist for ' + event.payload.label.toLowerCase() + ' at ' + (event.payload.min ?? 0) + '.'));
        }
      }

      if (event.type === 'track.changed') {
        if (event.payload.value >= event.payload.max) {
          out.push(surface(event, 'beat', 'pivotal',
            '\u201C' + event.payload.label + '\u201D is complete. Consequences pending.'));
        } else {
          out.push(surface(event, 'whisper', 'ambient',
            '\u201C' + event.payload.label + '\u201D advanced to ' + event.payload.value + '/' + event.payload.max + '.'));
        }
      }

      if (event.type === 'note.added') {
        const mentioned = cs.filter((c) => event.payload.text.toLowerCase().includes(c.name.toLowerCase().split(' ')[0]));
        if (mentioned.length) {
          const card = mentioned[0];
          out.push(surface(event, 'link', 'notable',
            'Entry references ' + card.name + '. ' + card.summary, [card.id]));
        }
      }

      if (event.type === 'action.declared') {
        const text = event.payload.text.toLowerCase();
        const hits = cs.filter((c) => c.name.toLowerCase().split(/[^a-z]+/).some((w) => w.length > 3 && text.includes(w)));
        hits.slice(0, 3).forEach((card) => {
          out.push(surface(event, 'link', 'notable', card.name + ' (' + card.type + '). ' + card.summary, [card.id]));
        });
        const moves = (pack.moves || []).filter((m) => m.name.toLowerCase().split(/[^a-z]+/).some((w) => w.length > 3 && text.includes(w)));
        moves.slice(0, 2).forEach((m) => {
          const sf = surface(event, 'link', 'ambient', m.name + ' \u2014 ' + m.summary, []);
          sf.topic = { title: m.name, body: m.summary };
          out.push(sf);
        });
      }

      return out;
    },
  };
}
