import { useEffect, useMemo, useState } from 'react';

import { useConnection } from '../api';
import { ApiError, toApiError } from '../api/envelope';
import type { TaskDetail } from '../api/types';
import { paneKey } from '../state/paneFields';
import type { Match } from '../state/paneFields';
import { liveProjects } from '../state/projects';
import { useStore } from '../state/store';
import { isReference } from '../state/taskRef';
import { lookUp, search, withProjects } from './findMatches';
import type { Matches } from './findMatches';

const SEARCH_AFTER_MS = 150;

const only = (match: Match): Matches => ({ shown: [match], more: 0, failed: [], exact: true, error: null });

/** An id that names nothing to pick, and why. */
const refused = (error: ApiError): Matches => ({ shown: [], more: 0, failed: [], exact: true, error });

/**
 * What the text in a field of the task can mean; null while it is not known.
 * An id is looked up once and is that thing from then on, by its uuid, also
 * when its number goes to another task before the write is tried again.
 */
export function useMatches(task: TaskDetail, kind: string, links: boolean): Matches | null {
  const { client, state: connection } = useConnection();
  const { state, store } = useStore();
  const { text = '', target } = state.paneText[paneKey(task.id, kind)] ?? {};
  const words = text.trim();
  const named = isReference(words);
  const known = named && target !== undefined && (links || target.type === 'task') ? target : null;
  const wanted = connection.status === 'live' && known === null && (named || words.length > 1);
  // A new one each time the words or the kind change, also back to earlier ones: an old answer is never shown again.
  const asked = useMemo(() => (wanted ? { words, links, named } : null), [links, named, wanted, words]);
  const [found, setFound] = useState<{ asked: object; matches: Matches } | null>(null);
  const self = task.id;
  useEffect(() => {
    if (asked === null) return;
    let current = true;
    const show = (matches: Matches) => current && setFound({ asked, matches });
    const timer = setTimeout(() => {
      if (!asked.named) return void search(client, asked.words, asked.links, self).then(show);
      lookUp(client, asked.words, asked.links).then(
        (match) => {
          // What the words find leaves the task itself out as well.
          if (match.node === `task:${self}`) show(refused(new ApiError('bad_request', `#${match.shortId} is this task itself.`)));
          else if (current) store.fields.setTarget(self, kind, asked.words, match);
        },
        (err: unknown) => show(refused(toApiError(err))),
      );
    }, SEARCH_AFTER_MS);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [asked, client, kind, self, store]);
  if (known !== null) return only(known);
  if (asked === null || found?.asked !== asked) return null;
  return links && !named ? withProjects(found.matches, liveProjects(state.projects.data), words) : found.matches;
}
