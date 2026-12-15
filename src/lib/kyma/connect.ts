// Copy shared by the Connect card and its first-run notes. Names are shown
// as first names, as the session page shows them.

/** "Demolia | Carefree Scavenger" → "Demolia", for tight spots. */
export const firstName = (n: string) => n.split(/[|,:(\-–—]/)[0].trim().split(/\s+/)[0] || n;

/** The Kyma line on the Connect card, from who is meant to speak. */
export function connectLead(names: string[]): string {
  const first = names.map(firstName).filter(Boolean);
  if (first.length === 1) return `Before ${first[0]} can speak, I need a model to speak through.`;
  if (first.length === 2) return `Before ${first[0]} and ${first[1]} can speak, I need a model to speak through.`;
  return 'Before anyone can speak, I need a model to speak through.';
}
