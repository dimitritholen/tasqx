import type { Link } from '../api/types';

/** The explicit links of a doc or an annotation. */
export function BackLinks({ links }: { links: Link[] }) {
  if (links.length === 0) return null;
  return (
    <section className="inspector-section" aria-labelledby="memory-backlinks">
      <h3 id="memory-backlinks">Backlinks</h3>
      <ul className="link-list">
        {links.map((link) => (
          <li key={link.id} className="mono">
            {link.from} —{link.relation}→ {link.to}
          </li>
        ))}
      </ul>
    </section>
  );
}
