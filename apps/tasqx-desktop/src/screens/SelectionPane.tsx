import { useSeveral } from './selecting';

/** The pane while several tasks are selected (D397). */
export function SelectionPane() {
  return (
    <header className="pane-h">
      <h2 data-focus="title" tabIndex={-1}>
        {useSeveral().rows.length} tasks selected
      </h2>
    </header>
  );
}
