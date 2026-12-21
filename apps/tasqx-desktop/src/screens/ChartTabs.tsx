import { useRef } from 'react';
import type { KeyboardEvent } from 'react';

import { CHART_MODES, openMode } from './chartsRoute';
import type { Mode } from './chartsRoute';

/** The tabs as one Tab stop: the arrows walk them, and the one walked to opens. */
export function ChartTabs({ mode }: { mode: Mode }) {
  const list = useRef<HTMLDivElement>(null);
  function onKeyDown(event: KeyboardEvent): void {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const at = CHART_MODES.findIndex((item) => item.id === mode);
    const last = CHART_MODES.length - 1;
    const next = { ArrowLeft: at === 0 ? last : at - 1, ArrowRight: at === last ? 0 : at + 1, Home: 0, End: last }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    openMode(CHART_MODES[next]!.id);
    list.current?.querySelectorAll<HTMLElement>('[role=tab]')[next]?.focus();
  }
  return (
    <div role="tablist" aria-label="Chart" className="chart-tabs" ref={list} onKeyDown={onKeyDown}>
      {CHART_MODES.map((item, at) => (
        <button
          key={item.id}
          type="button"
          role="tab"
          id={`chart-tab-${item.id}`}
          className="chart-tab"
          aria-selected={item.id === mode}
          aria-controls="chart-panel"
          tabIndex={item.id === mode ? 0 : -1}
          aria-keyshortcuts={String(at + 1)}
          onClick={() => openMode(item.id)}
        >
          {item.label} <span className="chart-hint">{item.hint}</span>
        </button>
      ))}
    </div>
  );
}
