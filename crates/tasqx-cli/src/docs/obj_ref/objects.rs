//! What each object page is about: its fields' groups, its example, its text.

use tasqx_core::response_docs::{self as d, FieldDoc};

/// One object page.
pub(in crate::docs) struct Object {
    /// The page id, `obj-<slug>` — frozen like every other page id.
    pub(in crate::docs) id: &'static str,
    /// The sidebar label and the page title.
    pub(in crate::docs) name: &'static str,
    /// What it is and how it lives. Trusted markup, a literal in this file.
    pub(super) lead: &'static str,
    /// The API page's group prefixes whose methods act on this object.
    pub(super) namespaces: &'static [&'static str],
    /// Groups whose presence in a response links a method to this page
    /// without making their fields this object's — a search hit may be a
    /// document, but its row is the search's.
    pub(super) linked: &'static [&'static [FieldDoc]],
    /// `(table caption, row-name prefix, group)`. An empty caption is the
    /// object's own table; a prefix names a nested object's rows
    /// (`urgency_breakdown.priority`).
    pub(super) groups: &'static [(&'static str, &'static str, &'static [FieldDoc])],
    /// `(method, JSON pointer into its example's result, keys kept)`. No keys
    /// keeps the whole object.
    pub(super) example: (&'static str, &'static str, &'static [&'static str]),
}

const ON_A_TASK: &str = "On a task";

/// The objects, in sidebar order.
pub(in crate::docs) const OBJECTS: [Object; 12] = [
    Object {
        id: "obj-task",
        name: "Task",
        lead: "A task is one piece of work: a title, the dates and priority that score its \
               urgency, the time tracked against it, and everything hung off it — notes, \
               acceptance criteria, dependencies and token spend, each documented on its own page. \
               No method deletes a task, and <code>event.revert</code> of its \
               <code>add</code> cancels it (D392): a finished task is <code>done</code>, an abandoned one \
               <code>cancelled</code>, and <code>task.reopen</code> brings either back.",
        namespaces: &["task", "tag", "reminder"],
        linked: &[],
        groups: &[
            ("", "", d::TASK_CORE),
            ("", "", d::TASK_STATUS_FLAG),
            ("", "", d::TASK_LIVE_TIME),
            ("", "", d::TASK_EXPORT_TIME),
            ("", "", d::TASK_BUDGET_GAUGE),
            ("", "", d::TASK_SPAWNED_FROM),
            ("", "", d::TASK_EXPORT_SPAWNED_FROM),
            ("", "", d::TASK_CLAIM),
            ("", "", d::TASK_STALLED),
            ("", "", d::TASK_LIST_CLAIM),
            ("", "", d::TASK_EXPORT_CLAIM),
            ("", "", d::TASK_URGENCY_BREAKDOWN),
            ("", "urgency_breakdown.", d::URGENCY_BREAKDOWN_ROW),
        ],
        example: ("task.get", "", &[]),
    },
    Object {
        id: "obj-project",
        name: "Project",
        lead: "A project is a name tasks and knowledge docs are filed under. One project can be \
               the store's default, where a task added without a project lands. Archiving hides a \
               project and removes nothing.",
        namespaces: &["project"],
        linked: &[],
        groups: &[
            ("", "", d::PROJECT_LIST_ROW),
            ("", "", d::PROJECT_EXPORT_ROW),
        ],
        example: ("project.list", "/projects/0", &[]),
    },
    Object {
        id: "obj-annotation",
        name: "Annotation",
        lead: "An annotation is a note on a task, stored verbatim. <code>annotation.update</code> \
               corrects one in place, keeping its id, timestamp and position (D165), and \
               <code>store.import</code> replaces an imported task's notes with the document's. <code>annotation.remove</code> scrubs a note's text and leaves a \
               tombstone — its id and when it went — under <code>annotations_removed</code>; \
               undoing the <code>annotation.add</code> that wrote a note deletes it outright, \
               with no tombstone.",
        namespaces: &["annotation"],
        linked: &[],
        groups: &[
            ("", "", d::ANNOTATION_ROW),
            ("", "", d::ANNOTATION_CAP),
            ("", "annotations_removed[].", d::TOMBSTONE_ROW),
            (ON_A_TASK, "", d::TASK_ANNOTATIONS),
            (ON_A_TASK, "", d::TASK_EXPORT_ANNOTATIONS),
            (ON_A_TASK, "", d::TASK_ANNOTATIONS_REMOVED),
            (ON_A_TASK, "", d::TASK_CARD_NOTES),
            (ON_A_TASK, "", d::TASK_EXPORT_PIN),
        ],
        example: ("task.get", "/annotations/0", &[]),
    },
    Object {
        id: "obj-check",
        name: "Check",
        lead: "A check is one acceptance criterion on a task (D138): a sentence tasqx stores and \
               does not execute. It starts <code>open</code>, and <code>check.set</code> moves it to \
               <code>passed</code>, <code>failed</code> or back to <code>open</code>, with the \
               evidence that decided it.",
        namespaces: &["check"],
        linked: &[],
        groups: &[("", "", d::TASK_CHECK), (ON_A_TASK, "", d::TASK_CHECKS)],
        example: ("task.get", "/checks/0", &[]),
    },
    Object {
        id: "obj-dependency",
        name: "Dependency",
        lead: "A dependency is an edge between two tasks: this task waits on that one. It has no \
               id of its own: the API reads it off the tasks at both ends — \
               <code>depends_on</code> on the task that waits, <code>blocks</code> on the one it \
               waits on. A \
               task is <code>blocked</code> while it is open and at least one task it waits on is \
               neither <code>done</code> nor <code>cancelled</code>.",
        namespaces: &["dependency"],
        linked: &[],
        groups: &[
            ("", "", d::TASK_DEPENDS_ON),
            ("", "", d::TASK_BLOCKS),
            ("", "", d::TASK_BLOCKED),
            ("", "", d::TASK_UNMET_BLOCKERS),
            ("", "unmet_blockers[].", d::BLOCKER_ROW),
        ],
        example: (
            "task.get",
            "",
            &["depends_on", "blocks", "blocked", "unmet_blockers"],
        ),
    },
    Object {
        id: "obj-memory",
        name: "Memory document",
        lead: "A memory document is a piece of knowledge the store keeps beside the tasks: a \
               title and a body, searchable together with the notes on tasks. It can be scoped to a \
               project and marked standing (D156). Importing a doc with a <code>source</code> \
               already stored replaces that doc in place; removing one is permanent.",
        namespaces: &["memory"],
        linked: &[d::MEMORY_HIT_ROW],
        groups: &[
            ("", "", d::DOC_EXPORT_ROW),
            ("", "", d::MEMORY_GET_REFS),
            ("", "", d::MEMORY_GET_SLICE),
            ("", "", d::MEMORY_LIST_ROW),
        ],
        example: ("memory.get", "", &[]),
    },
    Object {
        id: "obj-note",
        name: "Note",
        lead: "A note is a quick capture — an idea, a URL to read later, a line of brainstorm — \
               kept apart from the work and the knowledge (D241). It is not a task, so it scores \
               no urgency and stays out of <code>@working</code> and reports, and not a memory \
               document, so search never offers it as knowledge. <code>note.promote</code> files \
               one as a task or a memory document and archives it naming what it became. Its \
               short id comes from a counter of its own; removing one is permanent.",
        namespaces: &["note"],
        linked: &[],
        groups: &[("", "", d::NOTE_EXPORT_ROW), ("", "", d::NOTE_HAS_LINKS)],
        example: ("note.get", "", &[]),
    },
    Object {
        id: "obj-link",
        name: "Link",
        lead: "A link is an explicit edge between two nodes of the knowledge graph (D160): a \
               task, a memory document, an annotation or a project at either end, and a relation \
               naming what it asserts. Links are written and removed, never edited, and a repeat \
               of one that already exists answers with the link that is there rather than a \
               second row. Unlike a dependency they may form cycles, and unlike an inferred \
               graph edge they are durable: nothing mints one but a caller who asked for it. \
               Removing a memory document removes its links with it; an annotation tombstone \
               leaves them alone, because the node is still there.",
        namespaces: &["link"],
        linked: &[],
        groups: &[("", "", d::LINK_ROW)],
        // Not `link.list`: its captured example is the empty page (no link
        // touches task 51, D149's reproducibility rule for a freshly minted
        // v7 id keeps a seeded one out of the demo store), so a real row
        // comes from `link.add`'s illustrative example instead, with its
        // extra `created` flag sliced off — `obj-dependency`'s same move,
        // one object down.
        example: (
            "link.add",
            "",
            &["id", "from", "to", "relation", "metadata", "created_at"],
        ),
    },
    Object {
        id: "obj-graph",
        name: "Graph",
        lead: "A graph projection is what <code>graph.query</code> hands back: the nodes around \
               one root and the edges between them, bounded and deterministically ordered so the \
               same call twice is the same picture. A node is a task, a memory document, an \
               annotation or a project, wearing the id a link's endpoints use. An edge is either \
               <em>structural</em> — read out of a table, and naming that table as its \
               <code>source</code> — or <em>inferred</em>, computed for that one call from an \
               FTS search on the root's title or from the tags two tasks share, carrying a \
               <code>confidence</code> and stored nowhere. Nothing here is a row in the store: a \
               projection is a view, and the durable edges it draws are <a \
               href=\"#obj-link\">links</a>.",
        namespaces: &["graph"],
        linked: &[],
        groups: &[("", "", d::GRAPH_NODE), ("Edges", "", d::GRAPH_EDGE)],
        example: ("graph.query", "/nodes/0", &[]),
    },
    Object {
        id: "obj-event",
        name: "Event",
        lead: "An event is one row of the audit log. Writes to tasks — their notes, checks, \
               dependencies and measurements included — to projects and to memory documents \
               append one. Events are not edited, with one exception: \
               <code>annotation.remove</code> redacts the body out of the \
               <code>annotation.add</code> event that wrote the note, so a removed note's text \
               does not survive in the log. <code>event.revert</code> does the \
               same when it undoes a note. For the rest it rewrites nothing: it undoes a step by \
               appending one <code>undo</code> event for each change in it, and refuses by name \
               the ops it cannot reverse.",
        namespaces: &["event"],
        linked: &[],
        groups: &[
            ("", "", d::EVENT_ROW),
            ("", "", d::EVENT_OF_STEP),
            ("", "", d::EVENT_STATUSES),
        ],
        example: ("event.list", "/events/0", &[]),
    },
    Object {
        id: "obj-git-ref",
        name: "Git ref",
        lead: "A git ref is a branch, a PR or a merge commit a task was delivered through \
               (D239). <code>git.event</code> records them from what a caller reports — tasqx \
               never asks GitHub — and a task's refs are read under <code>git_refs</code>.",
        namespaces: &["git"],
        linked: &[],
        groups: &[
            ("", "", d::GIT_REF_ROW),
            (ON_A_TASK, "", d::TASK_GIT_REFS),
            (ON_A_TASK, "", d::TASK_EXPORT_GIT_REFS),
        ],
        example: ("task.get", "/git_refs/1", &[]),
    },
    Object {
        id: "obj-measurement",
        name: "Token measurement",
        lead: "A token measurement is AI token spend banked against a task: four buckets kept \
               apart (D48), the tool and model that spent them, and how checkable the \
               figure is. A task's measurements are read under <code>tokens</code>.",
        namespaces: &["token"],
        linked: &[],
        groups: &[
            ("", "", d::MEASUREMENT_ROW),
            (ON_A_TASK, "", d::TASK_TOKENS),
            (ON_A_TASK, "", d::TASK_EXPORT_TOKENS),
        ],
        example: ("token.add", "/measurement", &[]),
    },
];
