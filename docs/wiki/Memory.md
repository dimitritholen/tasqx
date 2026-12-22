# Memory

Memory holds what you and your agents want to know later: decisions, instructions and
rules of a project. Each piece is a document. Search looks in your documents, and in
the notes on your tasks.

An agent searches here before it starts, so it does not have to ask you again.

## tasqx memory import

Puts markdown files in memory. Each `.md` file becomes one document, and its first
heading becomes the title.

```console
tasqx memory import docs/adr
```

- Folders inside that folder are not read. Run the command once for each folder.
- Run it again when the files change. It replaces the old text and makes no copies.
- If one file cannot be read, nothing is imported.
- The [desktop app](Desktop-App.md) can do this too, under **Memory**. For a
  folder outside a git repository, keep to one of the two: the app knows a file by
  its whole path, and the command by the path from where you ran it, so the other
  one would make a copy.

`--project work` puts the documents with a project. A document without a project is for
every project.

**Read changed files again:**

```console
tasqx memory import --refresh
```

This looks at every document that came from a file, and reads the changed files again.
If a file is gone, the document stays and the command names it. An agent with write
access does this by itself when its session starts.

**Two copies of a repository.** tasqx knows a document by the name of the repository
folder and the path in it, such as `myapp/docs/adr/001.md`. If you import two clones
with the same folder name, the second import is refused, and exits with 5. A git
worktree is not a clone, and works.

**Files outside a repository.** A file that is not in a git repository, and not in the
folder you run the command from, is known by its full path, such as `C:/notes/a.md`.
Older versions stored this as `//?/C:/notes/a.md` on Windows. That is still the same
document: importing the folder again updates it and makes no copy.

## tasqx memory add

Stores one document that you type:

```console
tasqx memory add "Deploy runbook" "Deploys go through the blue-green pipeline"
```

| Option | What it does |
|---|---|
| `--project work` | Puts it with a project |
| `--source docs/deploy.md` | Says where the text comes from. Two documents cannot have the same source |
| `--standing` | Makes it a [standing document](#standing-docs) |

If memory already has a document that looks like the new one, the command names it. You
can then change that one, and remove the new one.

### Standing docs

A standing document is a rule for every session, for example "always run the tests
before a commit". Agents get it at the start of a session and do not have to search for
it.

```console
tasqx memory add "Test rule" "Run the tests before each commit." --standing --project work
tasqx memory list --standing
```

Keep them few and short. There is limited room in what an agent gets at the start.
From 16 standing documents in one project, `add` advises you to join or remove some.

## tasqx memory search

Searches documents and task notes, by meaning and by words. A search for
`sign-in failures` also finds a text about login errors.

<!-- fixture: memory-search -->
```console
$ tasqx memory search release canary
"release" "canary"   3 hits

release-process  docs/release.md  eb864f1e-e68a-4d96-af89-597bd0d2d52e
    …Cut the release branch on Monday, tag after the canary has run…
Write the migration guide for SDK 3.0  annotation on #51
    some words  …the guide ships WITH the 3.0 release, not after it. A…
pricing-page-decisions  0787b26d-9e2e-4be5-ab66-ec953102fad3
    some words  …The release of v2 waits for legal to sign off the new…

some words marks a hit that has only some of the words
```

A line with `≈` was found by its meaning only. The number is how close it is: 1 is the
same. `some words` means that not all your words are in it. `stale` means that the file
changed after you imported it.

The model that compares meaning is part of tasqx. It knows English best, and needs no
network.

| Option | What it does |
|---|---|
| `--limit 20` | Shows 20 results. The default is 10 |
| `--scope docs` | Searches only documents. `annotations` searches only task notes |
| `--mode lexical` | Finds only the exact words. Use it for a number or a name |
| `--mode semantic` | Compares only meaning |
| `--min-similarity 0.5` | How close the meaning must be, from 0 to 1. The default is 0.30 |
| `--source-prefix myrepo/docs/` | Only documents whose source starts with this |
| `--raw` | Uses the search rules of SQLite FTS5, such as `pipel*` |

## tasqx memory list

Shows all documents. The last changed is at the top.

```console
tasqx memory list
```

In a terminal it opens a full screen:

| Key | What it does |
|---|---|
| `j`, `k` or the arrows | Move down and up |
| `/` | Search |
| `enter` | Read the document. `esc` goes back |
| `q` | Leave |

In a pipe, and with any of these options, it prints a table:

| Option | Shows |
|---|---|
| `--standing` | Only standing documents |
| `--limit 20` | Twenty documents. `--offset 20` skips the first twenty |
| `--unscoped-only` | Only documents without a project |
| `--project work --include-unscoped` | Documents of `work`, and those without a project |

## tasqx memory show

Shows one document. The id is in the results of `search` and `list`.

```console
tasqx memory show 019f8422-7b3e-7c41-a2d9-6f1b0e5c8a12
```

## tasqx memory update

Changes a document. It keeps its id.

```console
tasqx memory update 019f8422-7b3e-7c41-a2d9-6f1b0e5c8a12 --body "corrected text"
```

You can change `--title`, `--body`, `--source`, `--project` and
`--standing true|false`. What you leave out stays as it is.

If the text is wrong, use `update`. When you add a second document beside a wrong one,
search finds both.

In a script, `--expected-rev` stops you from writing over someone else's change, as in
[`tasqx modify`](Adding-and-Editing-Tasks.md#tasqx-modify).

## tasqx memory rm

Removes a document for good. `tasqx undo` cannot bring it back.

```console
tasqx memory rm 019f8422-7b3e-7c41-a2d9-6f1b0e5c8a12
```

## tasqx memory verify

Finds documents that name code that is no longer there. Run it inside the git
repository, for example after you renamed files.

```console
tasqx memory verify
```

It looks at every `path`, `path:line` and `path::symbol` between backticks in a
document.

| Result | Meaning |
|---|---|
| `ok` | Everything it names is there |
| `missing_path` | A file or folder is gone |
| `missing_symbol` | The file is there, but not the function or type |
| `unverifiable` | It names no code, or it is about another repository |

The command prints the documents with something missing. It always exits with 0. Correct
them with [`tasqx memory update`](#tasqx-memory-update).

## Why this matters for AI agents

An agent that is connected through [MCP](Connect-Your-Agent.md) uses the same memory.
It can search with read access. Writing needs write access.

[Instructions to paste](../guides/agent-starter-prompt.md) tells an agent when to search
and what to store.
