//! The tables, indices and seed rows `migrate` creates.

pub(super) const SCHEMA: &str = r#"
        CREATE TABLE IF NOT EXISTS meta (
            key   TEXT PRIMARY KEY,
            value INTEGER NOT NULL
        );
        INSERT OR IGNORE INTO meta(key, value) VALUES ('next_short_id', 1);

        -- String-valued settings (e.g. default_project). Separate from `meta`
        -- because that table is integer-only (the short_id counter).
        CREATE TABLE IF NOT EXISTS config (
            key   TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS projects (
            id          TEXT PRIMARY KEY,
            name        TEXT NOT NULL UNIQUE,
            description TEXT,
            archived    INTEGER NOT NULL DEFAULT 0,
            created     TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS tasks (
            id              TEXT PRIMARY KEY,
            short_id        INTEGER NOT NULL UNIQUE,
            title           TEXT NOT NULL,
            status          TEXT NOT NULL,
            priority        TEXT,
            project         TEXT,
            due             TEXT,
            scheduled       TEXT,
            wait            TEXT,
            estimate        TEXT,
            recurrence      TEXT,
            urgency         REAL NOT NULL DEFAULT 0,
            active_since    TEXT,
            tracked_seconds INTEGER NOT NULL DEFAULT 0,
            rev             INTEGER NOT NULL DEFAULT 0,
            created         TEXT NOT NULL,
            modified        TEXT NOT NULL,
            completed       TEXT,
            -- Reminder spec (§9): a signed offset anchored to `due` (`-1h`) or an
            -- absolute RFC3339 instant. See `crate::remind` for the canonical form.
            remind          TEXT,
            -- D139: a size gauge over FRESH tokens (input + output + cache
            -- creation), never cache reads. NULL means no threshold, which is
            -- the default and deliberately not a number: a shipped default
            -- would be a guess about workloads tasqx has no data on, applied
            -- to every task in every store.
            budget_tokens   INTEGER,
            -- D165: the newest live annotation at the instant `task.done`
            -- completed the task — the card's Delivered row. NULL on an open
            -- task, and on one completed before the column existed.
            delivered_annotation_id TEXT,
            -- D166: the net of every `task.adjust_tracked` delta. Already
            -- folded into `tracked_seconds`; kept so a read can say how much
            -- of the total is correction rather than clock.
            tracked_adjustment_seconds INTEGER NOT NULL DEFAULT 0,
            -- D170: the task whose completion spawned this one (a recurrence),
            -- by uuid. NULL on everything else. Not in `TASK_COLS`: only
            -- `task.get`, `task.brief` and the export read it.
            spawned_from    TEXT,
            -- D236: a lease on the task. The holder is D140's actor key and
            -- the expiry a UTC instant; liveness is decided on read against
            -- the clock (D29's rule), so an expired lease needs no sweep.
            -- Not in `TASK_COLS`, like `spawned_from`.
            claimed_by      TEXT,
            claim_expires   TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_tasks_status  ON tasks(status);
        CREATE INDEX IF NOT EXISTS idx_tasks_project ON tasks(project);
        CREATE INDEX IF NOT EXISTS idx_tasks_due     ON tasks(due);

        CREATE TABLE IF NOT EXISTS tags (
            id   TEXT PRIMARY KEY,
            name TEXT NOT NULL UNIQUE
        );

        CREATE TABLE IF NOT EXISTS task_tags (
            task_id TEXT NOT NULL,
            tag_id  TEXT NOT NULL,
            PRIMARY KEY (task_id, tag_id)
        );
        CREATE INDEX IF NOT EXISTS idx_task_tags_tag ON task_tags(tag_id);

        -- The FOREIGN KEYs are load-bearing, not decoration: a dangling edge is
        -- invisible to every reader that joins `tasks` (blocked/depends_on) yet
        -- was still exported, so it could never be seen or removed but did
        -- resurface later. `foreign_keys=ON` (see `configure`) enforces these.
        CREATE TABLE IF NOT EXISTS dependencies (
            task_id       TEXT NOT NULL,
            depends_on_id TEXT NOT NULL,
            PRIMARY KEY (task_id, depends_on_id),
            FOREIGN KEY (task_id)       REFERENCES tasks(id),
            FOREIGN KEY (depends_on_id) REFERENCES tasks(id)
        );
        CREATE INDEX IF NOT EXISTS idx_deps_dependson ON dependencies(depends_on_id);

        -- D160: explicit links between any two nodes of the knowledge graph —
        -- tasks, memory docs, annotations and projects.
        --
        -- The endpoints are polymorphic (`<type>`, `<id>`) and so carry NO
        -- foreign key, unlike `dependencies` just above, where the FKs are what
        -- stops a dangling edge. The price is paid where the rows are written
        -- instead: `link.add` resolves both endpoints inside its own write
        -- transaction, and `memory.remove` — the one hard delete of a node this
        -- engine has — deletes the links naming that doc in the same
        -- transaction. An annotation removal is a tombstone (D113), so the node
        -- still exists and its links are left alone.
        --
        -- `relation` is a string, not a CHECK constraint, although D160 fixes
        -- the registry today: the validation lives in the engine, where a
        -- refusal can list the accepted set, and a sixth relation must not cost
        -- a schema migration on every store.
        --
        -- `metadata` is the caller's own JSON object, stored verbatim and never
        -- interpreted — `checks.evidence`'s rule one table up.
        --
        -- The UNIQUE key carries `relation`, so "A references B" and "A
        -- contradicts B" coexist while a repeat of either is idempotent.
        CREATE TABLE IF NOT EXISTS links (
            id         TEXT PRIMARY KEY,
            from_type  TEXT NOT NULL,
            from_id    TEXT NOT NULL,
            to_type    TEXT NOT NULL,
            to_id      TEXT NOT NULL,
            relation   TEXT NOT NULL,
            metadata   TEXT,
            created    TEXT NOT NULL,
            created_by TEXT NOT NULL DEFAULT 'user',
            UNIQUE (from_type, from_id, to_type, to_id, relation)
        );
        -- `link.list {ref}` and every graph expansion read a node's edges from
        -- both ends, and the UNIQUE index above is from-leading, so it cannot
        -- serve the `to` half.
        CREATE INDEX IF NOT EXISTS idx_links_from ON links(from_type, from_id);
        CREATE INDEX IF NOT EXISTS idx_links_to   ON links(to_type, to_id);

        -- D138: acceptance criteria with a state and a citation.
        --
        -- Its own table rather than a convention inside an annotation body: a
        -- check has a STATE MACHINE, and state in prose is unqueryable,
        -- unfilterable, silently broken by an edit, and impossible to carry
        -- across an export without re-parsing free text. D135 is the recent
        -- lesson on what it costs when an index has to read structure out of a
        -- body.
        --
        -- `evidence` is the caller's proof — a test name, a command's output,
        -- a commit sha — stored verbatim and NEVER interpreted. tasqx executes
        -- nothing: §1 holds the core to local-first and offline, and shelling
        -- out to run a caller-supplied string is a larger breach of that than a
        -- network call, since the string arrives over MCP from a model.
        --
        -- `position` and not `created`: criteria are written as a sequence, and
        -- two added in the same second would otherwise sort arbitrarily.
        CREATE TABLE IF NOT EXISTS checks (
            id       TEXT PRIMARY KEY,
            task_id  TEXT NOT NULL REFERENCES tasks(id),
            body     TEXT NOT NULL,
            state    TEXT NOT NULL,
            evidence TEXT,
            position INTEGER NOT NULL,
            created  TEXT NOT NULL,
            modified TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_checks_task ON checks(task_id, position);

        -- D241: quick-capture notes, neither tasks nor memory docs. Their own
        -- short_id counter (`next_note_short_id`), so a note never spends a
        -- task number (D4). `promoted_to` is `task:<uuid>` or
        -- `memory:<uuid>` once `note.promote` filed it: by uuid, because a
        -- merge can renumber a task and never re-ids one.
        INSERT OR IGNORE INTO meta(key, value) VALUES ('next_note_short_id', 1);
        CREATE TABLE IF NOT EXISTS notes (
            id          TEXT PRIMARY KEY,
            short_id    INTEGER NOT NULL UNIQUE,
            body        TEXT NOT NULL,
            project     TEXT,
            status      TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'archived')),
            promoted_to TEXT,
            created     TEXT NOT NULL,
            modified    TEXT NOT NULL,
            rev         INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_notes_status ON notes(status, created);

        -- D239: the branch, PR and merge commit a task was delivered through,
        -- recorded by `git.event` from what a caller reports (tasqx never asks
        -- GitHub). `kind` is branch|pr|commit, `ref` the branch name, the PR
        -- URL or the sha — a PR's ref IS its link, so there is no url column;
        -- `state` is open|closed|merged and only moves forward.
        CREATE TABLE IF NOT EXISTS task_git_refs (
            id      TEXT PRIMARY KEY,
            task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
            kind    TEXT NOT NULL,
            ref     TEXT NOT NULL,
            state   TEXT NOT NULL,
            created TEXT NOT NULL,
            -- When `state` last changed: between open and closed the later
            -- change wins a merge of two stores (merged always wins).
            modified TEXT NOT NULL,
            -- The fact the last note `git.event` wrote for this ref states
            -- (`held:<why>`, `merged:<note id>`, …), so a retry writes a
            -- missing note and never a duplicate. NULL before any note.
            noted   TEXT,
            UNIQUE (task_id, kind, ref)
        );

        CREATE TABLE IF NOT EXISTS annotations (
            id      TEXT PRIMARY KEY,
            task_id TEXT NOT NULL,
            body    TEXT NOT NULL,
            created TEXT NOT NULL
        );
        -- (task_id, id): every per-task read walks a task's notes in id
        -- order (#30), which a task_id-only index left to a temp sort.
        CREATE INDEX IF NOT EXISTS idx_annotations_task_id ON annotations(task_id, id);

        -- AI token measurements, many per task (DESIGN.md §10).
        -- Four separate counts by design — cache tokens cost a fraction of fresh
        -- ones, so a blended total destroys what a cost report needs. `tool` is
        -- free-form (new agents appear faster than releases); `source` and
        -- `confidence` are the closed vocabularies in `crate::tokens`, enforced
        -- at every write door. `extra` is reserved for per-tool oddities the
        -- later parser phases may need to carry (nothing writes it yet).
        -- `total_tokens` (D167) is a fifth, separate kind: one unsplit count
        -- from a reporter that cannot split it, never folded into the four.
        CREATE TABLE IF NOT EXISTS token_usage (
            id                    TEXT PRIMARY KEY,
            task_id               TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
            tool                  TEXT NOT NULL,
            source                TEXT NOT NULL,
            model                 TEXT,
            input_tokens          INTEGER NOT NULL DEFAULT 0,
            output_tokens         INTEGER NOT NULL DEFAULT 0,
            cache_read_tokens     INTEGER NOT NULL DEFAULT 0,
            cache_creation_tokens INTEGER NOT NULL DEFAULT 0,
            extra                 TEXT,
            confidence            TEXT NOT NULL,
            created               TEXT NOT NULL,
            total_tokens          INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_token_usage_task ON token_usage(task_id);

        -- Raw per-request OTLP samples buffered by the opt-in local receiver
        -- (#18, DESIGN.md §10). Deliberately NOT joined to a
        -- task: these arrive over telemetry *before* any attribution and are
        -- matched to a task later by `session_id` + time window, so there is no
        -- `task_id` and no foreign key. `session_id` is nullable because a tool
        -- may emit a record without one. Bounded retention is enforced by the
        -- writer (`Engine::otlp_ingest`), not the schema.
        CREATE TABLE IF NOT EXISTS otlp_samples (
            id                    TEXT PRIMARY KEY,
            session_id            TEXT,
            tool                  TEXT NOT NULL,
            ts                    TEXT NOT NULL,
            model                 TEXT,
            input_tokens          INTEGER NOT NULL DEFAULT 0,
            output_tokens         INTEGER NOT NULL DEFAULT 0,
            cache_read_tokens     INTEGER NOT NULL DEFAULT 0,
            cache_creation_tokens INTEGER NOT NULL DEFAULT 0,
            created               TEXT NOT NULL
        );
        -- Attribution looks samples up by the completing task's session id.
        CREATE INDEX IF NOT EXISTS idx_otlp_samples_session ON otlp_samples(session_id);

        CREATE TABLE IF NOT EXISTS events (
            id        TEXT PRIMARY KEY,
            entity    TEXT NOT NULL,
            entity_id TEXT NOT NULL,
            op        TEXT NOT NULL,
            payload   TEXT,
            ts        TEXT NOT NULL,
            actor     TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_events_entity ON events(entity, entity_id);
        -- event.list {ref} scopes by entity_id alone; the composite index above
        -- is entity-leading and can't serve it, so index entity_id directly.
        CREATE INDEX IF NOT EXISTS idx_events_entity_id ON events(entity_id);
        -- `events` is append-only and never pruned, so an op-keyed filter over it
        -- is a scan that grows forever — against DESIGN.md "Keeping startup
        -- instant", which asks a query to touch an index, not the whole table.
        -- `reminded_keys` is the one that hurts: every scheduler rebuild runs it,
        -- up to 5x/s while anything is writing, *holding the engine mutex*, so
        -- its cost is every client's cost. Measured at 10^5 events: 4.1ms
        -- -> 0.08ms.
        --
        -- `entity_id` trails `op` rather than this being a bare `events(op)`,
        -- and that second column is not decoration. `already_reminded` filters
        -- `entity_id AND op`, and a single-column op index makes the planner
        -- drop `idx_events_entity_id` for it — swapping a seek over one task's
        -- handful of events for a seek over every `reminded` row ever written,
        -- i.e. paying for the rebuild by slowing the per-task check. With `op`
        -- leading and `entity_id` behind it, the rebuild seeks on the prefix and
        -- the dedupe check seeks on the whole key. `idx_events_entity_id` still
        -- serves `event.list {ref}`, which has no `op` to lead with.
        CREATE INDEX IF NOT EXISTS idx_events_op ON events(op, entity_id);
        "#;
