import { marked } from 'marked';
import DOMPurify from 'dompurify';

marked.setOptions({ breaks: true });

/** Render markdown to sanitized HTML, safe for {@html} usage. */
export function renderMarkdown(text: string): string {
  return DOMPurify.sanitize(marked.parse(text) as string);
}

/** Strip <character>...</character> blocks from LLM text (stored raw for auditability). */
export function stripCharacterBlock(text: string): string {
  return text.replace(/<character>[\s\S]*?<\/character>/g, '').trim();
}

/** Strip <cards>...</cards> blocks and trailing naked JSON arrays from LLM text. */
export function stripCardsBlock(text: string): string {
  let cleaned = text.replace(/<cards>[\s\S]*?<\/cards>/g, '').trim();
  const jsonMatch = cleaned.match(/\n\s*\[[\s\S]*\]\s*$/);
  if (jsonMatch) {
    try {
      JSON.parse(jsonMatch[0]);
      cleaned = cleaned.slice(0, cleaned.length - jsonMatch[0].length).trim();
    } catch { /* not valid JSON, leave it */ }
  }
  return cleaned;
}
