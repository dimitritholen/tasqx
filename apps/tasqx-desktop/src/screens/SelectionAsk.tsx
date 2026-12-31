import { useCallback, useEffect, useMemo, useRef, useState } from 'react';

import { useConnection } from '../api';
import { ApiError, toApiError } from '../api/envelope';
import { useBackAtEnd } from '../shell/pane';
import { bulkParams, reasonsOf, tryBulk } from '../state/bulk';
import type { Reason } from '../state/bulk';
import { BULK, changeLines } from '../state/bulkChange';
import type { BulkChange } from '../state/bulkChange';
import { FORM, NotSent } from '../state/paneFields';
import type { Picked } from '../state/selection';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { PaneAsk } from './PaneAsk';
import { Refusal } from './paneParts';
import { useWrite } from './paneWrites';
import { keepListed, takeOut } from './selecting';

/** The question before a change of several tasks (D397): what happens to which, tried by the daemon, and the yes to exactly that. */

/** As many as the CLI names before the same question (D393). */
const SHOWN = 20;

interface Words {
  asks: (count: number) => string;
  then: string;
  verb: string;
}

const CHANGE: Words = { asks: (count) => `Change ${count} tasks?`, then: 'One Undo takes it all back.', verb: 'Change tasks' };
const WORDS: Partial<Record<BulkChange['method'], Words>> = {
  'task.done': { asks: (count) => `Mark ${count} tasks done?`, then: 'They leave the working list. One Undo brings them all back.', verb: 'Mark done' },
  'task.cancel': { asks: (count) => `Cancel ${count} tasks?`, then: 'They leave the working list and keep everything on them. One Undo brings them all back.', verb: 'Cancel tasks' },
};

/** What the daemon said of the change on `rows`, as they were read right before. */
interface Trial {
  rows: Picked[];
  changes: BulkChange[];
  reasons: Reason[];
  failed: ApiError | null;
}

function useTrial(changes: BulkChange[]): { trial: Trial | null; tryAgain: () => Promise<void> } {
  const { store } = useStore();
  const { client } = useConnection();
  const [trial, setTrial] = useState<Trial | null>(null);
  const newest = useRef(0);
  const check = useCallback(async () => {
    const mine = (newest.current += 1);
    const said = await tryBulk(client, changes, () => keepListed(store, client)).then(
      (tried): Trial => ({ ...tried, failed: null }),
      (err: unknown): Trial => ({ rows: store.task.several.get().rows, changes, reasons: [], failed: toApiError(err) }),
    );
    if (mine === newest.current) setTrial(said);
  }, [changes, client, store]);
  useEffect(() => {
    void check();
    return () => void (newest.current += 1);
  }, [check]);
  const tryAgain = (): Promise<void> => {
    setTrial(null);
    return check();
  };
  return { trial, tryAgain };
}

function waitingFor(trial: Trial | null): string | undefined {
  if (trial === null) return 'Checking what happens to these tasks.';
  if (trial.failed !== null) return 'This could not be checked, so nothing can be changed yet.';
  return trial.reasons.length > 0 ? 'Nothing is changed while one of them refuses. Take it out of the selection to go on without it.' : undefined;
}

/** `#2 “Its title” and 3 more: changed just now.` */
function inOneLine({ why, tasks }: Reason): string {
  const [first, ...more] = tasks;
  const names = first === undefined ? '' : `#${first.short_id} “${first.title}”${more.length > 0 ? ` and ${more.length} more` : ''}: `;
  return `${names}${why}.`;
}

function Names({ rows, onTake }: { rows: Picked[]; onTake?: (row: Picked) => void }) {
  return (
    <ul className="pane-ask-tasks">
      {rows.slice(0, SHOWN).map((row) => (
        <li key={row.id}>
          <span className="pane-id">#{row.short_id}</span>
          <span className="pane-ask-title">{row.title}</span>
          {onTake !== undefined && (
            <Button size="sm" aria-label={`Take #${row.short_id} out of the selection`} onClick={() => onTake(row)}>
              Take out
            </Button>
          )}
        </li>
      ))}
      {rows.length > SHOWN && <li>and {rows.length - SHOWN} more</li>}
    </ul>
  );
}

export function SelectionAsk({ asking, nth, fromPane }: { asking: BulkChange[]; nth: number; fromPane: boolean }) {
  const { store } = useStore();
  const { several, steps } = store.task;
  const { trial, tryAgain } = useTrial(asking);
  useBackAtEnd('.inspector', !fromPane);
  const { method } = asking[0]!;
  const question = useMemo(() => ({ key: method, label: '' }), [method]);
  const close = () => several.endAsking();
  // Another question may be open by the time of the answer: that one stays.
  const finish = () => {
    const now = several.get();
    if (now.at === 'asking' && now.nth === nth) close();
  };
  const words = WORDS[method];
  // The write of the form takes along what was typed in it.
  const ask = { question, keep: close, finish, write: useWrite(BULK, words === undefined ? FORM : method) };
  const { asks, then, verb } = words ?? CHANGE;
  const { rows, changes, reasons, failed } = trial ?? { rows: several.get().rows, changes: asking, reasons: [], failed: null };

  async function send(still: () => void): Promise<null> {
    try {
      await steps.send(BULK, bulkParams(changes, rows), undefined, still);
    } catch (err) {
      const refused = reasonsOf(err, rows);
      if (refused === null) throw err;
      await tryAgain();
      // With one task left there is no question any more to say it in.
      if (several.get().at === 'none') {
        steps.refuse(`Nothing was changed. ${refused.map(inOneLine).join(' ')}`);
        throw new NotSent();
      }
      throw new ApiError('conflict', 'it changed since it was read');
    }
    return null;
  }

  function take({ id }: Picked): void {
    if (takeOut(store, id)) void tryAgain();
  }

  return (
    <PaneAsk ask={ask} label={asks(rows.length)} subject={JSON.stringify([rows, changes, reasons])} waiting={waitingFor(trial)} method={BULK} verb={verb} keepLabel="Keep them" done="" send={send}>
      <p>
        <strong>{asks(rows.length)}</strong>
        {reasons.length === 0 && ` ${then}`}
      </p>
      {changeLines(changes).map((line) => (
        <p key={line} className="pane-ask-change">
          {line}
        </p>
      ))}
      {failed !== null && <Refusal error={failed} />}
      {reasons.map(({ why, tasks }) => (
        <div key={why}>
          <p>
            {tasks.length === 1 ? 'This one refuses' : `These ${tasks.length} refuse`}: {why}.
          </p>
          <Names rows={tasks} onTake={take} />
        </div>
      ))}
      {reasons.length === 0 && <Names rows={rows} />}
    </PaneAsk>
  );
}
