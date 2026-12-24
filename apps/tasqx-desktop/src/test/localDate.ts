/** The date it is here at `ms`, `2026-12-25`: a day is the reader's own (D377), and `toISOString` gives the one in UTC. */
export function localDate(ms: number = Date.now()): string {
  const day = new Date(ms);
  return [day.getFullYear(), day.getMonth() + 1, day.getDate()].map((part) => String(part).padStart(2, '0')).join('-');
}
