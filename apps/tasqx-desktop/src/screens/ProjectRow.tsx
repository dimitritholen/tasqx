import { useConnection } from '../api';
import { projectFilter } from '../api/filter';
import type { ApiError } from '../api/envelope';
import type { Project } from '../api/types';
import { navigate } from '../shell/router';
import { writeProject } from '../state/projects';
import { useStore } from '../state/store';
import { Button, Pill } from '../ui/primitives';
import { PaneAsk } from './PaneAsk';
import type { Ask, Still } from './PaneAsk';
import { Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';
import type { ProjectCounts } from './projectCounts';
import { archivedLine, archiveSubject, leftIn, unarchivedLine, usedLine } from './projectWords';
import type { Archived, Counted, Unarchived, Used } from './projectWords';

/** One project on the Projects screen: a filter into Tasks, and what can be done with it (#106). */

export interface ProjectRowProps {
  project: Project;
  counts: ProjectCounts;
  ask: Ask;
}

/** The open tasks that archiving leaves out of the working list. */
function LeftBehind({ count }: { count: Counted }) {
  if (count === 'reading') return null;
  if (count === 'unreadable') return <p>How many open tasks it has could not be read.</p>;
  if (count.open === 0) return <p>No open tasks left in it.</p>;
  return (
    <p>
      <strong>{leftIn(count.open, count.overdue)}.</strong> The working list and <span className="mono">tasqx next</span> leave them out; other
      lists and reports still show them.
    </p>
  );
}

/** What archiving does, before the yes to it. */
function ArchiveAsk({ project, counts, ask }: ProjectRowProps) {
  const { store } = useStore();
  const { client } = useConnection();
  const { name } = project;
  const count = counts.counted(name);
  const subject = archiveSubject(project, count);
  async function archive(still: Still): Promise<string | null> {
    await counts.check(project, subject, still);
    const { answer, holds } = await writeProject<Archived>({ client, store }, 'project.archive', { name }, still);
    return holds((now) => now.archived) ? archivedLine(answer) : null;
  }
  return (
    <PaneAsk
      ask={ask}
      label={`Archive ${name}`}
      subject={subject}
      waiting={count === 'reading' ? 'Its open tasks are being counted. Archive waits for that.' : undefined}
      method="project.archive"
      verb="Archive"
      done={`${name} archived.`}
      send={archive}
    >
      <p>
        Archive <strong>{name}</strong>? It goes out of rotation, tasks untouched. Unarchive puts it back.
      </p>
      <LeftBehind count={count} />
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
  async function onUse(): Promise<void> {
    const { answer, holds } = await writeProject<Used>({ client, store }, 'project.use', { name });
    if (holds((now) => now.default)) ask.say(usedLine(answer));
  }
  async function onUnarchive(): Promise<void> {
    const { answer, holds } = await writeProject<Unarchived>({ client, store }, 'project.unarchive', { name });
    if (holds((now) => !now.archived)) ask.say(unarchivedLine(answer));
  }
  return { use, unarchive, error, onUse, onUnarchive };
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
  const { project, counts, ask } = props;
  const count = counts.last(project.name);
  const turns = useTurns(props);
  return (
    <li className="project-item" data-item>
      <button type="button" className="project-row" onClick={() => navigate({ screen: 'tasks', query: { filter: projectFilter(project.name) } })}>
        <span className="project-name" title={project.name}>
          {project.name}
        </span>
        {project.description !== null && <span className="project-description muted">{project.description}</span>}
        {count !== undefined && (
          <span className="project-counts muted mono">
            {count.open} open · {count.done} done
          </span>
        )}
        {project.default && <span className="muted">default</span>}
        {project.archived && <Pill status="waiting">archived</Pill>}
      </button>
      <Actions project={project} ask={ask} turns={turns} />
      {ask.key === project.id && <ArchiveAsk {...props} />}
      <Refusal error={turns.error} />
    </li>
  );
}
