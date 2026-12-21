import { LINK_RELATIONS } from '../api/types';
import { relationSays } from '../state/neighbours';

/** The ways one task can be tied to something else, each read from its own end (#114). */

export type Kind = { value: string; says: string; method: 'dependency.add' | 'link.add' };

const DEPENDENCIES: Kind[] = [
  { value: 'blocked-by', says: 'blocked by', method: 'dependency.add' },
  { value: 'blocks', says: 'blocks', method: 'dependency.add' },
];
const LINKS = LINK_RELATIONS.flatMap((relation): Kind[] => [
  { value: `out:${relation}`, says: relationSays(relation, false), method: 'link.add' },
  { value: `in:${relation}`, says: relationSays(relation, true), method: 'link.add' },
]);
export const KINDS = [...DEPENDENCIES, ...LINKS];
