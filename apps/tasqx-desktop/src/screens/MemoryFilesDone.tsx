import type { ReactNode } from 'react';

import { importCounts, plainPath, refreshCounts, whySkipped } from '../state/memoryFiles';
import type { ImportResult, RefreshResult } from '../state/memoryFiles';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';

/** How many rows are spelled out before the rest is counted. */
const SHOWN = 20;

/** The first rows of a list that can be as long as a folder is full. */
export function Some<Item>({ of, row }: { of: Item[]; row: (item: Item) => ReactNode }) {
  if (of.length === 0) return null;
  return (
    <ul className="memory-names">
      {of.slice(0, SHOWN).map(row)}
      {of.length > SHOWN && <li>{`and ${of.length - SHOWN} more`}</li>}
    </ul>
  );
}

function OpenDoc({ id, name }: { id: string; name: string }) {
  const { store } = useStore();
  return (
    <button type="button" className="link-btn mono" onClick={() => void store.selectMemoryDoc(id)}>
      {name}
    </button>
  );
}

function Imported({ path, result }: { path: string; result: ImportResult }) {
  const skipped = whySkipped(result);
  return (
    <>
      <p>
        <strong>{importCounts(result)}</strong> from <span className="mono">{path}</span>.
      </p>
      {result.replaced_docs.length > 0 && <p>Changed, and the text they had is not kept:</p>}
      <Some
        of={result.replaced_docs}
        row={({ id, source, previous_title }) => (
          <li key={id}>
            <OpenDoc id={id} name={source ?? previous_title} /> was “{previous_title}”
          </li>
        )}
      />
      {skipped !== null && <p>{skipped}</p>}
    </>
  );
}

function Refreshed({ result }: { result: RefreshResult }) {
  return (
    <>
      <p>
        <strong>{refreshCounts(result)}</strong>
      </p>
      {result.refreshed.length > 0 && <p>These have the text of their file now:</p>}
      <Some of={result.refreshed} row={({ id, source }) => <li key={id}><OpenDoc id={id} name={source ?? id} /></li>} />
      {result.missing.length > 0 && <p>These files could not be read. Their documents stay as they were:</p>}
      <Some of={result.missing} row={({ id, origin_path }) => <li key={id}><OpenDoc id={id} name={plainPath(origin_path)} /></li>} />
      {result.rekeyed.length > 0 && <p>The source of these now starts with the name of their repository:</p>}
      <Some of={result.rekeyed} row={({ id, from, to }) => <li key={id} className="mono">{`${from} → ${to}`}</li>} />
      {result.rekey_blocked.length > 0 && <p>These keep their old source, because another document has the new one:</p>}
      <Some of={result.rekey_blocked} row={({ id, from, to }) => <li key={id} className="mono">{`${from} → ${to}`}</li>} />
    </>
  );
}

/** What the last import or refresh did, over the list until the reader closes it. */
export function MemoryFilesDone() {
  const { state, store } = useStore();
  const { done } = state.memoryFiles;
  return (
    <div role="status">
      {done !== null && (
        <div className="memory-done">
          {done.kind === 'import' ? <Imported path={done.path} result={done.result} /> : <Refreshed result={done.result} />}
          <Button size="sm" variant="ghost" onClick={() => store.openMemory.files({ done: null })}>
            Close
          </Button>
        </div>
      )}
    </div>
  );
}
