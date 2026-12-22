# Projects

A project is a name that keeps tasks together, such as `work` or `kitchen-remodel`.
It makes no folder on your disk. A task is in one project, or in none.

## tasqx init

Makes a project.

```console
tasqx init work
tasqx init home --desc "Everything around the house"
```

The first project becomes your default: `tasqx add` puts new tasks there. A second
project does not change the default. The command says which project is the default
now.

## tasqx use

Sets the default project.

```console
tasqx use home
```

From now on `tasqx add` puts new tasks in `home`. The project must exist and must
not be archived.

## tasqx projects

Lists your projects. A `*` marks the default.

| Command | What it does |
|---|---|
| `tasqx projects` | The projects you use now |
| `tasqx projects --all` | Archived projects too |

## tasqx archive

Puts a project away when you are finished with it. The tasks stay in your task file
with their history.

```console
tasqx archive kitchen-remodel
```

After that:

- You cannot add a task to the project, move a task into it, or make it the default.
- Its tasks are not in `tasqx next`, the working set or the dashboard's list. Name
  the project to see them: `tasqx next project:kitchen-remodel`.
- `tasqx report` still counts them, and `tasqx list status:pending` still shows
  them.
- If it was your default project, you have no default now. The command says so. Set
  a new one with [`tasqx use`](#tasqx-use).

`tasqx undo` does not take an archive back. Use `tasqx unarchive`.

## tasqx unarchive

Brings an archived project back.

```console
tasqx unarchive kitchen-remodel
```

The command says how many open tasks count again in your working list. A task that is
scheduled for later comes back on its date. The command does not make the project your
default again.

A project that is not archived exits with 5. A name tasqx does not know exits
with 4.

## Take a task out of its project

```console
tasqx modify 42 --clear project
```
