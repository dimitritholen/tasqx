import { useConnection } from '../api';
import { projectFilter } from '../api/filter';
import type { ApiError } from '../api/envelope';
import type { Project } from '../api/types';
import { navigate } from '../shell/router';
import { writeProject } from '../state/projects';
import { useStore } from '../state/store';
import { Button, Pill } from '../ui/primitives';
import { PaneAsk } from './PaneAsk';
import type { Ask } from './PaneAsk';
import { Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';
import { archivedLine, archiveSubject, leftIn, unarchivedLine, usedLine } from './projectWords';
import type { Archived, ProjectCount, Unarchived, Used } from './projectWords';

/** One project on the Projects screen: a filter into Tasks, and what can be done with it (#106). */

export interface ProjectRowProps {
  project: Project;
  /** Undefined while its tasks are not counted. */
  count: ProjectCount | undefined;
  ask: Ask;
}

/** What archiving does, before the yes to it. */
function ArchiveAsk({ project, count, ask }: ProjectRowProps) {
  const { store } = useStore();
  const { client } = useConnection();
  const { name } = project;
  return (
    <PaneAsk
      ask={ask}
      label={`Archive ${name}`}
      subject={archiveSubject(project, count)}
      method="project.archive"
      verb="Archive"
      done={`${name} archived.`}
      send={async () => archivedLine(await writeProject<Archived>(client, store, 'project.archive', { name }))}
    >
      <p>
        Archive <strong>{name}</strong>? It goes out of rotation, tasks untouched. Unarchive puts it back.
      </p>
      {count === undefined && <p>How many open tasks it has is not known now.</p>}
      {count?.open === 0 && <p>No open tasks left in it.</p>}
      {count !== undefined && count.open > 0 && (
        <p>
          <strong>{leftIn(count.open, count.overdue)}.</strong> The working list and <span className="mono">tasqx next</span> leave them out;
          other lists and reports still show them.
        </p>
      )}
      {project.default && (
        <p>
          It is your default project. That is cleared: a bare <span className="mono">tasqx add</span> then has no project until you set
          another default.
        </p>
      )}
    </PaneAsk>
  );
}

interface TurnButtonProps {
  label: string;
  name: string;
  method: string;
  write: ReturnType<typeof useWrite>;
  onPress: () => Promise<void>;
}

/** Busy and not disabled while its write is out: a disabled button loses the focus. */
function TurnButton({ label, name, method, write, onPress }: TurnButtonProps) {
  const { offers, can } = useWrites();
  if (!offers(method)) return null;
  return (
    <Button size="sm" disabled={!can(method)} aria-label={name} aria-busy={write.busy || undefined} onClick={() => void write.run(onPress)}>
      {label}
    </Button>
  );
}

function useTurns({ project: { id, name }, ask }: ProjectRowProps) {
  const { store } = useStore();
  const { client } = useConnection();
  const use = useWrite(id, 'use');
  const unarchive = useWrite(id, 'unarchive');
  const error: ApiError | null = use.error ?? unarchive.error;
  return {
    use,
    unarchive,
    error,
    onUse: async () => ask.say(usedLine(await writeProject<Used>(client, store, 'project.use', { name }))),
    onUnarchive: async () => ask.say(unarchivedLine(await writeProject<Unarchived>(client, store, 'project.unarchive', { name }))),
  };
}

function Actions({ project, ask, turns }: Pick<ProjectRowProps, 'project' | 'ask'> & { turns: ReturnType<typeof useTurns> }) {
  const { offers, can } = useWrites();
  const { id, name } = project;
  if (project.archived) {
    // Keyed, so that the button that was pressed goes and does not become another one under the focus.
    return (
      <div key="archived" className="project-acts">
        <TurnButton label="Unarchive" name={`Unarchive ${name}`} method="project.unarchive" write={turns.unarchive} onPress={turns.onUnarchive} />
      </div>
    );
  }
  return (
    <div key="live" className="project-acts">
      {!project.default && (
        <TurnButton label="Set default" name={`Set default to ${name}`} method="project.use" write={turns.use} onPress={turns.onUse} />
      )}
      {offers('project.archive') && (
        <Button
          size="sm"
          disabled={!can('project.archive')}
          aria-label={`Archive ${name}`}
          aria-expanded={ask.key === id}
          onClick={(press) => ask.ask(id, name, press)}
        >
          Archive
        </Button>
      )}
    </div>
  );
}

export function ProjectRow(props: ProjectRowProps) {
  const { project, count, ask } = props;
  const turns = useTurns(props);
  return (
    <li className="project-item" data-item>
      <button type="button" className="project-row" onClick={() => navigate({ screen: 'tasks', query: { filter: projectFilter(project.name) } })}>
        <span className="project-name">{project.name}</span>
        {project.description !== null && <span className="project-description muted">{project.description}</span>}
        <span className="project-counts muted mono">
          {count?.open ?? 0} open · {count?.done ?? 0} done
        </span>
        {project.default && <span className="muted">default</span>}
        {project.archived && <Pill status="waiting">archived</Pill>}
      </button>
      <Actions project={project} ask={ask} turns={turns} />
      {ask.key === project.id && <ArchiveAsk {...props} />}
      <Refusal error={turns.error} />
    </li>
  );
}
