/** Session entry tag definitions shared across live session and review pages. */
export const SESSION_TAGS: { value: string; label: string }[] = [
  { value: 'note', label: 'Note' },
  { value: 'npc_introduced', label: 'NPC' },
  { value: 'location_discovered', label: 'Location' },
  { value: 'decision_made', label: 'Decision' },
  { value: 'tension_escalated', label: 'Tension' },
  { value: 'item_acquired', label: 'Item' },
  { value: 'combat', label: 'Combat' },
  { value: 'transcription', label: 'Transcript' },
];

export function tagLabel(tag: string): string {
  return SESSION_TAGS.find(t => t.value === tag)?.label ?? tag;
}

export function tagClass(tag: string): string {
  switch (tag) {
    case 'npc_introduced': return 'tag-npc';
    case 'location_discovered': return 'tag-location';
    case 'decision_made': return 'tag-decision';
    case 'tension_escalated': return 'tag-tension';
    case 'item_acquired': return 'tag-item';
    case 'combat': return 'tag-combat';
    case 'transcription': return 'tag-transcription';
    default: return 'tag-note';
  }
}
