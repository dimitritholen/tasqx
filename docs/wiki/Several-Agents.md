# Several agents

More than one agent can work from the same store. `tasqx work` starts them, claims
keep them off each other's tasks, and a pull request can finish the task it names.

## Claims, proposals and notes

- **Claims.** With more than one agent on a store, `tasqx_start_task` with `claim: true` and
  `tasqx_work` `release` when done: a claimed task leaves the other agents'
  `next` and `@working`, and `@claimed` lists what is held. See
  [Working on Tasks](Working-on-Tasks.md#tasqx-claim).
- **Proposals.** `tasqx config set mcp.add_status triage` makes a task an
  agent adds over MCP without naming a `status` a proposal that waits for your
  `tasqx triage`, `accept`, `decline` or `duplicate`. See [Working on Tasks](Working-on-Tasks.md#tasqx-triage).
- **Duplicates.** `tasqx_add_task` returns `similar`, the open tasks in the same
  project that read like the new one; look before adding another.
- **Notes.** `tasqx_note` captures a thought that is not yet
  a task or a memory doc. See [Notes](Notes.md).
- **Pull requests.** A CI step, hook or script that calls `tasqx git event`
  starts or completes the task a PR names; tasqx does not watch GitHub itself.
  See [Working on Tasks](Working-on-Tasks.md#tasqx-git).
- **Stale rulings.** A memory hit carries `stale_refs`, the files and symbols
  it cites that the checkout no longer has. See [Memory](Memory.md).
- **Setup.** `tasqx setup --list` shows what is installed and `--yes --only retro`
  installs one item without the checklist. See [Connect your agent](Connect-Your-Agent.md).

## tasqx work

Starts your agent on a task in one command. tasqx runs the official `claude`
or `codex` binary on your PATH, on this terminal, and waits for it. It holds no
AI and no credentials of its own: the agent is logged in your way.

```console
tasqx work 12 --agent claude
```

Before the agent starts, tasqx claims the task for 24 hours and starts its
timer. The agent gets the task's brief, its acceptance checks and your
standing rulings as start context: the rulings for this directory's project,
ranked for the task, with the ones it pins first. When the task has no
checks yet, the agent is told to ask you what "done" means and to record it
with `tasqx_modify_task` `add_check` before it starts. When the agent exits, the timer stops
and the claim is released. The agent's exit code is the command's.

Every argument is optional:

- `tasqx work` without a ref opens the [`pick`](Getting-Started.md) browser on
  what `tasqx next` would answer, under the heading `CHOOSE A TASK TO LAUNCH`.
  Enter launches the marked task; while you type a search, Enter only ends the
  typing, and it takes a second press to launch: holding the key down does not. Tasks someone has claimed and tasks that are already running are left
  out.
- Without `--agent`, tasqx uses the agent you chose last time. If only one is
  installed, it uses that one. Otherwise it asks once, with the default under
  Enter, and remembers the answer. `tasqx config set work.agent codex` changes
  the remembered agent.

Leaving the browser or the question changes nothing. In a script or a pipe
nothing is asked: a missing ref or agent exits 2 and names the flag to pass.

The agent also gets `TASQX_WORK_TASK`, `TASQX_WORK_SESSION` and
`TASQX_WORK_CONTEXT` in its environment (Codex also gets
`TASQX_WORK_SESSIONS`, see [tasqx hook](#tasqx-hook)), and the store `tasqx work` used
(`TASQX_DB`, plus `TASQX_SOCK` through a daemon), so the agent's own tasqx
calls reach the same store. The agent owns the terminal, so `--json` does not
apply to `tasqx work`. Claude Code gets the context through
`--append-system-prompt-file` and Codex through `-c developer_instructions`.
tasqx never edits `~/.claude` or `~/.codex`.

## tasqx hook

`tasqx work` also registers one hook command for the session, on the
`SessionStart` and `SessionEnd` events: `tasqx hook claude` for Claude Code,
through `--settings`, and `tasqx hook codex` for Codex, through `-c hooks.*`.
You do not run it yourself. The command is always the same; it reads the event
from the JSON the agent writes on its stdin. It acts only inside the
`tasqx work` session it was registered for, and it never breaks the agent:
anything it cannot do is one line on stderr, and it exits 0.

The session's tokens are measured from its transcript when the task
completes, by a running daemon with `tokens.enabled` on (it is off by default;
see [token accounting](../guides/token-accounting.md)). A task that is never
completed shows no tokens for its work sessions; one completed without that
setup is measured once such a daemon runs, while the transcript is still on
disk. Codex picks its own session id, and `tasqx hook codex` tells it to
`tasqx work`, which records it on the task when codex exits. When the agent
runs `tasqx done` on its task before then, that `done` names codex and the
session itself: the id the hook gave, or without the hook the one rollout codex
started in the launch directory. When that session is not known (after a
`/new` inside codex, or with no single matching rollout), the `done` names
nothing, and that session goes unmeasured rather than another one counted. When an earlier session (a Claude one, say) also worked
on the task since its last completion, the `done` names nothing, so the earlier
session is measured, and the codex session that finished the task is not.

Codex runs a hook only after you trust it, and skips an untrusted one without
a word. Trust it once: start `codex`, run `/hooks`, and trust
`tasqx hook codex`. Until you do, `tasqx work` finds the session from the
rollout codex wrote in this directory, and tells you once how to trust the
hook (`work.codex_hook_hint` remembers that it did). When two codex sessions
started in this directory while it ran, tasqx cannot tell which was its own,
says so, and records neither.

## One rule for anything automated

A bare `tasqx` on what looks like an interactive terminal opens the
full-screen [dashboard](Dashboard-and-Live-View.md#tasqx-dashboard) and waits
for a key. Harnesses that allocate a pty look interactive. So in scripts and
agent tooling, always spell the verb: `tasqx list`, never bare `tasqx`.
