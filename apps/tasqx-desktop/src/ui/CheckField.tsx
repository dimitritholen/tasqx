import { useId, type InputHTMLAttributes } from 'react';

/** A checkbox with its words beside it, which are a part of what can be clicked, and the messages under both. */
export function CheckField({
  label,
  hint,
  error,
  ...input
}: { label: string; hint: string; error?: string } & Omit<InputHTMLAttributes<HTMLInputElement>, 'type' | 'id'>) {
  const id = useId();
  const errorId = error === undefined ? undefined : `${id}-error`;
  return (
    <div className="check-field">
      <label>
        <input {...input} type="checkbox" aria-describedby={[`${id}-hint`, errorId].filter(Boolean).join(' ')} aria-invalid={error === undefined ? undefined : true} />
        <span>{label}</span>
      </label>
      <span className="field-hint" id={`${id}-hint`}>
        {hint}
      </span>
      {error !== undefined && (
        <span className="field-error" id={errorId} role="alert">
          {error}
        </span>
      )}
    </div>
  );
}
