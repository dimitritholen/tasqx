import type { Matches } from './useMatches';

/** `memory.search` has no prefix match, so half a word finds a task and no document. */
const WHOLE_WORDS = ' Documents are found by whole words.';

/** What the search found, in words: how much of it is shown and what could not be searched. */
export function searchSays({ shown, more, failed }: Matches, links: boolean): string {
  const missing = failed.length === 0 ? '' : `${failed.join(' and ')} could not be searched. `;
  const words = links && !failed.includes('Documents') ? WHOLE_WORDS : '';
  if (shown.length === 0) return `${missing || 'Nothing matches. '}An id like #12 always works.${words}`;
  if (more > 0) return `${missing}These are ${shown.length} of ${shown.length + more}; another word narrows it. Pick one to add it.${words}`;
  return `${missing}Pick one to add it.${words}`;
}
