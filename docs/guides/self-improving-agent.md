# A self-improving agent

An agent forgets what it learned when a session ends. tasqx asks it to write that down,
so the next session can find it.

This needs an agent that is [connected](../wiki/Connect-Your-Agent.md) and may write.

## The retro block

When an agent finishes a task, the answer of `tasqx_complete_task` has six short
questions in it:

1. Did the user correct you?
2. Was what you made the same as what was asked?
3. Did you do something twice?
4. Did you find out something that is written nowhere?
5. Would you do something differently?
6. Is there a procedure here that others will repeat?

If nothing went wrong, one line is enough. Otherwise the agent writes a note on the task
that starts with `retro:`. A correction from you becomes a
[standing document](../wiki/Memory.md#standing-docs), so the next session knows it from
the start.

You do not have to install anything for this. An agent can leave the questions out with
`include_retro: false`, for example when it finishes many small tasks.

## The retro skill

For a closer look at the end of a session there is a skill for Claude Code:

```console
tasqx setup --only retro --yes
```

Type `/retro` at the end of a session, or `/retro 123` for one task. It does not start by
itself.

It looks at the tasks that were finished in the session, and picks the ones where
something went wrong or something new was found. A separate agent reads those tasks and
answers the questions. So your own session does not get longer.

It then does one of these things with what it finds:

- A fact goes to memory, if it is not there yet.
- Something that must never happen again is told to you. You can make a hook for it.
- A procedure becomes a task named `skill candidate: …`. When it is seen a second time,
  it becomes a skill.

Codex and Gemini do not get this skill, because it uses an agent that only Claude Code
has.

If you changed the skill yourself, setup leaves it alone. `--force` puts the original
back.

## What accumulates, and how to read it

| What | Where it is | How you find it |
|---|---|---|
| What a task taught | A note on the task that starts with `retro:` | `tasqx show 12` |
| Facts and rules | Memory | `tasqx memory search "retry"` |
| Procedures | Tasks with the tag `skill-candidate` | `tasqx list +skill-candidate` |

The agent finds the first two by itself. Look at the third now and then.

## Other clients

Every connected agent gets the questions. For the longer review, copy the steps from
[the skill](../../.claude/skills/retro/SKILL.md) to the instructions of your agent.
