//! The arguments that are the server's own: those it pins and refuses from a
//! caller, and those it reads and does not forward.

/// Method params a tool PINS rather than exposes: the server fills each one in
/// and refuses it from the caller, with the reason it is not the caller's to set.
///
/// `every_tool_advertises_exactly_the_params_its_method_accepts` subtracts
/// these, so the omission is a recorded decision rather than a hidden param.
pub(super) const PINNED_ARGS: &[(&str, &str, &str)] = &[
    (
        "tasqx_brief_task",
        "rulings",
        "this session already received its standing rulings in `initialize`, and a host that \
         drops them reads them from the `session` prompt; the section on `task.brief` is for a caller that starts an agent, `tasqx work`.",
    ),
    (
        "tasqx_brief_task",
        "workdir",
        "it only names the project for `rulings`, which this tool does not take.",
    ),
    (
        "tasqx_search_memory",
        "workdir",
        "`stale_refs` is checked in the session's own checkout, the directory this server \
         was launched in; a caller-named one would point the check at any tree.",
    ),
    (
        "tasqx_get_memory",
        "workdir",
        "`stale_refs` is checked in the session's own checkout, the directory this server \
         was launched in; a caller-named one would point the check at any tree.",
    ),
    (
        "tasqx_add_tokens",
        "source",
        "an agent reporting its own spend is a self-report by definition; `otel` and \
         `log-parse` name tasqx mechanisms the agent is not.",
    ),
    (
        "tasqx_add_tokens",
        "confidence",
        "a grade the reporter sets for itself grades nothing: an agent's count is \
         `medium`, exactly what `tasqx_complete_task` records.",
    ),
    (
        "tasqx_start_timer",
        "holder",
        "over MCP the claim holder and the clock's actor are one value, `actor`; \
         `holder` exists for the CLI, whose `--holder` must leave the clock anonymous.",
    ),
    (
        "tasqx_start_timer",
        "force_claim",
        "it takes a task from whoever is working on it, which a person decides: the desktop app \
         asks first. An agent that finds a stranded claim ends it with `tasqx_release_task`.",
    ),
];

/// Tool arguments this server READS AND DOES NOT FORWARD, each with the reason
/// it belongs to the transport rather than to the method.
///
/// §7's 1:1 mapping — the arguments object *is* the method's params — is what
/// makes every tool answerable from `dispatch::PARAMS`, and D64 leaned on it
/// when it declined to add a second identifying field to `tasqx_remove_memory`.
/// This narrows it rather than abandoning it: an entry here names a property of
/// the RESPONSE ENVELOPE, which is the transport's own subject and nothing the
/// engine could answer, and `check_params` would refuse it as an unknown key if
/// it were forwarded. Everything else still passes straight through.
///
/// The table exists so the narrowing cannot spread by accident. A guard asserts
/// it against the schemas in both directions, so an argument added to a schema
/// and not forwarded either lands here with an argument or reddens the build —
/// the `UNEXPOSED_METHODS` move, applied to the other end of the same seam.
pub(super) const TRANSPORT_ONLY_ARGS: &[(&str, &str, &str)] = &[
    (
        "tasqx_get_task",
        "include_json",
        "whether the response carries the machine-readable block beside the rendered view.      The two blocks are the same result twice (D49), so on a task whose bulk is annotation      prose the second is that prose again — 54% of a 6.4 KB response for ONE annotation,      66% for a task read with `annotations_limit: 0`. Since D151 the default is FALSE:      the reader of a tool result is the model, which reads the view, and the duplicate is      opt-in for the script that parses it. `task.get` has no opinion on how many blocks      its answer is wrapped in.",
    ),
    (
        "tasqx_next",
        "include_json",
        "whether the response carries the machine-readable block beside the rendered view (D213). \
         Same argument and default as the brief's (D151): the reader is the model and the \
         model reads the view, so the JSON is what a script asks for. `task.next` has no opinion \
         on how its answer is wrapped.",
    ),
    (
        "tasqx_brief_task",
        "include_json",
        "whether the response carries the machine-readable block beside the rendered view.      Same argument, same reason and same default as `tasqx_get_task`'s — false since D151,      because the caller reading this is the model and the model reads the view. The two      blocks are one result twice, and a brief's second block is the larger of the pair      because it carries the neighbourhood and the memory snippets as well. `task.brief`      has no opinion on how many blocks its answer is wrapped in.",
    ),
    (
        "tasqx_get_task",
        "view",
        "which of the two human renderings the rendered block is spelled in (D146).      A card is a DOCUMENT — fixed 72-column geometry, no escape codes — because it is      pasted in front of a person deciding on the task (D164), into a chat reply or a pull request, where a markdown      table reflows into the prose around it. Both views render the SAME `task.get`      result: nothing here reaches the store, and `check_params` would refuse the key.",
    ),
    (
        "tasqx_brief_task",
        "view",
        "which of the two human renderings the task half of the brief is spelled in.      Same argument and same default as `tasqx_get_task`'s (D146), and only the task half      moves: what the prerequisites decided and what the store remembers follow the card      as the markdown they already were, because the choice is about the TASK and not      about its neighbourhood. `task.brief` has no opinion on how its answer is spelled.",
    ),
    (
        "tasqx_complete_task",
        "view",
        "whether the response leads with the D146 box card of the task AS COMPLETED (D153).      The closing card a person reads after a completion used to cost a second      `tasqx_get_task` per task — 26 get_task calls against 14 completions over 36 hours      of transcripts — because `task.done`'s frozen result carries no task to render. So      the transport reads the task back itself and spells it ahead of the JSON — asked for      when a person decides on the task, not on a routine completion (D164). `task.done`      has no opinion on how its answer is wrapped.",
    ),
    (
        "tasqx_search_memory",
        "include_rank",
        "whether each hit carries the `rank` the engine ranked it by and the fused `score` it      negates (D154, D196). Default FALSE: `hits` arrives already sorted best-first, so the      numbers answer a question the order has already answered — and they are twenty-odd      characters each on every hit of every search. The JSON API still freezes it      (D56) and `tasqx api memory.search` still returns it; this is one transport      declining to spend bytes on it. `memory.search` has no opinion on which of the keys      it returns a client chooses to forward.",
    ),
    (
        "tasqx_brief_task",
        "include_rank",
        "whether the brief's memory hits carry the fused `rank` and `score`. Same argument, same reason      and same default as `tasqx_search_memory`'s — the brief runs that same search under      a query it derived, so its hits are the same rows and were sorted the same way. It      is read before the budget runs, so the JSON block `include_json: true` buys is the      stripped one and not a second, wider copy. `task.brief` has no opinion on which of      the keys it returns a client chooses to forward.",
    ),
    (
        "tasqx_list_memory",
        "include_preview",
        "whether a listed doc carries the engine's whole row — `project`, `created`, `_rev`,      the 160-character `body_preview` and `body_truncated` — or the four fields a browse      page is read for: `id`, `title`, `source`, `modified` (D154). Default FALSE, because      the preview is what made one `tasqx_list_memory {}` 42.7 KB for 51 docs, and a      browse page is how you FIND a doc: `get_memory` on the id is how you read one.      `memory.list` has no opinion on which of its keys one transport forwards.",
    ),
    (
        "tasqx_annotate_task",
        "include_body",
        "whether the response echoes the annotation body back beside its id and timestamp.      D72/D75 keep the echo ON by default — it is the caller's only evidence that a body      promised to be stored verbatim really was — so this is opt-OUT, not a reversal: a      caller who already holds every byte it sent (the common case for a long note) can      decline paying to receive them again, and one that wants the verbatim proof still      gets it by doing nothing. `annotation.add` has no opinion on how its own result is      echoed back over one particular transport.",
    ),
    (
        "tasqx_start_timer",
        "include_memory",
        "whether the response carries the same memory half `task.brief` computes for this task, reused through `task_start_memory` so the two tools agree, at a smaller three-hit page than the brief's five (D186). Default TRUE: transcript evidence is that starting a task and reading its brief are two separate calls an agent often skips the second of, so the rulings that govern the task have to reach it from the call it does make. `false` answers exactly `task.start`'s own frozen result, byte for byte, for a caller that already briefed the task and would otherwise pay for the same memory search twice.",
    ),
    (
        "tasqx_update_memory",
        "replace_body",
        "the caller's word that a body shorter than the stored doc is meant to replace all of it (D305). This transport cuts doc bodies (the default cap, the budget, an explicit slice), so any shorter body is refused without it: a slice written back would drop the rest of the doc, and only the caller knows whether it read the whole. `memory.update` stores what it is sent and has no notion of a cut read.",
    ),
    (
        "tasqx_update_annotation",
        "replace_body",
        "the caller's word that a body which is the start of the stored annotation is meant to replace all of it (D332). A read here cuts a body to a prefix, at a cap the caller chooses, so such a body is refused without it. `annotation.update` stores what it is sent and has no notion of a cut read.",
    ),
    (
        "tasqx_update_note",
        "replace_body",
        "the caller's word that a body which is the start of the stored note is meant to replace all of it (D332). A read here cuts a body to a prefix, at a cap the caller chooses, so such a body is refused without it. `note.update` stores what it is sent and has no notion of a cut read.",
    ),
    (
        "tasqx_complete_task",
        "include_retro",
        "whether the response carries the `retro` block: the retrospective questions, routing and retraction step (D222). Default TRUE: the procedure has to reach every MCP client from the call it makes anyway, with no hook or skill installed. `false` answers `task.done`'s own frozen result, for a batch of completions that already ran one retro. `task.done` has no opinion on what its transport appends.",
    ),
];
