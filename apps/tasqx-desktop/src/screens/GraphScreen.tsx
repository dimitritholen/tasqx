import { useEffect, useMemo, useRef, useState } from 'react';
import type { ChangeEvent, FormEvent } from 'react';

import { useConnection } from '../api';
import { GRAPH_NODE_TYPES, TASK_STATUSES } from '../api/types';
import type { GraphNodeType } from '../api/types';
import { updateQuery, useRoute } from '../shell/router';
import {
  applyGraphFilters,
  createGraphModel,
  DEFAULT_GRAPH_FILTERS,
  DEFAULT_GRAPH_REQUEST,
  GRAPH_MAX_DEPTH,
  GRAPH_NODE_LIMITS,
  GRAPH_PRESETS,
  type GraphPreset,
  layoutGraphModel,
  parseRootRef,
  resolvePresetFilters,
  searchNodes,
} from '../state/graph';
import type { GraphFilters, GraphPins, GraphRequest } from '../state/graph';
import { importViews, serializeViews } from '../state/graphViews';
import type { GraphCamera, GraphView, ViewKey, ViewsChange, ViewsFile } from '../state/graphViews';
import { syncGraphModel } from '../state/graphSync';
import { useStore } from '../state/store';
import { Button, EmptyState, ErrorState, Field, Skeleton } from '../ui/primitives';
import { GraphBody } from './GraphBody';
import type { Drawn } from './GraphBody';
import { hasWebGL } from './GraphCanvas';
import { openGraphNode } from './GraphInspector';
import { useViewName, ViewNameForm } from './GraphViewName';
import { useFirstTask, useGraphFollow } from './useGraphFollow';
import { useGraphViews } from './useGraphViews';
import { MEMORY_DEBOUNCE_MS } from './useMemoryQuery';
import { RemoveConfirm } from './RemoveConfirm';

/**
 * The knowledge graph (D160): a bounded `graph.query` neighbourhood around a
 * root, drawn by Sigma.js over the Graphology model in `state/graph.ts`, with
 * the same nodes and edges available as a keyboard list. The root comes from
 * the route (`#/graph?root=…`), else the task selected on the Tasks screen,
 * else the first task of the loaded page. Only the API is ever read.
 */

type ServerRequest = Omit<GraphRequest, 'root'>;

function withoutRoot(request: GraphRequest): ServerRequest {
  const { select, depth, maxNodes, includeInferred, tag, relations } = request;
  return { select, depth, maxNodes, includeInferred, tag, relations };
}

const TYPE_LABELS: Record<GraphNodeType, string> = {
  task: 'Tasks',
  memory: 'Documents',
  annotation: 'Annotations',
  project: 'Projects',
};

function Filters({
  filters,
  request,
  onFilters,
  onRequest,
}: {
  filters: GraphFilters;
  request: ServerRequest;
  onFilters(patch: Partial<GraphFilters>): void;
  onRequest(patch: Partial<ServerRequest>): void;
}) {
  const { state } = useStore();
  const [tag, setTag] = useState(request.tag ?? '');

  // The tag filter is the server's (nodes carry no tags), so it is debounced
  // into the request rather than applied on every keystroke.
  useEffect(() => {
    const next = tag.trim() === '' ? null : tag.trim();
    if (next === request.tag) return;
    const timer = setTimeout(() => onRequest({ tag: next }), MEMORY_DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [tag, request.tag, onRequest]);

  function toggleType(type: GraphNodeType, on: boolean): void {
    onFilters({ nodeTypes: on ? [...filters.nodeTypes, type] : filters.nodeTypes.filter((t) => t !== type) });
  }

  return (
    <fieldset className="graph-filters">
      <legend className="field-label">Filters</legend>
      <div className="graph-filter-group" role="group" aria-label="Node kinds">
        {GRAPH_NODE_TYPES.map((type) => (
          <label key={type}>
            <input
              type="checkbox"
              checked={filters.nodeTypes.includes(type)}
              onChange={(event) => toggleType(type, event.target.checked)}
            />{' '}
            {TYPE_LABELS[type]}
          </label>
        ))}
      </div>
      <div className="graph-filter-group" role="group" aria-label="Edge kinds">
        <label>
          <input
            type="checkbox"
            checked={filters.structural}
            onChange={(event) => onFilters({ structural: event.target.checked })}
          />{' '}
          Structural edges
        </label>
        <label>
          <input
            type="checkbox"
            checked={request.includeInferred && filters.inferred}
            onChange={(event) => {
              onFilters({ inferred: event.target.checked });
              if (event.target.checked !== request.includeInferred) onRequest({ includeInferred: event.target.checked });
            }}
          />{' '}
          Inferred edges
        </label>
      </div>
      <Field label="Min confidence" hint={filters.minConfidence.toFixed(2)}>
        <input
          type="range"
          min={0}
          max={1}
          step={0.05}
          value={filters.minConfidence}
          disabled={!request.includeInferred}
          onChange={(event) => onFilters({ minConfidence: Number(event.target.value) })}
        />
      </Field>
      <Field label="Project">
        <select value={filters.project ?? ''} onChange={(event) => onFilters({ project: event.target.value || null })}>
          <option value="">All</option>
          {state.projects.data.map((item) => (
            <option value={item.name} key={item.id}>
              {item.name}
            </option>
          ))}
        </select>
      </Field>
      <Field label="Status">
        <select value={filters.status ?? ''} onChange={(event) => onFilters({ status: event.target.value || null })}>
          <option value="">All</option>
          {TASK_STATUSES.map((status) => (
            <option value={status} key={status}>
              {status}
            </option>
          ))}
        </select>
      </Field>
      <Field label="Tag" hint="Asks the server again">
        <input type="text" value={tag} onChange={(event) => setTag(event.target.value)} />
      </Field>
      <Field label="Modified after">
        <input
          type="date"
          value={filters.modifiedAfter ?? ''}
          onChange={(event) => onFilters({ modifiedAfter: event.target.value || null })}
        />
      </Field>
      <Field label="Modified before">
        <input
          type="date"
          value={filters.modifiedBefore ?? ''}
          onChange={(event) => onFilters({ modifiedBefore: event.target.value || null })}
        />
      </Field>
    </fieldset>
  );
}

/** A saved view's choice in the list: by what it is filed under, since another window may change the order. */
const choiceOf = ({ project, name }: ViewKey): string => `view:${JSON.stringify([project, name])}`;

/** Presets, saved views, and the views file's export/import. */
function Views({
  views,
  presets,
  onViews,
  snapshot,
  onApplyPreset,
  onApplyView,
}: {
  views: ViewsFile;
  presets: GraphPreset[];
  onViews(change: ViewsChange, notice?: string): Promise<ViewsFile | null>;
  snapshot(name: string): GraphView;
  onApplyPreset(id: string): void;
  onApplyView(view: GraphView): void;
}) {
  const [chosen, setChosen] = useState('');
  const [exporting, setExporting] = useState(false);
  const saved = views.views.find((view) => choiceOf(view) === chosen);
  const { name, type, keep, save } = useViewName();

  function choose(value: string): void {
    setChosen(value);
    if (value.startsWith('preset:')) onApplyPreset(value.slice(7));
    const view = views.views.find((candidate) => choiceOf(candidate) === value);
    if (view !== undefined) {
      keep(view.name);
      onApplyView(view);
    }
  }

  function onSave(event: FormEvent): void {
    event.preventDefault();
    if (name.trim() === '') return;
    const view = snapshot(name.trim());
    save(name, () => onViews({ put: [view] }).then((file) => (file !== null && setChosen(choiceOf(view)), file !== null)));
  }

  async function onImport(event: ChangeEvent<HTMLInputElement>): Promise<void> {
    const file = event.target.files?.[0];
    event.target.value = '';
    if (file === undefined) return;
    const { change, notice } = importViews(await file.text());
    void onViews(change, notice);
  }

  return (
    <div className="graph-views">
      <Field label="View">
        <select value={chosen} onChange={(event) => choose(event.target.value)}>
          <option value="">Choose a preset or a saved view…</option>
          <optgroup label="Presets">
            {presets.map((preset) => (
              <option value={`preset:${preset.id}`} key={preset.id}>
                {preset.name}
              </option>
            ))}
          </optgroup>
          {views.views.length > 0 && (
            <optgroup label="Saved views">
              {views.views.map((view) => (
                <option value={choiceOf(view)} key={choiceOf(view)}>
                  {view.project === null ? view.name : `${view.name} (${view.project})`}
                </option>
              ))}
            </optgroup>
          )}
        </select>
      </Field>
      <ViewNameForm name={name} onType={type} onSave={onSave} />
      {saved !== undefined && (
        <RemoveConfirm
          label="Delete view"
          busy={false}
          onConfirm={() => {
            void onViews({ remove: [saved] });
            setChosen('');
          }}
        />
      )}
      <Button size="sm" variant="ghost" aria-pressed={exporting} onClick={() => setExporting(!exporting)}>
        Export views
      </Button>
      <label className="btn btn-ghost btn-sm graph-import">
        Import views
        <input type="file" accept="application/json,.json" onChange={(event) => void onImport(event)} />
      </label>
      {exporting && (
        <Field label="Exported views (JSON)" hint="Copy this into a file to back it up or share it">
          <textarea readOnly rows={6} value={serializeViews(views)} onFocus={(event) => event.target.select()} />
        </Field>
      )}
    </div>
  );
}

export function GraphScreen() {
  const { state, store } = useStore();
  const { state: connection, client } = useConnection();
  const route = useRoute();
  const live = connection.status === 'live';
  const supported = live && client.supports('graph.query');
  // The whole-store presets need a daemon that accepts `select`.
  const presets = GRAPH_PRESETS.filter(
    (preset) => preset.request.select == null || client.supportsParam('graph.query', 'select'),
  );

  const graph = useMemo(() => createGraphModel(), []);
  const [chosen, setRequest] = useState<ServerRequest>(() =>
    state.graphRequest === null ? DEFAULT_GRAPH_REQUEST : withoutRoot(state.graphRequest),
  );
  // The root the route held when a whole-store select was chosen. Choosing a
  // root afterwards (typed, "Make root", a selected task) is a walk again, so
  // the select only counts while the root is still that one.
  const [selectedAt, setSelectedAt] = useState<string | null>(null);
  const [filters, setFilters] = useState<GraphFilters>(DEFAULT_GRAPH_FILTERS);
  const [webgl] = useState(hasWebGL);
  const [canvasFailed, setCanvasFailed] = useState<string | null>(null);
  const [listView, setListView] = useState(false);
  const [rootDraft, setRootDraft] = useState('');
  const [rootError, setRootError] = useState<string | undefined>(undefined);
  const [find, setFind] = useState('');
  const [findNote, setFindNote] = useState<string | null>(null);
  const { views, notice, dismiss, persist } = useGraphViews();
  const [camera, setCamera] = useState<{ state: GraphCamera; seq: number } | null>(null);
  const cameraRef = useRef<GraphCamera | null>(null);
  // Bumped when a saved view replaces the request, so <Filters> re-reads its tag.
  const [applied, setApplied] = useState(0);

  const firstTask = useFirstTask();
  const rootText =
    route.query['root'] ?? (state.route.sel !== null ? String(state.route.sel) : firstTask === null ? null : String(firstTask));
  const root = rootText === null ? null : parseRootRef(rootText);
  const request = useMemo<ServerRequest>(
    () => (chosen.select === null || selectedAt === rootText ? chosen : { ...chosen, select: null }),
    [chosen, selectedAt, rootText],
  );
  const data = state.graph.data;
  const pins = state.graphPins;

  // A new root or a new server request is a new neighbourhood; coming back to
  // the screen with the one already loaded keeps it, expansions included.
  const wanted = useMemo<GraphRequest | null>(() => {
    if (request.select !== null) return { ...request, root: null };
    return root === null ? null : { ...request, root };
  }, [request, root]);
  useGraphFollow(wanted, supported, filters);

  // Bring the model in line with the data, lay out what is new and filter —
  // the renderer redraws from the model's own events — then read back what is
  // visible for the list. Memoised on exactly what changes the model.
  const drawn = useMemo<Drawn>(() => {
    if (data === null) {
      graph.clear();
      return { nodes: [], edges: [], inPlace: false };
    }
    const anew = syncGraphModel(graph, data, pins);
    if (anew) layoutGraphModel(graph);
    applyGraphFilters(graph, filters);
    return {
      nodes: data.nodes.filter((node) => graph.hasNode(node.id) && !graph.getNodeAttribute(node.id, 'hidden')),
      edges: data.edges.filter((edge) => graph.hasEdge(edge.id) && !graph.getEdgeAttribute(edge.id, 'hidden')),
      inPlace: data.inPlace === true && !anew,
    };
  }, [graph, data, pins, filters]);

  function patchFilters(patch: Partial<GraphFilters>): void {
    setFilters((current) => ({ ...current, ...patch }));
  }

  // Stable, so the tag debounce in <Filters> does not restart on every render.
  const [patchRequest] = useState(() => (patch: Partial<ServerRequest>) => setRequest((current) => ({ ...current, ...patch })));

  function snapshot(name: string): GraphView {
    const rootNode = data?.nodes.find((node) => node.id === data.root);
    const savedPins: GraphPins = {};
    for (const id of Object.keys(pins)) {
      savedPins[id] = graph.hasNode(id) ? { x: graph.getNodeAttribute(id, 'x'), y: graph.getNodeAttribute(id, 'y') } : null;
    }
    return {
      project: rootNode?.type === 'project' ? rootNode.label : (rootNode?.project ?? null),
      name,
      request: { ...request, root: request.select === null ? (root ?? data?.root ?? '') : null },
      filters,
      pins: savedPins,
      camera: cameraRef.current,
      layout: 'forceatlas2',
    };
  }

  function applyPreset(id: string): void {
    const preset = GRAPH_PRESETS.find((candidate) => candidate.id === id);
    if (preset === undefined) return;
    setRequest((current) => ({ ...current, ...preset.request }));
    setSelectedAt(rootText);
    setFilters(resolvePresetFilters({ ...DEFAULT_GRAPH_FILTERS, ...preset.filters }, new Date()));
    if (preset.rootAt === 'project') {
      const rootNode = data?.nodes.find((node) => node.id === data.root);
      if (rootNode !== undefined && rootNode.type !== 'project' && rootNode.project !== null) {
        updateQuery({ root: `project:${rootNode.project}` });
      }
    }
  }

  function applyView(view: GraphView): void {
    setApplied((n) => n + 1);
    setRequest(withoutRoot(view.request));
    setSelectedAt(rootText);
    setFilters(view.filters);
    if (view.request.root !== null) updateQuery({ root: String(view.request.root) });
    // Loaded here rather than by the effect, so the pins travel with it; the
    // effect then finds this request already loaded and leaves it alone.
    if (supported) void store.graph.load(view.request, { pins: view.pins });
    if (view.camera !== null) setCamera({ state: view.camera, seq: (camera?.seq ?? 0) + 1 });
  }

  function onRoot(event: FormEvent): void {
    event.preventDefault();
    if (parseRootRef(rootDraft) === null) {
      setRootError('A task number, or task:/memory:/annotation:/project: followed by an id');
      return;
    }
    setRootError(undefined);
    updateQuery({ root: rootDraft.trim() });
  }

  function onFind(event: FormEvent): void {
    event.preventDefault();
    if (data === null) return;
    const [first, ...rest] = searchNodes(graph, data, find);
    if (first !== undefined) {
      store.graph.focus(first.id);
      setFindNote(rest.length > 0 ? `${rest.length + 1} matches; focused "${first.label}".` : `Focused "${first.label}".`);
      return;
    }
    if (parseRootRef(find) !== null) {
      updateQuery({ root: find.trim() });
      setFindNote('Not on screen; opened it as the root.');
      return;
    }
    setFindNote('No node on screen matches.');
  }

  const canvasUsable = webgl && canvasFailed === null;
  const showList = listView || !canvasUsable;
  const selection = state.graphSelection;

  function body() {
    if (!live && data === null) return <EmptyState title="Not connected" message="Connect to the tasqx daemon to draw the graph." />;
    if (live && !supported) {
      return <EmptyState title="No graph on this daemon" message="This daemon does not offer graph.query. Update tasqx." />;
    }
    if (wanted === null) {
      return <EmptyState title="No root yet" message="Enter a task number or a node reference above to open its neighbourhood." />;
    }
    if (state.graph.error !== null) {
      return (
        <ErrorState
          title="Could not load the graph"
          error={state.graph.error}
          onRetry={() => void store.graph.load(wanted, { pins })}
        />
      );
    }
    if (data === null) {
      return (
        <div className="graph-stage" aria-busy="true">
          <Skeleton />
        </div>
      );
    }
    const missing = canvasUsable ? null : (canvasFailed ?? 'WebGL is not available here, so the graph is shown as a list.');
    const canvas = { shown: !showList, missing, onFailed: (reason: string) => setCanvasFailed(`The graph could not be drawn (${reason}), so it is shown as a list.`) };
    return <GraphBody data={data} graph={graph} drawn={drawn} limit={request.maxNodes} camera={{ to: camera, now: cameraRef }} canvas={canvas} />;
  }

  return (
    <div className="screen screen-wide">
      <p className="screen-lede">Tasks, memory, annotations and projects, and what links them.</p>

      {notice !== null && (
        <div className="graph-notice" role="alert">
          <span>{notice}</span>
          <Button size="sm" variant="ghost" onClick={dismiss}>
            Dismiss
          </Button>
        </div>
      )}

      <div className="filter-bar graph-toolbar">
        <form onSubmit={onRoot}>
          <Field label="Root" hint={rootText ?? undefined} error={rootError}>
            <input
              type="text"
              value={rootDraft}
              placeholder="42, task:…, memory:…, project:name"
              onChange={(event) => setRootDraft(event.target.value)}
            />
          </Field>
        </form>
        <form onSubmit={onFind}>
          <Field label="Find on graph" hint={findNote ?? 'Enter focuses the first match'}>
            <input type="search" value={find} onChange={(event) => setFind(event.target.value)} />
          </Field>
        </form>
        <Field label="Depth">
          <select value={request.depth} disabled={request.select !== null} onChange={(event) => patchRequest({ depth: Number(event.target.value) })}>
            {Array.from({ length: GRAPH_MAX_DEPTH + 1 }, (_, depth) => (
              <option value={depth} key={depth}>
                {depth}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Max nodes">
          <select value={request.maxNodes} onChange={(event) => patchRequest({ maxNodes: Number(event.target.value) })}>
            {GRAPH_NODE_LIMITS.map((limit) => (
              <option value={limit} key={limit}>
                {limit}
              </option>
            ))}
          </select>
        </Field>
        <Button
          size="sm"
          variant="ghost"
          aria-pressed={showList}
          disabled={!canvasUsable}
          onClick={() => setListView(!listView)}
        >
          {showList ? 'Graph view' : 'List view'}
        </Button>
      </div>

      <Views
        views={views}
        onViews={persist}
        snapshot={snapshot}
        presets={presets}
        onApplyPreset={applyPreset}
        onApplyView={applyView}
      />

      <Filters key={applied} filters={filters} request={request} onFilters={patchFilters} onRequest={patchRequest} />

      {body()}

      {selection?.kind === 'node' && data !== null && (
        <span className="sr-only" aria-live="polite">
          Selected {data.nodes.find((node) => node.id === selection.id)?.label ?? selection.id}
        </span>
      )}
      {/* Enter on a list row selects; this opens the selection without the inspector. */}
      {showList && selection?.kind === 'node' && data !== null && (
        <Button
          size="sm"
          onClick={() => {
            const node = data.nodes.find((candidate) => candidate.id === selection.id);
            if (node !== undefined) void openGraphNode(store, data, node);
          }}
        >
          Open selected in detail
        </Button>
      )}
    </div>
  );
}
