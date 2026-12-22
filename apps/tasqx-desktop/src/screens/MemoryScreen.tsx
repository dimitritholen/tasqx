import { useState } from 'react';

import { DEFAULT_MEMORY_FILTERS } from '../state/memory';
import type { MemoryFilters } from '../state/memory';
import { useStore } from '../state/store';
import { EmptyState, Field } from '../ui/primitives';
import { AppliesLater, isSameQuestion } from './AppliesLater';
import { MemoryActions } from './MemoryActions';
import { MemoryList } from './MemoryList';
import { ProjectOptions } from './ProjectOptions';
import { useMemoryQuery } from './useMemoryQuery';

/**
 * The Memory Explorer: filter bar, results list, and what brings documents in —
 * the Memory Explorer's own filter row plays the part the Tasks screen's
 * filter bar plays there, and `MemoryInspector` (wired into the shell's
 * global inspector pane in `App.tsx`) plays `TaskInspector`'s.
 */

const KIND_OPTIONS: { value: MemoryFilters['kind']; label: string }[] = [
  { value: 'all', label: 'All' },
  { value: 'doc', label: 'Documents' },
  { value: 'annotation', label: 'Annotations' },
];

const STANDING_OPTIONS: { value: MemoryFilters['standing']; label: string }[] = [
  { value: 'all', label: 'All' },
  { value: 'standing', label: 'Standing' },
  { value: 'not_standing', label: 'Not standing' },
];

/** Why the list is empty. Nothing, while it does not answer what is asked. */
function EmptyHint({ storeEmpty, query, behind }: { storeEmpty: boolean; query: string; behind: boolean }) {
  if (behind) return null;
  if (storeEmpty) {
    return (
      <EmptyState
        title="Your memory is empty"
        message={
          <>
            Nothing has been imported yet. Import a folder of markdown with the button above or with{' '}
            <span className="mono">tasqx memory import &lt;dir&gt;</span>, or add a document.
          </>
        }
      />
    );
  }
  return <EmptyState title="No matches" message={query.trim() === '' ? 'Nothing in this scope yet.' : 'Nothing in memory matches this search.'} />;
}

export function MemoryScreen() {
  const { state } = useStore();
  const [filters, setFilters] = useState<MemoryFilters>(DEFAULT_MEMORY_FILTERS);
  const runNow = useMemoryQuery(filters);

  function patch(partial: Partial<MemoryFilters>): void {
    setFilters((current) => ({ ...current, ...partial }));
  }

  const { data, loading, error } = state.memoryResults;
  const behind = !isSameQuestion(filters, data.filters);

  return (
    <div className="screen screen-wide">
      <p className="screen-lede">Imported documents and the annotations written on tasks.</p>

      <div className="filter-bar memory-filter-bar">
        <Field label="Search" hint="Plain words, every word required">
          <input
            type="text"
            value={filters.query}
            onChange={(event) => patch({ query: event.target.value })}
            placeholder="Search memory…"
          />
        </Field>
        <Field label="Project">
          <select value={filters.project ?? ''} onChange={(event) => patch({ project: event.target.value || null })}>
            <option value="">All</option>
            <ProjectOptions />
          </select>
        </Field>
        <Field label="Type">
          <select value={filters.kind} onChange={(event) => patch({ kind: event.target.value as MemoryFilters['kind'] })}>
            {KIND_OPTIONS.map((option) => (
              <option value={option.value} key={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Standing">
          <select
            value={filters.standing}
            onChange={(event) => patch({ standing: event.target.value as MemoryFilters['standing'] })}
          >
            {STANDING_OPTIONS.map((option) => (
              <option value={option.value} key={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Modified after">
          <input
            type="date"
            value={filters.modifiedAfter ?? ''}
            onChange={(event) => patch({ modifiedAfter: event.target.value || null })}
          />
        </Field>
        <Field label="Modified before">
          <input
            type="date"
            value={filters.modifiedBefore ?? ''}
            onChange={(event) => patch({ modifiedBefore: event.target.value || null })}
          />
        </Field>
      </div>

      <MemoryActions onChanged={runNow} />

      <AppliesLater behind={behind} />

      <MemoryList
        rows={{ data: data.rows, loading, error }}
        onRetry={runNow}
        emptyHint={<EmptyHint storeEmpty={data.storeEmpty} query={filters.query} behind={behind} />}
      />
    </div>
  );
}
