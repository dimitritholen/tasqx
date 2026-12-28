import { useEffect, useId, useRef, useState } from 'react';
import type { KeyboardEvent, ReactNode, RefObject } from 'react';

import { useOpenTask } from '../screens/ActivityRow';
import { isTaskReference } from '../screens/findTasks';
import type { FoundTask } from '../screens/findTasks';
import { showFound } from '../screens/route';
import { useTaskSearch } from '../screens/useTaskSearch';
import { isOpen, projectName } from '../state/open';
import { trapTab } from '../ui/focusTrap';
import { Kbd } from '../ui/primitives';
import { SCREENS } from './router';
import type { Route, Screen } from './router';

export type Command = { id: string; title: string; hint?: string; run: () => void };

export const SCREEN_TITLES: Record<Screen, string> = {
  dashboard: 'Dashboard',
  tasks: 'Tasks',
  triage: 'Triage',
  projects: 'Projects',
  memory: 'Memory',
  notes: 'Notes',
  graph: 'Graph',
  charts: 'Charts',
  reports: 'Reports',
  settings: 'Settings',
};

const SCREEN_HINTS: Partial<Record<Screen, string>> = {
  dashboard: 'g d',
  tasks: 'g t',
  triage: 'g i',
  projects: 'g p',
  memory: 'g m',
  notes: 'g n',
  graph: 'g g',
  charts: 'g c',
  reports: 'g r',
  settings: 'g ,',
};

export function shellCommands(actions: {
  navigate: (route: Route) => void;
  toggleTheme: () => void;
  toggleSidebar: () => void;
  toggleInspector: () => void;
  reconnect: () => void;
}): Command[] {
  return [
    ...SCREENS.map((screen) => ({
      id: `go-${screen}`,
      title: `Go to ${SCREEN_TITLES[screen]}`,
      hint: SCREEN_HINTS[screen],
      run: () => actions.navigate({ screen, query: {} }),
    })),
    { id: 'toggle-theme', title: 'Toggle theme', run: actions.toggleTheme },
    { id: 'toggle-sidebar', title: 'Toggle sidebar', run: actions.toggleSidebar },
    { id: 'toggle-inspector', title: 'Toggle inspector', run: actions.toggleInspector },
    { id: 'reconnect', title: 'Reconnect', run: actions.reconnect },
  ];
}

/** Substring match, forgiving of gaps: "gtk" still finds "Go to Tasks". */
function matches(text: string, query: string): boolean {
  let index = 0;
  for (const character of text.toLowerCase()) {
    if (character === query[index]) index += 1;
    if (index === query.length) return true;
  }
  return index === query.length;
}

/** One line of the palette: what it shows, and what picking it does. */
type Choice = { key: string; face: ReactNode; pick: () => void };

function CommandFace({ command }: { command: Command }) {
  return (
    <>
      <span>{command.title}</span>
      {command.hint && <Kbd keys={command.hint} />}
    </>
  );
}

function TaskFace({ task }: { task: FoundTask }) {
  return (
    <>
      <span className="palette-task">
        <span className="palette-line">
          <span className="mono muted">#{task.shortId}</span> {task.title}
        </span>
        {task.note !== undefined && <span className="palette-line palette-note">{task.note}</span>}
      </span>
      <span className="palette-facts">
        {!isOpen(task) && <span>{task.status}</span>}
        <span className="palette-line">{projectName(task.project)}</span>
      </span>
    </>
  );
}

/** The commands that match, then the tasks: the commands are there at once, so a task found later moves nothing. */
function useChoices(query: string, commands: Command[], field: RefObject<HTMLInputElement | null>, onClose: () => void) {
  const { found, says, searching } = useTaskSearch(query);
  const { said, open } = useOpenTask(
    () => undefined,
    (store, task) => {
      showFound(store, task);
      onClose();
    },
  );
  // What became of a pick is said until something else is typed.
  const [pickedAt, setPickedAt] = useState('');
  const pickTask = (task: FoundTask) => {
    setPickedAt(query);
    void open(task, field.current!);
  };
  const needle = query.trim().toLowerCase();
  // A number is a task: "7" is not the 7 in "last 7 days".
  const matching = isTaskReference(needle) ? [] : commands.filter(({ title, hint }) => matches(`${title} ${hint ?? ''}`, needle));
  const choices: Choice[] = [
    ...matching.map((command) => ({
      key: command.id,
      face: <CommandFace command={command} />,
      pick: () => {
        command.run();
        onClose();
      },
    })),
    // It closes once the task is there, so that a task that is gone is said here.
    ...(found?.tasks ?? []).map((task) => ({ key: task.id, face: <TaskFace task={task} />, pick: () => pickTask(task) })),
  ];
  const none = choices.length === 0 ? 'No matching command or task' : '';
  return { choices, says: (pickedAt === query && said) || (says ?? none), searching };
}

/** Which line is active, and the keys that move and pick it. */
function usePicking(choices: Choice[], searching: boolean, onClose: () => void) {
  const [active, setActive] = useState(0);
  const eager = useRef(false);
  const count = choices.length;
  const index = Math.min(active, count - 1);

  // An Enter that came before the answer picks the first line of it.
  useEffect(() => {
    if (!eager.current || searching) return;
    eager.current = false;
    choices[0]?.pick();
  });

  function onKeyDown(event: KeyboardEvent<HTMLInputElement>): void {
    if (event.key === 'Escape') {
      // The innermost Esc: nothing behind the palette sees this press.
      event.stopPropagation();
      onClose();
    } else if (event.key === 'Enter') {
      if (count === 0) eager.current = searching;
      else choices[index]!.pick();
    } else if (event.key === 'ArrowDown' && count > 0) setActive((index + 1) % count);
    else if (event.key === 'ArrowUp' && count > 0) setActive((index + count - 1) % count);
    else return;
    event.preventDefault();
  }

  const restart = () => {
    eager.current = false;
    setActive(0);
  };
  return { index, onKeyDown, restart };
}

function ChoiceList({ id, choices, index }: { id: string; choices: Choice[]; index: number }) {
  const list = useRef<HTMLUListElement>(null);
  useEffect(() => {
    list.current?.children[index]?.scrollIntoView?.({ block: 'nearest' });
  }, [index]);
  return (
    <ul ref={list} className="palette-list" id={id} role="listbox" aria-label="Commands and tasks">
      {choices.map(({ key, face, pick }, position) => (
        <li
          key={key}
          id={`${id}-${position}`}
          className="palette-option"
          role="option"
          aria-selected={position === index}
          onMouseDown={(event) => event.preventDefault()}
          onClick={pick}
        >
          {face}
        </li>
      ))}
    </ul>
  );
}

/** Mounted only while open; unmounting is what restores focus and resets state. */
export function CommandPalette({ commands, onClose }: { commands: Command[]; onClose: () => void }) {
  const [query, setQuery] = useState('');
  const inputRef = useRef<HTMLInputElement>(null);
  const listId = useId();
  const { choices, says, searching } = useChoices(query, commands, inputRef, onClose);
  const { index, onKeyDown, restart } = usePicking(choices, searching, onClose);

  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    inputRef.current?.focus();
    return () => previous?.focus?.();
  }, []);

  return (
    <div className="palette-backdrop" onMouseDown={onClose}>
      {/* Clicks inside the panel must not reach the closing backdrop. */}
      <div
        className="palette"
        role="dialog"
        aria-modal="true"
        aria-label="Command palette"
        onKeyDown={trapTab}
        onMouseDown={(event) => event.stopPropagation()}
      >
        <input
          ref={inputRef}
          className="palette-input"
          type="text"
          role="combobox"
          aria-label="Command"
          aria-expanded="true"
          aria-controls={listId}
          aria-activedescendant={index < 0 ? undefined : `${listId}-${index}`}
          aria-autocomplete="list"
          autoComplete="off"
          placeholder="Find a task, or type a command…"
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            restart();
          }}
          onKeyDown={onKeyDown}
        />
        <ChoiceList id={listId} choices={choices} index={index} />
        <p className="palette-says" role="status">
          {says}
        </p>
      </div>
    </div>
  );
}
