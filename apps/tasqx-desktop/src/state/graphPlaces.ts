import type { GraphEdgeRow } from '../api/types';
import type { GraphModel } from './graph';

type Place = { x: number; y: number };

/** How many directions are tried around a neighbour. */
const DIRECTIONS = 16;

const apart = (a: Place, b: Place): number => Math.hypot(a.x - b.x, a.y - b.y);

interface Spread {
  middle: Place;
  /** How far apart the nodes are about. */
  step: number;
  /** `place`, or the nearest one in the square around what is drawn: the renderer's frame, which is not made larger for a new node. */
  within: (place: Place) => Place;
}

function spreadOf(places: Place[]): Spread {
  const [xs, ys] = [places.map(({ x }) => x), places.map(({ y }) => y)];
  const [left, right, top, bottom] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  const wide = Math.max(right - left, bottom - top) || 10;
  const middle = { x: (left + right) / 2, y: (top + bottom) / 2 };
  const clamp = (value: number, around: number) => Math.min(around + wide / 2, Math.max(around - wide / 2, value));
  return {
    middle,
    step: wide / Math.sqrt(places.length + 1),
    within: ({ x, y }) => ({ x: clamp(x, middle.x), y: clamp(y, middle.y) }),
  };
}

/** Every node an edge ties `id` to. */
function neighboursOf(edges: GraphEdgeRow[]): (id: string) => string[] {
  const of = new Map<string, string[]>();
  const tie = (from: string, to: string) => void of.set(from, [...(of.get(from) ?? []), to]);
  for (const { from, to } of edges) {
    tie(from, to);
    tie(to, from);
  }
  return (id) => of.get(id) ?? [];
}

/**
 * A place for each node that joins a drawing whose nodes stay where they are:
 * around a neighbour that is drawn, or else the middle, in the direction with
 * the most room. No layout pass, which would move the rest.
 */
export function freeSpots(graph: GraphModel, edges: GraphEdgeRow[]): (id: string) => Place {
  const places = graph.mapNodes((_id, { x, y }): Place => ({ x, y }));
  const { middle, step, within } = spreadOf(places);
  const neighbours = neighboursOf(edges);
  return (id) => {
    const anchor = neighbours(id).find((other) => graph.hasNode(other));
    const from = anchor === undefined ? middle : graph.getNodeAttributes(anchor);
    let best = { place: { x: from.x, y: from.y }, room: -1 };
    for (let at = 0; at < DIRECTIONS; at += 1) {
      const angle = (at / DIRECTIONS) * Math.PI * 2;
      const place = within({ x: from.x + Math.cos(angle) * step, y: from.y + Math.sin(angle) * step });
      const room = Math.min(...places.map((other) => apart(place, other)));
      if (room > best.room) best = { place, room };
    }
    places.push(best.place);
    return best.place;
  };
}
