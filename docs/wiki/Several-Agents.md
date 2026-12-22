# Several agents

More than one agent can work on the same tasks. `tasqx work` starts an agent on a task.
Claims keep two agents off the same one.

## tasqx work

Starts Claude Code or Codex on a task:

```console
tasqx work 12 --agent claude
```

tasqx runs the `claude` or `codex` you have installed, in this terminal. You must be
signed in there. tasqx has no AI and no account of its own.

1. tasqx [claims](Working-on-Tasks.md#tasqx-claim) the task for 24 hours and starts its
   clock.
2. The agent gets the [brief](Working-on-Tasks.md#tasqx-brief) of the task, its checks,
   and your [standing rulings](Memory.md#standing-docs). If the task has no checks, the
   agent asks you first what "done" means.
3. When the agent stops, the clock stops and the claim ends.

You can leave everything out:

- **`tasqx work`** opens a list to choose a task. Press `enter` on the one you want.
  Tasks that are running or claimed are not in it.
- **Without `--agent`**, tasqx uses the agent of last time. The first time it uses the
  one you have. If you have both, it asks. To change it later:
  `tasqx config set work.agent codex`.

In a script tasqx does not ask. Give both, or the command exits with 2.

The command ends with the exit code of the agent. tasqx does not change the files in
`~/.claude` or `~/.codex`.

### When tasqx itself was ended

If `tasqx work` is killed, or the computer goes down, step 3 does not happen: the clock
goes on and the claim stays for the rest of its 24 hours. tasqx cannot do this for you
later, because the agent may still be at work. When it is not, give the task back:

```console
tasqx stop 12 --force-claim
tasqx release 12 --force-claim
```

The clock counted until you stopped it. To take the extra time off, use
[`tasqx adjust`](Working-on-Tasks.md#tasqx-adjust). The next `tasqx work` removes the files the old one left in your temp folder, once the agent has
ended too.

## tasqx hook

You do not run this yourself. `tasqx work` gives it to the agent, so that tasqx knows
which session worked on the task. That is needed to
[count its tokens](../guides/token-accounting.md#three-channels).

Claude Code uses it without a question. **Codex asks you to trust it once:** start
`codex`, type `/hooks`, and trust `tasqx hook codex`. If you do not, Codex skips it, and
`tasqx work` looks for the session in the Codex logs. That fails when two Codex sessions
start in the same folder at the same time.

## Claims, proposals and notes

These parts help when agents work side by side:

- **Claims.** An agent claims a task with `tasqx_start_task` and `claim: true`. Other
  agents then do not get it. See [`tasqx claim`](Working-on-Tasks.md#tasqx-claim).
- **Forgotten tasks.** An active task that nobody works on any more is
  [pointed out](Finding-Tasks.md#tasks-without-progress), with who holds it or who started it.
- **Proposals.** Run `tasqx config set mcp.add_status triage`. A task an agent adds
  then waits for your answer, unless the agent gives it a status. See
  [`tasqx triage`](Working-on-Tasks.md#tasqx-triage).
- **The same task twice.** When an agent adds a task, the answer has `similar`: open
  tasks that look like it.
- **Pull requests.** Your CI can start and finish a task when its pull request opens
  and merges. See [`tasqx git`](Working-on-Tasks.md#tasqx-git).

Start the [daemon](The-Daemon.md) when several agents work at once. All changes then go
through one program.

## One rule for anything automated

Write `tasqx list`, never only `tasqx`. In a terminal, `tasqx` alone opens the
[dashboard](Dashboard-and-Live-View.md#tasqx-dashboard) and waits for a key. Many tools
that run agents give each command its own terminal, so the command never ends.
