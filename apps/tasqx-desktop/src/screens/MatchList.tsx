import type { RefObject } from 'react';

import type { Match } from '../state/paneFields';
import { Icon } from '../ui/icons';
import type { Matches } from './findMatches';
import { nodeIcon } from './linkKinds';
import { tellApart } from './paneNames';

/** `memory.search` has no prefix match, so half a word finds a task and no document. */
const WHOLE_WORDS = ' Documents are found by whole words.';

/** What was found, in words. `doing` is what picking does: "add it". */
export function matchesSay({ shown, more, failed, exact, error }: Matches, links: boolean, doing: string): string {
  if (error !== null) return error.message;
  if (exact) return `Press Enter to ${doing}.`;
  const missing = failed.length === 0 ? '' : `${failed.join(' and ')} could not be searched. `;
  const words = links && !failed.includes('Documents') ? WHOLE_WORDS : '';
  if (shown.length === 0) return `${missing || 'Nothing matches. '}An id like #12 always works.${words}`;
  if (more > 0) return `${missing}These are ${shown.length} of ${shown.length + more}; another word narrows it. Pick one to ${doing}.${words}`;
  return `${missing}Pick one to ${doing}.${words}`;
}

export interface MatchListProps {
  matches: Match[];
  list: RefObject<HTMLUListElement | null>;
  enabled: boolean;
  onPick: (match: Match) => void;
}

/** What the text can mean, each by its title: pressing one is the yes to it. */
export function MatchList({ matches, list, enabled, onPick }: MatchListProps) {
  const extras = tellApart(matches.map(({ shortId, title, node }) => ({ body: `${shortId ?? ''} ${title}`, id: node })));
  return (
    <ul ref={list} className="pane-list" aria-label="Matches">
      {matches.map((match, at) => (
        <li key={match.node} className="pane-link">
          <button
            type="button"
            className="pane-link-open"
            aria-label={extras[at] === '' ? undefined : `${match.title}${extras[at]!}`}
            disabled={!enabled}
            onClick={() => onPick(match)}
          >
            <Icon name={nodeIcon(match.type)} size={14} />
            <span className="pane-link-title">
              {match.shortId !== null && <span className="mono muted">#{match.shortId}</span>} {match.title}
            </span>
          </button>
        </li>
      ))}
    </ul>
  );
}
