import type { TaskDetail } from '../api/types';

/** What the reader sees of a check: marking or removing it is decided on this. */
export const seen = (id: string) => (task: TaskDetail) => {
  const check = task.checks.find((each) => each.id === id);
  return check === undefined ? undefined : JSON.stringify([check.body, check.state, check.evidence]);
};
/** The field a check's evidence is typed in. */
export const evidenceOf = (check: string) => `evidence:${check}`;
