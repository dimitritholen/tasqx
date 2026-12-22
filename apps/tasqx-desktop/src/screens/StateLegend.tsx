/** "▶ running ▷ stalled ⊘ blocked ⧗ waiting": what the rail's marks mean, under the table. */
export function StateLegend() {
  return (
    <p className="state-legend">
      <span>
        <span className="rail-run">▶</span> running
      </span>
      <span>
        <span className="rail-stalled">▷</span> stalled (no progress)
      </span>
      <span>
        <span className="rail-blocked">⊘</span> blocked (unmet dependency)
      </span>
      <span>
        <span className="rail-wait">⧗</span> waiting
      </span>
      <span>no mark · pending</span>
      <span>triage, backlog, done and cancelled show their word in the Due cell</span>
    </p>
  );
}
