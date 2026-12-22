import { useRef } from 'react';

import { useStore } from '../state/store';
import { Button } from '../ui/primitives';

/**
 * Over the graph, so nothing moves for it: what was read again waits, because
 * the reader is moving the canvas or has something selected, or could not be
 * read (D350). The region is always there, so a screen reader hears what comes in it.
 */
export function GraphNews() {
  const { state, store } = useStore();
  const region = useRef<HTMLDivElement>(null);
  const news = state.graphNews;
  return (
    <div className="graph-news" role="status" ref={region} tabIndex={-1}>
      {news !== null && (
        <div className="graph-news-card">
          {news.error === null ? (
            <span>The graph has changed since it was drawn.</span>
          ) : (
            <span title={news.error.message}>
              The graph could not be read again: <code>{news.error.code}</code>
            </span>
          )}
          <Button
            size="sm"
            onClick={() => {
              // The button goes with the notice; the focus stays here.
              region.current?.focus();
              store.graph.show();
            }}
          >
            {news.error === null ? 'Show the changes' : 'Try again'}
          </Button>
        </div>
      )}
    </div>
  );
}
