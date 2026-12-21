//! What is known of each AI client, as data (D331). Every rule names the
//! [`Source`] it was read from and says no more than that source does. What no
//! rule covers is `unknown`, never `accepted`.
//!
//! To update a client, read the source again, change its rules and the
//! `checked` date, and run `tasqx mcp selftest`.

use tasqx_core::mcp::PROTOCOL_VERSION;

/// Where a rule comes from.
#[derive(Debug, PartialEq)]
pub(super) struct Source {
    /// `vendor docs`, `client source`, `vendor staff`, `spec` or `smoke test`.
    pub kind: &'static str,
    /// A URL, or what was run.
    pub at: &'static str,
    /// The version read, where the source has one, and the day it was read.
    pub checked: &'static str,
}

/// What a client does with a keyword it meets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Effect {
    Accepts,
    /// Drops, rewrites or ignores it. The tool still works.
    Changes,
    /// Refuses the tool, or the whole server.
    Rejects,
}

/// Where in a tool's `inputSchema` a rule holds.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Place {
    Anywhere,
    Root,
    /// In a schema with `"type": "object"` and `properties`.
    ObjectWithProperties,
}

pub(super) struct KeywordRule {
    /// Empty: every keyword the rules above did not name.
    pub keywords: &'static [&'static str],
    pub place: Place,
    pub effect: Effect,
    pub note: &'static str,
    pub source: &'static Source,
}

/// What a client does with a tool that breaks the form MCP gives it.
pub(super) struct FormRule {
    pub note: &'static str,
    pub source: &'static Source,
}

/// What a client does with `true` or `false` as a property's schema.
pub(super) struct BooleanRule {
    pub effect: Option<Effect>,
    pub note: &'static str,
    pub source: Option<&'static Source>,
}

/// Whether the server's `instructions` should reach the model. Nothing here is
/// more than an expectation: only the real client can show it.
pub(super) struct Instructions {
    pub expected: bool,
    /// How many characters the client keeps by default.
    pub limit: Option<usize>,
    /// The condition it holds under, or why it is unknown.
    pub note: &'static str,
    pub sources: &'static [&'static Source],
}

/// How the client opens the connection.
pub(super) struct Handshake {
    pub name: &'static str,
    pub asks: &'static str,
    /// The revisions it takes for an answer.
    pub accepts: &'static [&'static str],
    /// Whether it offers `roots`, so the server asks for them (D314).
    pub roots: bool,
    /// `None`: no source shows this client's own, so it is a generic one.
    pub source: Option<&'static Source>,
}

/// The last time the real client called real tasqx tools.
pub(super) struct Smoke {
    pub version: &'static str,
    pub date: &'static str,
    pub what: &'static str,
}

pub(super) struct Client {
    pub id: &'static str,
    pub label: &'static str,
    /// The first rule that names a keyword decides it.
    pub keywords: &'static [KeywordRule],
    pub form: FormRule,
    pub boolean_property: BooleanRule,
    /// Who says root property names must be 1 to 64 of `A-Z a-z 0-9 _ . -`.
    pub property_names: Option<&'static Source>,
    pub instructions: Instructions,
    pub handshake: Handshake,
    pub smoke: Option<Smoke>,
}

pub(crate) const IDS: [&str; 4] = ["claude", "codex", "gemini", "cursor"];

/// The MCP revisions that open with `initialize`, newest first.
const REVISIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

static MCP_SPEC: Source = Source {
    kind: "spec",
    at: "https://modelcontextprotocol.io/specification/2025-11-25/schema#tool",
    checked: "revision 2025-11-25",
};

static CLAUDE_DOCS: Source = Source {
    kind: "vendor docs",
    at: "https://code.claude.com/docs/en/mcp",
    checked: "2026-12-21",
};

static CODEX_SCHEMA: Source = Source {
    kind: "client source",
    at: "https://github.com/openai/codex/blob/rust-v0.179.0/codex-rs/tools/src/json_schema.rs and json_schema/compaction.rs beside it",
    checked: "0.179.0, 2026-12-21",
};

static CODEX_CLIENT: Source = Source {
    kind: "client source",
    at: "https://github.com/openai/codex/blob/rust-v0.179.0/codex-rs/codex-mcp/src/rmcp_client.rs",
    checked: "0.179.0, 2026-12-21",
};

static CODEX_REQUEST: Source = Source {
    kind: "smoke test",
    at: "one request codex-cli sent its model, logged by a local stand-in for the API",
    checked: "0.179.0, 2026-12-21",
};

static GEMINI_FUNCTIONS: Source = Source {
    kind: "vendor docs",
    at: "https://ai.google.dev/gemini-api/docs/function-calling",
    checked: "2026-12-21",
};

static GEMINI_API: Source = Source {
    kind: "vendor docs",
    at: "parametersJsonSchema in https://ai.google.dev/api/generate-content",
    checked: "2026-12-21",
};

static GEMINI_SDK: Source = Source {
    kind: "client source",
    at: "ToolSchema in @modelcontextprotocol/sdk 1.32.2, which gemini-cli 0.74.1 lists tools with",
    checked: "0.74.1, 2026-12-21",
};

static GEMINI_CLIENT: Source = Source {
    kind: "client source",
    at: "https://github.com/google-gemini/gemini-cli/blob/v0.74.1/packages/core/src/tools/mcp-client.ts",
    checked: "0.74.1, 2026-12-21",
};

static GEMINI_TRUST: Source = Source {
    kind: "client source",
    at: "https://github.com/google-gemini/gemini-cli/blob/v0.74.1/packages/core/src/context/memoryContextManager.ts",
    checked: "0.74.1, 2026-12-21",
};

static GEMINI_REQUEST: Source = Source {
    kind: "smoke test",
    at: "one request gemini-cli sent its model, logged by a local stand-in for the API",
    checked: "0.74.1, 2026-12-21",
};

static CURSOR_STAFF: Source = Source {
    kind: "vendor staff",
    at: "https://forum.cursor.com/t/issue-zod-validation-inputschema/167876",
    checked: "2026-12-21",
};

static CURSOR_DOCS: Source = Source {
    kind: "vendor docs",
    at: "https://cursor.com/docs/mcp",
    checked: "2026-12-21",
};

const NOT_MCP: &str = "it is not a valid MCP tool";
const LOSES_SERVER: &str = "the client drops every tool of the server";
const NOT_AN_OBJECT: &str = "it is not an object, so the client drops every tool of the server";

const GENERIC: Handshake = Handshake {
    name: "tasqx-selftest",
    asks: PROTOCOL_VERSION,
    accepts: REVISIONS,
    roots: true,
    source: None,
};

static CLAUDE: Client = Client {
    id: "claude",
    label: "Claude Code",
    keywords: &[
        KeywordRule {
            keywords: &["anyOf", "oneOf", "allOf"],
            place: Place::Root,
            effect: Effect::Changes,
            note: "flattened into one object at the root",
            source: &CLAUDE_DOCS,
        },
        // The docs name two reasons to leave a tool out: a property name, and
        // a schema the 2020-12 meta-schema refuses, checked unless `$schema`
        // names another dialect. They do not promise what the model's API takes.
        KeywordRule {
            keywords: &[],
            place: Place::Anywhere,
            effect: Effect::Accepts,
            note: "not in itself a reason to leave the tool out",
            source: &CLAUDE_DOCS,
        },
    ],
    form: FormRule {
        note: NOT_MCP,
        source: &MCP_SPEC,
    },
    boolean_property: BooleanRule {
        effect: None,
        note: "valid JSON Schema, and its docs do not say whether its MCP library takes it",
        source: None,
    },
    property_names: Some(&CLAUDE_DOCS),
    instructions: Instructions {
        expected: true,
        limit: Some(4_096),
        note: "within the default limit of 4,096 characters (2,048 before version 2.1.296)",
        sources: &[&CLAUDE_DOCS],
    },
    handshake: GENERIC,
    smoke: Some(Smoke {
        version: "2.1 (patch not recorded)",
        date: "2026-12-20",
        what: "claude -p on a scratch store, 9 of 9 steps, on an earlier build of this tool list",
    }),
};

static CODEX: Client = Client {
    id: "codex",
    label: "Codex",
    keywords: &[
        KeywordRule {
            keywords: &[
                "type",
                "type (list)",
                "type (list with null)",
                "description",
                "enum",
                "items",
                "minItems",
                "properties",
                "required",
                "additionalProperties",
                "anyOf",
                "oneOf",
                "allOf",
                "$ref",
            ],
            place: Place::Anywhere,
            effect: Effect::Accepts,
            note: "kept, unless the schema is over 5,000 bytes and Codex cuts it down",
            source: &CODEX_SCHEMA,
        },
        KeywordRule {
            keywords: &["$defs", "definitions"],
            place: Place::Root,
            effect: Effect::Accepts,
            note: "kept where a $ref reaches them, unless the schema is over 5,000 bytes",
            source: &CODEX_SCHEMA,
        },
        KeywordRule {
            keywords: &["const"],
            place: Place::Anywhere,
            effect: Effect::Changes,
            note: "rewritten as a one-value enum",
            source: &CODEX_SCHEMA,
        },
        KeywordRule {
            keywords: &[
                "title",
                "default",
                "format",
                "pattern",
                "minimum",
                "maximum",
                "minLength",
                "maxLength",
                "maxItems",
                "uniqueItems",
            ],
            place: Place::Anywhere,
            effect: Effect::Changes,
            note: "left out of what the model sees",
            source: &CODEX_SCHEMA,
        },
    ],
    form: FormRule {
        note: NOT_MCP,
        source: &MCP_SPEC,
    },
    boolean_property: BooleanRule {
        effect: Some(Effect::Changes),
        note: "read as a string",
        source: Some(&CODEX_SCHEMA),
    },
    property_names: None,
    instructions: Instructions {
        expected: true,
        limit: None,
        note: "as the description of the tool group, in version 0.179.0",
        sources: &[&CODEX_CLIENT, &CODEX_REQUEST],
    },
    handshake: Handshake {
        name: "codex-mcp-client",
        asks: "2025-06-18",
        accepts: REVISIONS,
        roots: false,
        source: Some(&CODEX_CLIENT),
    },
    smoke: Some(Smoke {
        version: "0.179.0",
        date: "2026-12-21",
        what: "codex exec on a scratch store with a scripted local model, 8 of 8 calls",
    }),
};

static GEMINI: Client = Client {
    id: "gemini",
    label: "Gemini CLI",
    keywords: &[
        KeywordRule {
            keywords: &["anyOf", "oneOf"],
            place: Place::ObjectWithProperties,
            effect: Effect::Changes,
            note: "ignored during generation when next to properties",
            source: &GEMINI_FUNCTIONS,
        },
        KeywordRule {
            keywords: &["type (list with null)"],
            place: Place::Anywhere,
            effect: Effect::Changes,
            note: "rewritten as nullable",
            source: &GEMINI_CLIENT,
        },
        KeywordRule {
            keywords: &["type", "properties", "required", "additionalProperties"],
            place: Place::Anywhere,
            effect: Effect::Accepts,
            note: "in the API's own example",
            source: &GEMINI_API,
        },
        KeywordRule {
            keywords: &[
                "description",
                "enum",
                "items",
                "minItems",
                "maxItems",
                "anyOf",
                "$defs",
                "$ref",
            ],
            place: Place::Anywhere,
            effect: Effect::Accepts,
            note: "named for function declarations",
            source: &GEMINI_FUNCTIONS,
        },
    ],
    form: FormRule {
        note: LOSES_SERVER,
        source: &GEMINI_SDK,
    },
    boolean_property: BooleanRule {
        effect: Some(Effect::Rejects),
        note: NOT_AN_OBJECT,
        source: Some(&GEMINI_SDK),
    },
    property_names: None,
    instructions: Instructions {
        expected: true,
        limit: None,
        note: "only in a folder you trusted, in version 0.74.1",
        sources: &[&GEMINI_TRUST, &GEMINI_REQUEST],
    },
    handshake: Handshake {
        name: "gemini-cli-mcp-client",
        asks: "2025-11-25",
        // The SDK's own list, one revision longer than the server's.
        accepts: &[
            "2025-11-25",
            "2025-06-18",
            "2025-03-26",
            "2024-11-05",
            "2024-10-07",
        ],
        roots: true,
        source: Some(&GEMINI_CLIENT),
    },
    smoke: Some(Smoke {
        version: "0.74.1",
        date: "2026-12-21",
        what: "gemini -p on a scratch store with a scripted local model, 8 of 8 calls",
    }),
};

static CURSOR: Client = Client {
    id: "cursor",
    label: "Cursor",
    keywords: &[],
    form: FormRule {
        note: LOSES_SERVER,
        source: &CURSOR_STAFF,
    },
    boolean_property: BooleanRule {
        effect: Some(Effect::Rejects),
        note: NOT_AN_OBJECT,
        source: Some(&CURSOR_STAFF),
    },
    property_names: None,
    instructions: Instructions {
        expected: false,
        limit: None,
        note: "its docs do not say whether they reach the model",
        sources: &[&CURSOR_DOCS],
    },
    handshake: GENERIC,
    smoke: None,
};

pub(super) static CLIENTS: [&Client; 4] = [&CLAUDE, &CODEX, &GEMINI, &CURSOR];

impl Client {
    /// Every source its rules cite, once each.
    pub(super) fn sources(&self) -> Vec<&'static Source> {
        let mut all: Vec<&'static Source> = Vec::new();
        let cited = self
            .keywords
            .iter()
            .map(|r| r.source)
            .chain([self.form.source])
            .chain(self.boolean_property.source)
            .chain(self.property_names)
            .chain(self.instructions.sources.iter().copied())
            .chain(self.handshake.source);
        for s in cited {
            if !all.contains(&s) {
                all.push(s);
            }
        }
        all
    }
}
