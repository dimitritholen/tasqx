import { useConnection } from '../api';
import type { ApiClient } from '../api';
import { readShownProjects } from '../api/baseline';
import { ApiError } from '../api/envelope';
import type { Project, Summary } from '../api/types';
import { useStore } from '../state/store';
import { useLiveRead } from '../state/useLiveRead';
import type { LiveRead } from '../state/useLiveRead';
import type { Still } from './PaneAsk';
import { archiveSubject } from './projectWords';
import type { Counted, ProjectCount } from './projectWords';

/** How many tasks each project has, for its row and for the question before it is archived (#106). */

interface Counts {
  at: number;
  of: Map<string, ProjectCount>;
}

/** How long a count may take: somebody waits for it. A report has far more, as it may replay a large store (D296). */
export const COUNT_LIMIT_MS = 5_000;

/** The slot they are held in. */
export const COUNTS = 'project-counts';
const NO_TASKS: ProjectCount = { open: 0, overdue: 0, done: 0 };

const countOf = ({ of }: Counts, project: string): ProjectCount => of.get(project) ?? NO_TASKS;

/** What `read` answers, unless that takes too long. An answer after that is let go. */
async function inTime<T>(read: Promise<T>): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new ApiError('internal', `the daemon did not answer in ${COUNT_LIMIT_MS / 1000} s`)), COUNT_LIMIT_MS);
  });
  try {
    return await Promise.race([read, late]);
  } finally {
    clearTimeout(timer);
  }
}

const readCounts = (client: ApiClient): Promise<Counts> => inTime(countAll(client));

/** Done and not-cancelled task counts per project: `report.summary` can group by one key at a time. */
async function countAll(client: ApiClient): Promise<Counts> {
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
   * Throws unless the project and its tasks, read again, are what the reader
   * was shown, and `still` lets it pass after that: the write is to follow at
   * once. A deadline that passes sends no event, so what is on screen may be
   * behind. What changes between this read and the write is not seen.
   */
  check: (project: Project, shown: string, still: Still) => Promise<void>;
}

export function useProjectCounts(): ProjectCounts {
  const { store } = useStore();
  const { client } = useConnection();
  const read = useLiveRead<Counts>(COUNTS, '', 'reports', readCounts);
  const last = (project: string) => read.data && countOf(read.data, project);

  async function check(project: Project, shown: string, still: Still): Promise<void> {
    const { owner } = store.fields.live();
    const [count, projects] = await store.fields.comparing(project.id, async () => {
      const counted = await readCounts(client).then((all): Counted => countOf(all, project.name), (): Counted => 'unreadable');
      // Last, as the counts may take long: a default that is set meanwhile is in it.
      return [counted, await inTime(readShownProjects(client, store)).catch(() => null)] as const;
    });
    still();
    if (store.fields.live().owner !== owner) throw new ApiError('conflict', 'another store was opened; nothing was archived');
    // Only the counts may be unknown with the reader's yes: the question does not say that the default may be, too.
    if (projects === null) throw new ApiError('unavailable', 'the project could not be read again; nothing was archived');
    const now = projects.find(({ id }) => id === project.id);
    if (now !== undefined && archiveSubject(now, count) === shown) return;
    // The question shows how it is now, and then asks again. Read once more: a later count may be on its way or here already.
    await store.reads.run(COUNTS, () => readCounts(client));
    still();
    throw new ApiError('conflict', 'it changed since it was read; nothing was archived');
  }

  return { read, last, counted: (project) => (read.error === null ? (last(project) ?? 'reading') : 'unreadable'), check };
}
