// Kyma — game system packs + mock campaign content.
// A pack is pure data. The shell renders it generically. See PACK-SCHEMA.md.

export const packs = {
  ironsworn: {
    id: 'ironsworn',
    name: 'Ironsworn',
    source: 'Datasworn · classic.json (subset)',
    mapProminence: 'low',
    terms: { character: 'Character', oracle: 'Oracle', move: 'Move', tracker: 'Vows & Tracks', journal: 'Journal', roll: 'Move roll' },
    dice: { kind: 'ironsworn', label: 'd6 + stat vs 2d10' },
    sheet: {
      sections: [
        { label: 'Stats', fields: [
          { id: 'edge', label: 'Edge', type: 'stat' },
          { id: 'heart', label: 'Heart', type: 'stat' },
          { id: 'iron', label: 'Iron', type: 'stat' },
          { id: 'shadow', label: 'Shadow', type: 'stat' },
          { id: 'wits', label: 'Wits', type: 'stat' },
        ]},
        { label: 'Condition', fields: [
          { id: 'health', label: 'Health', type: 'track', min: 0, max: 5 },
          { id: 'spirit', label: 'Spirit', type: 'track', min: 0, max: 5 },
          { id: 'supply', label: 'Supply', type: 'track', min: 0, max: 5 },
          { id: 'momentum', label: 'Momentum', type: 'track', min: -6, max: 10 },
        ]},
        { label: 'Assets', fields: [
          { id: 'assets', label: 'Assets', type: 'list' },
        ]},
      ],
    },
    moves: [
      { id: 'face_danger', name: 'Face Danger', summary: 'Act despite peril. Roll +stat.' },
      { id: 'strike', name: 'Strike', summary: 'Attack in combat. Roll +iron or +edge.' },
      { id: 'secure_advantage', name: 'Secure an Advantage', summary: 'Gain position. Roll +stat.' },
      { id: 'undertake_journey', name: 'Undertake a Journey', summary: 'Travel across the land. Roll +wits.' },
      { id: 'gather_information', name: 'Gather Information', summary: 'Search, investigate, ask. Roll +wits.' },
    ],
    oracles: [
      { id: 'action', name: 'Action', die: 100, rows: [
        { floor: 1, ceiling: 9, result: 'Abandon' }, { floor: 10, ceiling: 18, result: 'Guard' },
        { floor: 19, ceiling: 27, result: 'Pursue' }, { floor: 28, ceiling: 36, result: 'Reveal' },
        { floor: 37, ceiling: 45, result: 'Endure' }, { floor: 46, ceiling: 54, result: 'Betray' },
        { floor: 55, ceiling: 63, result: 'Threaten' }, { floor: 64, ceiling: 72, result: 'Uncover' },
        { floor: 73, ceiling: 81, result: 'Breach' }, { floor: 82, ceiling: 90, result: 'Withdraw' },
        { floor: 91, ceiling: 100, result: 'Sacrifice' },
      ]},
      { id: 'theme', name: 'Theme', die: 100, rows: [
        { floor: 1, ceiling: 12, result: 'Ruin' }, { floor: 13, ceiling: 24, result: 'Debt' },
        { floor: 25, ceiling: 36, result: 'Warning' }, { floor: 37, ceiling: 48, result: 'Passage' },
        { floor: 49, ceiling: 60, result: 'Bond' }, { floor: 61, ceiling: 72, result: 'Relic' },
        { floor: 73, ceiling: 84, result: 'Storm' }, { floor: 85, ceiling: 100, result: 'Silence' },
      ]},
      { id: 'pay_the_price', name: 'Pay the Price', die: 100, rows: [
        { floor: 1, ceiling: 14, result: 'A person or community you trust turns wary of you.' },
        { floor: 15, ceiling: 28, result: 'You are separated from something or someone.' },
        { floor: 29, ceiling: 42, result: 'Your action has an unintended effect.' },
        { floor: 43, ceiling: 56, result: 'Something of value is lost or destroyed.' },
        { floor: 57, ceiling: 70, result: 'The current situation worsens.' },
        { floor: 71, ceiling: 84, result: 'A new danger or foe is revealed.' },
        { floor: 85, ceiling: 100, result: 'You are harmed.' },
      ]},
    ],
    trackers: [
      { id: 'vow_watch', label: 'Vow · Restore the Sundered Watch', kind: 'progress', max: 10, value: 4, meta: 'Formidable' },
      { id: 'vow_kin', label: 'Vow · Find Eresh\u2019s kin', kind: 'progress', max: 10, value: 7, meta: 'Dangerous' },
      { id: 'clock_winter', label: 'Clock · First winter storm', kind: 'clock', max: 6, value: 2, meta: 'Countdown' },
    ],
  },

  d20: {
    id: 'd20',
    name: 'Generic d20',
    source: 'Bare pack — proves the shell is not Ironsworn-only',
    mapProminence: 'high',
    terms: { character: 'Adventurer', oracle: 'Random table', move: 'Check', tracker: 'Initiative & Clocks', journal: 'Log', roll: 'Check' },
    dice: { kind: 'd20', label: 'd20 + mod vs DC' },
    sheet: {
      sections: [
        { label: 'Abilities', fields: [
          { id: 'str', label: 'STR', type: 'stat' }, { id: 'dex', label: 'DEX', type: 'stat' },
          { id: 'con', label: 'CON', type: 'stat' }, { id: 'int', label: 'INT', type: 'stat' },
          { id: 'wis', label: 'WIS', type: 'stat' }, { id: 'cha', label: 'CHA', type: 'stat' },
        ]},
        { label: 'Vitals', fields: [
          { id: 'hp', label: 'Hit Points', type: 'track', min: 0, max: 12 },
          { id: 'ac', label: 'Armor Class', type: 'stat' },
        ]},
        { label: 'Gear', fields: [
          { id: 'assets', label: 'Gear', type: 'list' },
        ]},
      ],
    },
    moves: [
      { id: 'check', name: 'Ability Check', summary: 'd20 + modifier vs DC 12.' },
      { id: 'attack', name: 'Attack Roll', summary: 'd20 + modifier vs AC.' },
      { id: 'save', name: 'Saving Throw', summary: 'd20 + modifier vs DC 12.' },
    ],
    oracles: [
      { id: 'encounter', name: 'Wandering Encounter', die: 20, rows: [
        { floor: 1, ceiling: 5, result: 'Nothing stirs.' },
        { floor: 6, ceiling: 10, result: 'Tracks, recent. Something large.' },
        { floor: 11, ceiling: 15, result: 'A traveler with a request.' },
        { floor: 16, ceiling: 18, result: 'Hostiles, unaware of you.' },
        { floor: 19, ceiling: 20, result: 'Hostiles, aware of you.' },
      ]},
    ],
    trackers: [
      { id: 'initiative', label: 'Initiative order', kind: 'order', max: 4, value: 1, meta: 'Round 3', order: ['Brakka', 'Wolves (2)', 'Sel', 'Torch clock'] },
      { id: 'clock_torch', label: 'Clock · Torches burn down', kind: 'clock', max: 4, value: 3, meta: 'Countdown' },
    ],
  },
};

export const campaigns = [
  {
    id: 'sundered-watch', name: 'The Sundered Watch', packId: 'ironsworn',
    session: 'Session 12', blurb: 'Solo Ironsworn. The Havens, after the collapse of the northern watchtowers.',
    character: {
      name: 'Maren of Karsfall', values: { edge: 2, heart: 3, iron: 1, shadow: 1, wits: 2, health: 4, spirit: 3, supply: 2, momentum: 5 },
      assets: ['Wayfinder — +1 when you Undertake a Journey on a marked path', 'Hound (Brand) — companion, 3 health', 'Ironclad — +1 harm when armored'],
    },
    cards: [
      { id: 'karsfall', type: 'Location', name: 'Karsfall', tier: 'player', summary: 'Fishing haven on the tidal flats. Pop. ~200. Maren\u2019s birthplace.', gm: 'The elders concealed the cause of the watch fire of 3 winters past.' },
      { id: 'eresh', type: 'NPC', name: 'Eresh the Chronicler', tier: 'player', summary: 'Itinerant record-keeper. Trades news between havens. Last seen at Frostcrag.', gm: 'Eresh is compiling evidence against the Circle of Stone.' },
      { id: 'circle', type: 'Faction', name: 'Circle of Stone', tier: 'gm', summary: 'Reclusive order maintaining the old boundary cairns.', gm: 'They caused the Sundering to seal something beneath the Watch.' },
      { id: 'frostcrag', type: 'Location', name: 'Frostcrag', tier: 'player', summary: 'Mountain hold at the head of the Icefall road. Iron mine, mostly played out.', gm: 'The mine\u2019s lower gallery breached a cairn chamber last spring.' },
      { id: 'watch', type: 'Location', name: 'The Sundered Watch', tier: 'player', summary: 'Ruined watchtower chain on the north ridge. Fell in a single night.', gm: 'One tower still stands, hidden by the Circle\u2019s wardings.' },
    ],
    map: { label: 'The Havens — north reach', partyAt: 'h-2-2' },
  },
  {
    id: 'basilica-run', name: 'Basilica Run', packId: 'd20',
    session: 'Session 3', blurb: 'Generic d20 one-shot. A vault heist under a ruined basilica.',
    character: {
      name: 'Sel', values: { str: 1, dex: 3, con: 1, int: 2, wis: 0, cha: 1, hp: 9, ac: 14 },
      assets: ['Thieves\u2019 tools', 'Rope, 50 ft', 'Hooded lantern'],
    },
    cards: [
      { id: 'basilica', type: 'Location', name: 'The Basilica', tier: 'player', summary: 'Collapsed temple over a pre-war vault. Three known entrances.', gm: 'The vault seal is keyed to the reliquary Brakka carries.' },
      { id: 'brakka', type: 'NPC', name: 'Brakka', tier: 'player', summary: 'Fence and fixer. Hired the crew. Pays on delivery.', gm: 'Brakka intends to leave the crew inside.' },
      { id: 'wardens', type: 'Faction', name: 'The Wardens', tier: 'gm', summary: 'City watch detachment posted at the ruin\u2019s perimeter.', gm: 'Their captain is on Brakka\u2019s payroll — for now.' },
    ],
    map: { label: 'Basilica undercroft', partyAt: 'h-3-2' },
  },
];
