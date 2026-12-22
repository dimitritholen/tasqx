import { useId } from 'react';

/** The standing flag of a doc, with what it does in words: it is read by agents nobody asks first. */
export function StandingField({ project, checked, onChange }: { project: string; checked: boolean; onChange: (checked: boolean) => void }) {
  const hint = useId();
  return (
    <div className="field">
      <label className="memory-standing">
        <input type="checkbox" checked={checked} aria-describedby={hint} onChange={(event) => onChange(event.target.checked)} /> Standing ruling
      </label>
      <span className="field-hint" id={hint}>
        {`Every agent session ${project === '' ? 'in every project' : `in project ${project}`} is sent a standing document when it starts, until you clear this.`}
      </span>
    </div>
  );
}
