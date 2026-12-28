import { DEFAULT_ROUTE } from '../state/store';
import { Icon } from '../ui/icons';
import { Button, Kbd } from '../ui/primitives';
import { FILTER_INPUT_ID } from './FilterField';
import { isPlainConjunction, prefillOf, setFilter } from './route';

/** The filter leaves no row: change it, or make the task that it asks for. */
export function NoMatch({ filter, onNew }: { filter: string; onNew?: () => void }) {
  const prefill = prefillOf(filter);
  const named = [...(prefill.project === undefined ? [] : [prefill.project]), ...prefill.tags.map((tag) => `+${tag}`)];
  return (
    <div className="empty-state" role="status">
      <div className="empty-mark" aria-hidden="true">
        <Icon name="filter" />
      </div>
      <h2>No task matches this filter</h2>
      <p>
        <span className="mono">{filter}</span> returned nothing. The store has tasks; this filter excludes all of them.
      </p>
      <div className="empty-actions">
        <Button aria-keyshortcuts="Escape" onClick={() => setFilter(DEFAULT_ROUTE.filter)}>
          Clear filter <Kbd keys="Esc" />
        </Button>
        <Button variant="ghost" aria-keyshortcuts="/" onClick={() => document.getElementById(FILTER_INPUT_ID)?.focus()}>
          Edit filter <Kbd keys="/" />
        </Button>
        {onNew && (
          <Button variant="primary" onClick={onNew}>
            <Icon name="plus" />
            {named.length === 0 ? 'New task' : `New task in ${named.join(', ')}`}
          </Button>
        )}
      </div>
      {onNew && (
        <p className="empty-note">
          {isPlainConjunction(filter)
            ? 'New task prefills only project and tags from the filter; never dates, status or priority.'
            : 'This filter has quotes, a group or or, so a new task starts blank.'}
        </p>
      )}
    </div>
  );
}

export function StoreEmpty({ onNew, canWrite }: { onNew: () => void; canWrite: boolean }) {
  return (
    <div className="empty-state" role="status">
      <div className="empty-mark" aria-hidden="true">
        <Icon name="tasks" />
      </div>
      <h2>No tasks yet</h2>
      <p>The store has no tasks at all. Add one here or from any terminal; agents add theirs through MCP.</p>
      <div className="empty-actions">
        {canWrite && (
          <Button variant="primary" aria-keyshortcuts="n" onClick={onNew}>
            <Icon name="plus" />
            New task <Kbd keys="n" />
          </Button>
        )}
      </div>
      <code className="cli-sample">
        <span className="cli-prompt" aria-hidden="true">
          ${' '}
        </span>
        tasqx add "Ship the pricing page" project:website
      </code>
    </div>
  );
}
