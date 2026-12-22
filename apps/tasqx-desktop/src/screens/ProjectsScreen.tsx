import { useState } from 'react';
import type { ReactNode } from 'react';

import { useConnection, useRefresh } from '../api';
import type { ApiClient } from '../api';
import type { Project, Summary } from '../api/types';
import { ReadAge } from '../charts/PanelError';
import { liveProjects } from '../state/projects';
import { useStore } from '../state/store';
import { useLiveRead } from '../state/useLiveRead';
import { Icon } from '../ui/icons';
import { Button, EmptyState, ErrorState, Skeleton } from '../ui/primitives';
import { useListFocus } from '../ui/useListFocus';
import { NEW_PROJECT, NewProjectForm } from './NewProjectForm';
import { useAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { useDisclosure } from './paneFocus';
import type { Disclosure } from './paneFocus';
import { useWrites } from './paneWrites';
import { ProjectRow } from './ProjectRow';
import type { ProjectCount } from './projectWords';

/**
 * One project per repo or initiative. A project is only ever a filter here, so
 * a row navigates to Tasks with `project:NAME` rather than opening a screen of
 * its own. Its own writes are here too: a new one, the default, and archiving
 * (#106).
 */

interface Counts {
  at: number;
  of: Map<string, ProjectCount>;
}

/** Done and not-cancelled task counts per project: `report.summary` can group by one key at a time. */
async function readCounts(client: ApiClient): Promise<Counts> {
  const [all, done] = await Promise.all([
    client.request<Summary>('report.summary', { group_by: 'project', metrics: ['count', 'overdue'] }),
    client.request<Summary>('report.summary', { group_by: 'project', filter: 'status:done' }),
  ]);
  const finished = new Map(done.groups.map((group) => [group.project, group.count]));
  const of = all.groups.flatMap(({ project, count, overdue = 0 }) => {
    const ended = finished.get(project) ?? 0;
    return project === undefined ? [] : [[project, { open: count - ended, overdue, done: ended }] as const];
  });
  return { at: Date.now(), of: new Map(of) };
}

const NO_TASKS: ProjectCount = { open: 0, overdue: 0, done: 0 };

/** The question before an archive, and the line that says what the last write did. */
function useProjectAsk(projects: Project[]): Ask {
  return useAsk(
    null,
    'archive',
    (id) => !projects.some((project) => project.id === id && !project.archived),
    (name, unanswered) => `${name} is archived already${unanswered ? '' : '; it was not archived from here'}.`,
  );
}

function Toolbar({ adding, archived, shown, onShow }: { adding: Disclosure; archived: number; shown: boolean; onShow: (shown: boolean) => void }) {
  const { offers, can } = useWrites();
  return (
    <div className="project-bar">
      <label className="notes-links-toggle">
        <input type="checkbox" checked={shown} onChange={(event) => onShow(event.target.checked)} /> Show archived ({archived})
      </label>
      {offers('project.create') && (
        <Button buttonRef={adding.opener} variant="primary" disabled={!can('project.create')} aria-expanded={adding.open} onClick={adding.toggle}>
          <Icon name="plus" />
          New project
        </Button>
      )}
    </div>
  );
}

function Loading() {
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

/** Why there is no list, where that is not a failure. */
function NoProjects({ archived }: { archived: number }) {
  const { state } = useConnection();
  if (archived > 0) return <EmptyState title="Every project is archived" message="Show archived lists them, each with Unarchive beside it." />;
  if (state.status !== 'live') return <EmptyState title="Not connected" message="Connect to the tasqx daemon to list projects." />;
  return <EmptyState title="No projects" message="New project makes the first one, which is then the default for new tasks." />;
}

export function ProjectsScreen() {
  const { state, store } = useStore();
  const refresh = useRefresh();
  const { data: projects, loading, error } = state.projects;
  const counts = useLiveRead<Counts>('project-counts', '', 'reports', readCounts);
  const { list, ...focus } = useListFocus<HTMLUListElement>();
  const [shown, setShown] = useState(false);
  const adding = useDisclosure(store.fields.hasForm(NEW_PROJECT));
  const ask = useProjectAsk(projects);
  const listed = shown ? projects : liveProjects(projects);
  const archived = projects.length - liveProjects(projects).length;

  function body(): ReactNode {
    if (error !== null) return <ErrorState title="Could not load projects" error={error} onRetry={refresh} />;
    if (loading && projects.length === 0) return <Loading />;
    if (listed.length === 0) return <NoProjects archived={archived} />;
    const of = counts.data?.of;
    return (
      <ul className="project-list" ref={list} {...focus}>
        {listed.map((project) => (
          <ProjectRow key={project.id} project={project} count={of && (of.get(project.name) ?? NO_TASKS)} ask={ask} />
        ))}
      </ul>
    );
  }

  return (
    <div className="screen">
      <p className="screen-lede">One project per repo or initiative.</p>
      <Toolbar adding={adding} archived={archived} shown={shown} onShow={setShown} />
      {adding.open && (
        <NewProjectForm byHand={adding.byHand} onClose={(within) => (within ? adding.close() : adding.toggle())} onCreated={ask.say} />
      )}
      <p className="pane-said project-said" role="status">
        {ask.said}
      </p>
      <ReadAge read={counts} />
      {body()}
    </div>
  );
}
