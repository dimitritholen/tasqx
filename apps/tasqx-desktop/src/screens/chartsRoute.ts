import { updateQuery } from '../shell/router';
import type { Query } from '../shell/router';
import { NO_PROJECT } from '../state/charts';

/**
 * What the Charts address says (D328): the tab, the project, the weeks and the
 * include-done switch, so a chart is a link.
 */

export const CHART_MODES = [
  { id: 'dag', label: 'Dependencies', hint: 'DAG' },
  { id: 'treemap', label: 'Shape', hint: 'treemap' },
  { id: 'flow', label: 'Flow', hint: 'burn-up' },
  { id: 'sky', label: 'Sky', hint: '3D' },
] as const;
export type Mode = (typeof CHART_MODES)[number]['id'];
/** What the screen opens on; the address leaves it out. */
const FIRST: Mode = 'flow';

/** An unknown tab, and the flow's old name, are the first one. */
export const modeOf = (query: Query): Mode => CHART_MODES.find((mode) => mode.id === query['chart'])?.id ?? FIRST;
export const openMode = (id: Mode) => updateQuery({ chart: id === FIRST ? null : id });

export const QUARTER = 13;
export const RANGES = [
  { weeks: 4, label: '4 weeks' },
  { weeks: 8, label: '8 weeks' },
  { weeks: QUARTER, label: 'Quarter' },
];
const DEFAULT_WEEKS = 8;
export const weeksOf = (query: Query): number => RANGES.find((range) => String(range.weeks) === query['weeks'])?.weeks ?? DEFAULT_WEEKS;
export const setWeeks = (weeks: number) => updateQuery({ weeks: weeks === DEFAULT_WEEKS ? null : String(weeks) });

/**
 * Which tasks are in the picture. Any text can be a project's name, so "all"
 * and "no project" are never one: they are the absence of the `project` key
 * and a key of their own.
 */
export type Scope = { all: true } | { all: false; project: string | null };
export const scopeOf = (query: Query): Scope => {
  if (query['unassigned'] === '1') return { all: false, project: null };
  return query['project'] === undefined ? { all: true } : { all: false, project: query['project'] };
};
export const setScope = (scope: Scope) =>
  updateQuery({ project: scope.all ? null : scope.project, unassigned: !scope.all && scope.project === null ? '1' : null });
export const nameOf = (scope: Scope): string => (scope.all ? 'all projects' : (scope.project ?? NO_PROJECT));

/** A select's values are text: a project's is marked as one, so its name cannot be read as another option. */
export const optionOf = (scope: Scope): string => (scope.all ? 'all' : scope.project === null ? 'none' : `=${scope.project}`);
export const scopeFrom = (option: string): Scope => (option === 'all' ? { all: true } : { all: false, project: option === 'none' ? null : option.slice(1) });
