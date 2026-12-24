import type { SyncStatus } from '../api/sync';
import { when } from './syncWords';

const Change = ({ from, to, text }: { from: number; to: number; text: string }) => (
  <li>
    <span className="mono">
      #{from} is now #{to}
    </span>{' '}
    {text}
  </li>
);

/** The numbers that the last sync to change any gave to tasks and notes here: somebody may have written one down. */
export function SyncNumbers({ sync, now }: { sync: SyncStatus; now: number }) {
  const { renumbered: tasks = [], notes_renumbered: notes = [], deduplicated: gone = [], renumbered_at: at = null } = sync;
  if (tasks.length + notes.length + gone.length === 0) return null;
  const { relative, absolute } = when(at, now);
  return (
    <div className="sync-numbers">
      <h3 id="sync-numbers">New numbers</h3>
      <p title={absolute}>{`Another computer used the same numbers. These changed here ${relative}:`}</p>
      {/* It can be long, and scrolls by itself: the keyboard has to reach it. */}
      <ul aria-labelledby="sync-numbers" tabIndex={0}>
        {tasks.map((task) => (
          <Change key={task.id} from={task.from} to={task.to} text={task.title} />
        ))}
        {notes.map((note) => (
          <Change key={note.id} from={note.from} to={note.to} text={`(note) ${note.text}`} />
        ))}
        {gone.map((number) => (
          <li key={number}>
            <span className="mono">#{number}</span> is gone. It was the same repeating task as another one.
          </li>
        ))}
      </ul>
    </div>
  );
}
