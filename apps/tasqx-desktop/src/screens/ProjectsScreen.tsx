import { useConnection, useRefresh } from '../api';
import type { ApiClient } from '../api';
import { projectFilter } from '../api/filter';
import type { Project, Summary } from '../api/types';
import { ReadAge } from '../charts/PanelError';
import { navigate } from '../shell/router';
import { useStore } from '../state/store';
import { useLiveRead } from '../state/useLiveRead';
import { EmptyState, ErrorState, Pill, Skeleton } from '../ui/primitives';
import { useListFocus } from '../ui/useListFocus';

/**
 * One project per repo or initiative. A project is only ever a filter here, so
 * a row navigates to Tasks with `project:NAME` rather than opening a screen of
 * its own.
 */

interface Counts {
  at: number;
  of: Map<string, { open: number; done: number }>;
}

/** Done and not-cancelled task counts per project: `report.summary` can group by one key at a time. */
async function readCounts(client: ApiClient): Promise<Counts> {
  const tally = (summary: Summary) =>
    new Map(summary.groups.flatMap((group) => (group.project === undefined ? [] : [[group.project, group.count] as const])));
  const [all, done] = await Promise.all([
    client.request<Summary>('report.summary', { group_by: 'project' }),
    client.request<Summary>('report.summary', { group_by: 'project', filter: 'status:done' }),
  ]);
  const totals = tally(all);
  const finished = tally(done);
  const of = [...totals].map(([name, total]) => [name, { open: total - (finished.get(name) ?? 0), done: finished.get(name) ?? 0 }] as const);
  return { at: Date.now(), of: new Map(of) };
}

function ProjectList({ projects, of, focus: { list, ...focus } }: { projects: Project[]; of: Counts['of'] | undefined; focus: ReturnType<typeof useListFocus<HTMLUListElement>> }) {
  const count = (name: string) => of?.get(name) ?? { open: 0, done: 0 };
  return (
    <ul className="project-list" ref={list} {...focus}>
      {projects.map((item) => (
        <li key={item.id}>
          <button type="button" className="project-row" onClick={() => navigate({ screen: 'tasks', query: { filter: projectFilter(item.name) } })}>
            <span className="project-name">{item.name}</span>
            {item.description !== null && <span className="project-description muted">{item.description}</span>}
            <span className="project-counts muted mono">
              {count(item.name).open} open · {count(item.name).done} done
            </span>
            {item.default && <span className="muted">default</span>}
            {item.archived && <Pill status="waiting">archived</Pill>}
          </button>
        </li>
      ))}
    </ul>
  );
}

export function ProjectsScreen() {
  const { state } = useStore();
  const { state: connection } = useConnection();
  const refresh = useRefresh();
  const { data: projects, loading, error } = state.projects;
  const counts = useLiveRead<Counts>('project-counts', '', 'reports', readCounts);
  const focus = useListFocus<HTMLUListElement>();

  function body() {
    if (error !== null) return <ErrorState title="Could not load projects" error={error} onRetry={refresh} />;
    if (loading && projects.length === 0) {
      return (
        <ul className="project-list" aria-busy="true">
          {Array.from({ length: 4 }, (_, row) => (
            <li key={row}>
              <Skeleton />
            </li>
          ))}
        </ul>
      );
    }
    if (projects.length === 0) {
      return connection.status === 'live' ? (
        <EmptyState
          title="No projects"
          message={
            <>
              Give a task a project with <span className="mono">tasqx add … project:NAME</span>.
            </>
          }
        />
      ) : (
        <EmptyState title="Not connected" message="Connect to the tasqx daemon to list projects." />
      );
    }
    return <ProjectList projects={projects} of={counts.data?.of} focus={focus} />;
  }

  return (
    <div className="screen">
      <p className="screen-lede">One project per repo or initiative.</p>
      <ReadAge read={counts} />
      {body()}
    </div>
  );
}
