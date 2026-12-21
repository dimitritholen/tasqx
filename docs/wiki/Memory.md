# Memory

tasqx can remember more than tasks. The memory system stores knowledge —
runbooks, decisions, conventions, research — and makes it searchable together
with every task annotation you've ever written. For AI agents this is the
difference between starting cold every session and starting informed.

## tasqx memory add

Store one knowledge document. The body is kept exactly as given.

```console
tasqx memory add "Deploy runbook" "Deploys go through the blue-green pipeline"
```

- `--standing` marks the doc as standing: a ruling that belongs in every
  session of its project (or every project, when unscoped) until it is
  cleared, so a correction given once is not forgotten by recency. MCP
  clients receive standing docs when a session starts. Past 15
  standing docs in one scope, `add` answers with a hint to merge or retract.
- `--source` names where the doc came from, and names one doc: a source
  another document already holds is refused with `conflict` (exit 5), naming
  that document, so `import` always knows which one to replace. The same
  goes for `update --source`.

When a doc of the same project, or an unscoped one, already reads like the
new doc, `add` still stores it and prints a `note:` line naming that doc, up
to three of them, so you can update or remove one instead of keeping both.
`--json` carries them as `similar`, an empty list when there are none.

## tasqx memory list

Browse your documents without a query — the enumeration `search` cannot do,
since ranking needs words to rank.

```console
tasqx memory list
```

- On a terminal this opens a full-screen browser: `j`/`k` move, `/` searches
  as you type, Enter opens the document, Esc goes back to the same row, `q`
  leaves. The document under the cursor shows how it starts: under its title,
  or in a pane beside the list from 96 columns up. An open document keeps its
  headings, step numbers, checkboxes and indentation. Its source, full ID and
  creation date come after the text.
- Piped, under `--json`, or with `--limit`/`--offset`, it prints one line per
  document instead — a screen would be the wrong answer to a pipe.
- Newest-modified first, paged the same way as `tasqx list`.
- `--standing` lists only the standing docs (and prints the table).
- `--include-unscoped` (with `--project`) adds the docs that belong to no project; `--unscoped-only` lists only those (both print the table).

## tasqx memory search

Search over your documents *and* your task annotations, by meaning as well as
by words: a note that says "login errors" is found by `sign-in failures`. An
embedding model built into the binary ranks entries by meaning beside full-text
search (bm25), the two lists are fused, and each hit says which found it.

```console
tasqx memory search blue-green
```

- Plain words are matched as phrases, so hyphens and dots are safe to type.
- An entry with every word ranks above one with only some of them (filler words
  like "the" aside); a hit with only some is marked `some words`, so a partial
  match is never read as a full one.
- A hit found by meaning alone is marked `≈` with its similarity on the line
  under it; its passage is the one closest to your words.
- An identifier such as `D41` or `#607` has no word to match by meaning, so it
  is looked up by its characters alone. `--mode lexical` does that for any
  query: exact words only, the way search worked before meaning was added.
  `--mode semantic` is meaning only.
- `--min-similarity` (0 to 1, default 0.30) is how close in meaning a hit must
  be. Lower finds more distant paraphrases, and more noise.
- The model reads English; text in another language is found mostly where the
  query shares its words.
- `--scope docs` or `--scope annotations` searches only one half (default `all`).
  `--source-prefix myrepo/docs/adr/` keeps only the docs whose source starts
  with that text (literal, case-sensitive) and leaves annotations out. A doc
  imported from a git checkout is sourced under the repository's directory name.
- Power users can pass `--raw` for FTS5 operator syntax (words only).
- The answer includes the query that actually ran, so "no hits" is
  distinguishable from "nothing stored about this".
- A doc hit whose origin file has changed since it was imported (or last
  refreshed) carries the word `stale` on its line, in `memory search` and in
  the FROM MEMORY section of `brief`, so you can tell a ruling that is behind
  its file from one that still matches it. `--json` has it as `"stale": true`.
  `memory list` and `memory show` do not check the file.

## tasqx memory show

Read one document whole, by the id a search hit gave you.

```console
tasqx memory show 019f8422-7b3e-7c41-a2d9-6f1b0e5c8a12
```

## tasqx memory update

Correct a document in place, keeping its id.

```console
tasqx memory update 019f8422-7b3e-7c41-a2d9-6f1b0e5c8a12 --body "corrected text"
```

- `--title`, `--body`, `--source`, `--project` and `--standing true|false`
  each replace that field; omit one and it stays as it was.
- Guarded by the same optimistic-concurrency rev `tasqx modify` uses:
  `--expected-rev` fails with `conflict` (exit 5) if the document moved under
  you since you read it.
- This is the correction path, and the reason `rm` is rarely the right verb:
  adding a fixed copy leaves the wrong one searchable, and removing loses the
  id every search hit and annotation pointed at.

## tasqx memory import

Turn a folder of markdown into searchable memory — one document per file, the
title taken from the first `#` heading.

```console
tasqx memory import docs/adr
```

- One transaction: if any file fails, nothing is imported.
- Re-importing the same directory *replaces* those documents instead of
  duplicating them, so it's safe to re-run whenever the sources change.
  Every document a re-import replaced is named under the summary line, with
  the title it had (`replaced_docs` under `--json`). A document whose title
  and text are exactly what is stored is left alone — same revision, no
  event, not counted as replaced — and the summary reports it as `unchanged`
  (`2 replaced, 3 unchanged`; `unchanged` under `--json`).
  Over the JSON API, a batch that names one source twice is refused whole.
- A document whose recorded file still exists and is not the file being
  imported under its source — two clones under the same directory name — is
  never replaced: the whole import is refused with `conflict` (exit 5),
  naming the document and both files. A worktree and its main checkout are
  one repository, not two clones, so importing from either replaces the
  same documents. A recorded file that cannot be checked at all (a
  permission error) refuses the import too, with exit 2, rather than being
  taken for gone.
- A replace bumps the document's revision, so an `update --expected-rev`
  taken before the re-import is refused with `conflict` instead of silently
  overwriting the freshly imported text.
- `--project` scopes every document in the batch, so an agent's own repo docs
  land in that project's memory instead of unscoped. Omitted, a new document
  stays global and an existing one keeps whatever scope it already had (like
  `--standing` on a re-import); naming a project moves an existing document's
  scope there, so re-pointing an import at a different project rescopes it.
- The stored `source` is the git toplevel's directory name followed by the
  file's path inside the repo — `clouter/README.md` — or, outside a git work
  tree, the current directory's name followed by the path under it. A
  worktree uses its main checkout's name, so it replaces the same documents.
  The same folder imported as `docs/`, `./docs/` or its absolute path, from
  any directory, is one document per file, not several, and two repos'
  `README.md` are two documents, not one. Across machines that holds for
  checkouts with the same directory name: independent clones under one name
  share keys and conflict, while differently named checkouts get distinct
  keys. Documents imported
  before this keep their old, unprefixed source; the next import of the same
  file lands beside them. An import that finds a doc already holding an
  older spelling of the same file never removes it, but prints a `note:`
  line naming it so it can be retired by hand — as the same file when that
  doc recorded which file it came from, and only as a possibility when it
  did not. A backslash folds to `/` in that comparison only on
  Windows; on unix `docs/a\b.md` is its own file name, never a spelling of
  `docs/a/b.md`. A symlink pointing at another file in the same import
  collapses onto it too — same `source` once resolved — so only the real file
  becomes a document, and the alias is named in a `note:` line instead of
  refusing the batch.
- `tasqx memory import --refresh` takes no path. It walks the documents
  already imported, compares each against the file it was read from, and
  re-reads the ones whose file has changed — keeping the document's id, its
  project and its standing flag, and bumping its revision. A file that was
  only touched, without its text changing, counts as unchanged: the stored
  size and timestamp are a fast filter, and the bytes are what decides. A
  document whose file can no longer be read is *named and kept*, never
  deleted — the file may be on another machine or a volume that is not
  mounted — and the command still exits 0, so a refresh in a script does not
  fail over a file somebody moved. An MCP session runs this same sweep at
  its first tool or prompt call, when its scope allows writes, so an agent's
  session works on the working tree without a watcher or a daemon job.
- The same sweep re-keys a document imported before the repo name led its
  `source` (`README.md`) to the key the file gets now (`repo/README.md`),
  whether or not the file changed. It does so only when the old source is the
  tail of the new key and no other document holds the new one; a held key is
  named under `rekey_blocked` and the document is left alone.
- Each imported document also records where it came from: `origin_path` (the
  file's absolute path on this machine), `origin_mtime` (its modification
  time in unix seconds) and `origin_size` (its size in bytes), all shown by
  `memory show --json` and carried by `export`. They say what the file looked
  like when it was read, so a later check can tell whether it has changed
  since; identity is still `source`, and `memory add` never sets them.

Put together, this is one model, not three separate features: memory
remembers which file a document came from, and checks that file only when
you ask — a search, a brief, `--refresh`, or an agent session starting — never
by watching the filesystem in the background. Nothing is ever deleted because
a file moved or disappeared; it's named so you can decide what to do about it.

## tasqx memory verify

Check the code that documents talk about, not the file they came from.

```console
tasqx memory verify
tasqx memory verify 019f8422-7b3e-7c41-a2d9-6f1b0e5c8a12
```

A document cites code through its `source` (a `<repo>/<path>` key) and every
backticked `path`, `path:line` or `path::symbol` in its body. Run from inside
a git checkout, `verify` checks those against the checkout's working tree:
each path must exist, and each symbol must appear as a whole word in the file
it names. A path in the body is checked only when its first folder or file
exists at the top of the checkout, so a branch name or a path written
relative to a subfolder is skipped rather than reported missing. Each
document gets one status:

- `ok`: every cited path and symbol is there.
- `missing_path`: a cited file or directory is gone, for example renamed.
- `missing_symbol`: the files are there, but a cited function or type is not.
- `unverifiable`: nothing could be checked. The document cites no code, its
  source or its project names a different repository, it is a global
  document whose source names no repository, or you are not in a git
  checkout. This is never reported as `ok`.

The text output lists the stale documents with the references that are gone,
then a count per status; `--json` lists every document. `--project` checks
one project's documents. The command exits 0 even when documents are stale,
because it is a report. Nothing is indexed: it is a file check and a text
search, run when you ask for it.

A symbol is looked for only in a regular file of at most 4 MB; anything else
counts as present. A search hit and `memory show --json` carry the same check
as `stale_refs`, run in the directory you call them from,
and an agent's session start marks a standing ruling whose cited code is gone.
Run `verify` after a rename or a large refactor, and correct what it names
with [`tasqx memory update`](#tasqx-memory-update).

## tasqx memory rm

Remove one document, permanently, by id.

```console
tasqx memory rm 019f8422-7b3e-7c41-a2d9-6f1b0e5c8a12
```

This is a permanent delete, like `tasqx unannotate` and removing a note, and
it exists on purpose: something stored wrong needs a way to be retracted. It is
outside `undo`.

Reach for it only when the document should not exist at all. To fix what one
*says*, [`tasqx memory update`](#tasqx-memory-update) rewrites it in place and
keeps the id — no permanent loss, and nothing stale left in the index.

## Why this matters for AI agents

An agent connected over [MCP](AI-Agents-and-Automation.md) reaches this same
store — searching works even on a read-only connection. Feed it your ADRs and
runbooks with `memory import`, and past decisions surface while the agent
works. And because annotations are indexed too, an agent that documents its
work as it completes tasks is building the knowledge base as a side effect.
