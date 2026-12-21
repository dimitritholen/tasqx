import { useMemo } from 'react';

import { navigate } from '../shell/router';
import { useShortcuts } from '../shell/shortcuts';
import { Icon } from '../ui/icons';
import { Button, Kbd } from '../ui/primitives';

const FIRST_STEPS: [string, string][] = [
  ['Add a first task here, or from any terminal:', 'tasqx add "Ship the pricing page" project:website due:fri'],
  ['Give your agents a memory to search:', 'tasqx memory import docs/'],
  ['Connect Claude Code, Codex or another MCP client:', 'tasqx setup'],
];

/** A store with no task in it at all: what to do first, instead of six zeros. */
export function FirstRun() {
  const add = () => navigate({ screen: 'tasks', query: {} });
  useShortcuts(useMemo(() => [{ keys: 'n', run: add }], []));
  return (
    <div className="screen screen-wide">
      <div className="first-run">
        <h2>Nothing to track yet</h2>
        <p>tasqx keeps your tasks, your project memory and what your agents did. Start with any of these; the dashboard fills in as you go.</p>
        <div className="empty-actions">
          <Button variant="primary" aria-keyshortcuts="n" onClick={add}>
            <Icon name="plus" />
            Add a task <Kbd keys="n" />
          </Button>
          <Button onClick={() => navigate({ screen: 'memory', query: {} })}>
            <Icon name="memory" />
            Memory
          </Button>
        </div>
        <ol className="first-steps">
          {FIRST_STEPS.map(([why, command]) => (
            <li key={command}>
              {why}
              <code className="cli-sample">
                <span className="cli-prompt" aria-hidden="true">
                  ${' '}
                </span>
                {command}
              </code>
            </li>
          ))}
        </ol>
      </div>
    </div>
  );
}
