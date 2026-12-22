import { useCallback, useMemo, useState } from 'react';
import type { MutableRefObject } from 'react';

import type { GraphEdgeRow, GraphNodeRow } from '../api/types';
import { showPane, useEscapeFallback } from '../shell/pane';
import { useTheme } from '../shell/theme';
import type { GraphData, GraphModel } from '../state/graph';
import type { GraphCamera } from '../state/graphViews';
import { useStore } from '../state/store';
import { GraphCanvas } from './GraphCanvas';
import { GraphList } from './GraphList';
import { GraphNews } from './GraphNews';

/** What the filters leave of the neighbourhood, and whether what was drawn kept its places. */
export interface Drawn {
  nodes: GraphNodeRow[];
  edges: GraphEdgeRow[];
  inPlace: boolean;
}

/** A saved view's camera to move to, and the one the canvas has now. */
export interface CameraHold {
  to: { state: GraphCamera; seq: number } | null;
  now: MutableRefObject<GraphCamera | null>;
}

/** Choosing a node or a link is asking to read it, so the pane opens, also for the one that is selected already. */
function useChoose() {
  const { store } = useStore();
  const choose = (kind: 'node' | 'edge') => (id: string) => {
    store.graph.select({ kind, id });
    showPane();
  };
  return { onNode: choose('node'), onEdge: choose('edge') };
}

function Truncated({ data, limit }: { data: GraphData; limit: number }) {
  return (
    <p className="graph-truncated" role="status">
      Truncated: showing {data.nodes.length} nodes and {data.edges.length} edges; {data.omittedNodes} more nodes and {data.omittedEdges} more
      edges were cut by the {limit}-node limit. {limit < 1000 ? 'Raise the limit or narrow the filters.' : 'Narrow the filters or the depth.'}
    </p>
  );
}

function Stage({ graph, drawn, camera, onFailed }: { graph: GraphModel; drawn: Drawn; camera: CameraHold; onFailed: (reason: string) => void }) {
  const { state, store } = useStore();
  const theme = useTheme();
  const [hoverEdge, setHoverEdge] = useState<string | null>(null);
  const selection = state.graphSelection;
  const hovered = hoverEdge === null ? undefined : state.graph.data?.edges.find((edge) => edge.id === hoverEdge);
  return (
    <div className="graph-stage" aria-busy={state.graph.loading || undefined}>
      <GraphCanvas
        graph={graph}
        drawn={drawn}
        selectedNode={selection?.kind === 'node' ? selection.id : null}
        selectedEdge={selection?.kind === 'edge' ? selection.id : null}
        focus={state.graphFocus}
        camera={camera.to}
        cameraRef={camera.now}
        theme={theme}
        {...useChoose()}
        onStage={() => store.graph.select(null)}
        onExpand={(id) => void store.graph.expand(id)}
        onHoverEdge={setHoverEdge}
        onMoving={(moving) => store.graph.move(moving)}
        onFailed={onFailed}
      />
      <p className="graph-hover mono" aria-live="polite">
        {hovered === undefined
          ? `${drawn.nodes.length} nodes · ${drawn.edges.length} edges · double-click a node to expand`
          : `${hovered.kind} · ${hovered.relation} · confidence ${hovered.confidence?.toFixed(2) ?? '—'} · ${hovered.source}`}
      </p>
    </div>
  );
}

function List({ data, drawn }: { data: GraphData; drawn: Drawn }) {
  const { state } = useStore();
  const labels = useMemo(() => new Map(data.nodes.map((node) => [node.id, node.label])), [data]);
  return (
    <GraphList
      nodes={drawn.nodes}
      edges={drawn.edges}
      labels={labels}
      pinned={new Set(Object.keys(state.graphPins))}
      selected={state.graphSelection}
      {...useChoose()}
    />
  );
}

/** The last thing Esc does on this screen: it clears the selection, and what waited behind that is shown (D350). */
function useDeselect(): void {
  const { store } = useStore();
  useEscapeFallback(
    useCallback(() => {
      if (store.getState().graphSelection === null) return false;
      store.graph.select(null);
      return true;
    }, [store]),
  );
}

/** The loaded neighbourhood, as a canvas or as the two lists. */
export function GraphBody({ data, graph, drawn, limit, camera, canvas }: {
  data: GraphData;
  graph: GraphModel;
  drawn: Drawn;
  limit: number;
  camera: CameraHold;
  canvas: { shown: boolean; missing: string | null; onFailed: (reason: string) => void };
}) {
  useDeselect();
  return (
    <div className="graph-body">
      {data.truncated && <Truncated data={data} limit={limit} />}
      {data.edges.length === 0 && <p className="muted">Nothing is linked to this node yet.</p>}
      {canvas.missing !== null && (
        <p className="muted" role="note">
          {canvas.missing}
        </p>
      )}
      <GraphNews />
      {canvas.shown ? <Stage graph={graph} drawn={drawn} camera={camera} onFailed={canvas.onFailed} /> : <List data={data} drawn={drawn} />}
    </div>
  );
}
