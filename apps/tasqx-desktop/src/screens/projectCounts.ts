import { useConnection } from '../api';
import type { ApiClient } from '../api';
import { ApiError } from '../api/envelope';
import type { Project, Summary } from '../api/types';
import { useStore } from '../state/store';
import { useLiveRead } from '../state/useLiveRead';
import type { LiveRead } from '../state/useLiveRead';
import { archiveSubject } from './projectWords';
import type { Counted, ProjectCount } from './projectWords';

/** How many tasks each project has, for its row and for the question before it is archived (#106). */

interface Counts {
  at: number;
  of: Map<string, ProjectCount>;
}

const SLOT = 'project-counts';
const NO_TASKS: ProjectCount = { open: 0, overdue: 0, done: 0 };

const countOf = ({ of }: Counts, project: string): ProjectCount => of.get(project) ?? NO_TASKS;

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

export interface ProjectCounts {
  read: LiveRead<Counts>;
  /** What was counted last: undefined while nothing was. */
  last: (project: string) => ProjectCount | undefined;
  /** What there is to say of it before the project is archived. */
  counted: (project: string) => Counted;
  /**
   * Throws unless a new count still says what the reader was shown. A deadline
   * that passes sends no event, so what is on screen may be behind. What
   * changes between this count and the write after it is not seen.
   */
  check: (project: Project, shown: string) => Promise<void>;
}

export function useProjectCounts(): ProjectCounts {
  const { store } = useStore();
  const { client } = useConnection();
  const read = useLiveRead<Counts>(SLOT, '', 'reports', readCounts);
  const last = (project: string) => read.data && countOf(read.data, project);

  async function check(project: Project, shown: string): Promise<void> {
    const { owner } = store.fields.live();
    const again = () => readCounts(client).then((counts): Counted => countOf(counts, project.name), (): Counted => 'unreadable');
    const now = await store.fields.comparing(project.id, again);
    if (store.fields.live().owner !== owner) throw new ApiError('conflict', 'another store was opened; nothing was archived');
    if (archiveSubject(project, now) === shown) return;
    // The question shows what is counted here, and then asks again.
    await store.reads.run(SLOT, () => readCounts(client));
    throw new ApiError('conflict', 'its open tasks changed; nothing was archived');
  }

  return { read, last, counted: (project) => (read.error === null ? (last(project) ?? 'reading') : 'unreadable'), check };
}
