//! What `unreachable_pub` cannot see (task #90, D283). The lint flags a `pub`
//! item in a `pub(crate)` module, but it accepts any `pub` item in a `pub`
//! module, and a `pub` fn whose signature names a type a client cannot import.
//! These scans read the source through `support/rust_source.rs`, so a comment
//! or a string literal is never mistaken for code.

use tasqx_scratch as _;

// This binary uses `read` and `production_of`, not the fixtures `engine/source_scans.rs` uses.
#[allow(dead_code)]
#[path = "../src/engine_sources.rs"]
mod engine_sources;
#[path = "support/rust_source.rs"]
mod rust_source;

use rust_source::{fn_items, is_test_only, items, names, rust_files, vis_items};
use std::path::Path;

const LIB: &str = include_str!("../src/lib.rs");
const LOG: &str = include_str!("../src/log.rs");

/// `(module, type)` for every type declared in a `pub(crate)` module.
fn crate_private_types() -> Vec<(String, String)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    crate_private_types_in(LIB, |file| module_source(&src, file))
}

/// The text of the module in `file`, relative to `src`, and of every file in
/// the folder of its name: a type may be declared in a submodule and
/// re-exported (task #194). Its test files are left out.
fn module_source(src: &Path, file: &str) -> String {
    let path = src.join(file);
    let folder = path.with_extension("");
    let mut files = vec![path];
    if folder.is_dir() {
        files.extend(rust_files(&folder));
    }
    let is_test = |p: &Path| {
        let below = p.strip_prefix(src).unwrap_or(p);
        below
            .components()
            .any(|c| c.as_os_str() == "tests" || c.as_os_str() == "tests.rs")
    };
    files
        .iter()
        .filter(|p| !is_test(p))
        .map(|p| {
            std::fs::read_to_string(p).unwrap_or_else(|e| panic!("reading {}: {e}", p.display()))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// [`crate_private_types`] for the crate root `lib`, reading each module's
/// file, relative to `src`, through `read`.
/// A module declared with `#[path = "..."]` is read from the file it names,
/// and an inline one from its own braces.
fn crate_private_types_in(lib: &str, read: impl Fn(&str) -> String) -> Vec<(String, String)> {
    let chars: Vec<char> = lib.chars().collect();
    items(lib)
        .into_iter()
        .filter(|m| m.kind == "mod" && m.vis == "pub(crate)")
        .filter(|m| !m.attrs.iter().any(|a| is_test_only(a)))
        .flat_map(|m| {
            // An inline module is read from its braces, a declared one from
            // its file.
            let text = match &m.inner {
                Some(inner) => chars[inner.clone()].iter().collect(),
                None => {
                    let file = m
                        .attrs
                        .iter()
                        .find_map(|a| a.strip_prefix("path=\"")?.strip_suffix('"'))
                        .map_or_else(|| format!("{}.rs", m.name), str::to_string);
                    read(&file)
                }
            };
            vis_items(&text)
                .into_iter()
                .filter(|t| {
                    matches!(
                        t.kind.as_str(),
                        "struct" | "enum" | "type" | "trait" | "union"
                    )
                })
                .map(|t| (m.name.clone(), t.name))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// `file: fn names module::Type` for each `pub fn` in `sources` whose
/// signature names one of `types`.
fn public_fns_naming(sources: &[(String, String)], types: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (file, text) in sources {
        for f in fn_items(text).into_iter().filter(|f| f.vis == "pub") {
            for (module, ty) in types {
                if names(&f.sig, ty) {
                    out.push(format!("{file}: `{}` names {module}::{ty}", f.name));
                }
            }
        }
    }
    out
}

/// A `pub` method on `Engine` is the native-Rust API (D265). One whose
/// signature names a type from a `pub(crate)` module compiles, but a client
/// building with default features cannot spell its argument: `otlp_ingest`
/// took `otlp::OtlpSample` after `otlp` went crate-private.
#[test]
fn no_public_engine_method_names_a_crate_private_type() {
    let types = crate_private_types();
    for (module, ty) in [
        ("otlp", "OtlpSample"),
        ("attribution", "PendingAttribution"),
    ] {
        assert!(
            types.contains(&(module.to_string(), ty.to_string())),
            "the scan must find the types it guards, {module}::{ty} too; it found {types:?}"
        );
    }
    let offenders = public_fns_naming(
        &engine_sources::production_of(engine_sources::read()),
        &types,
    );
    assert!(
        offenders.is_empty(),
        "a public Engine method takes or returns a type from a crate-private \
         module, which no client can name; make the method `pub(crate)` and \
         wrap it in `test_support` if an integration test needs it:\n{}",
        offenders.join("\n")
    );
}

/// `log` is a `pub` module, so `unreachable_pub` accepts every `pub` item in
/// it whether or not another crate calls it. Its public surface is the sink
/// seam D283 names, and the crate root re-exports exactly that.
#[test]
fn the_log_module_exports_only_the_sink_seam() {
    let exported: Vec<String> = vis_items(LOG)
        .into_iter()
        .filter(|i| i.vis == "pub")
        .map(|i| i.name)
        .collect();
    assert_eq!(
        exported,
        ["Logger", "StderrLogger"],
        "`log` exports more than the sink seam; `unreachable_pub` cannot see \
         this inside a `pub` module, so write a helper only core calls \
         `pub(crate)`"
    );
    assert!(
        vis_items(LIB)
            .iter()
            .any(|i| i.vis == "pub" && i.kind == "use" && i.name == "log::{Logger,StderrLogger}"),
        "the crate root must re-export the log seam"
    );
}

// ---- self-tests: the reader is not fooled by comments and strings ----------

const PRIVATE: [(&str, &str); 1] = [("otlp", "OtlpSample")];

fn scan(text: &str) -> Vec<String> {
    let types: Vec<(String, String)> = PRIVATE
        .iter()
        .map(|(m, t)| (m.to_string(), t.to_string()))
        .collect();
    public_fns_naming(&[("x.rs".into(), text.into())], &types)
}

#[test]
fn a_sample_signature_in_a_comment_or_string_is_not_a_method() {
    let text = r####"
impl Engine {
    // pub fn otlp_ingest(&self, samples: &[OtlpSample]) {}
    /* pub fn old(&self, s: OtlpSample) {} */
    pub fn doc(&self) -> &'static str {
        "pub fn fake(s: OtlpSample) {}"
    }
    pub fn raw(&self) -> &'static str {
        r#"
    pub fn fake(s: OtlpSample) {}
"#
    }
}
"####;
    assert_eq!(scan(text), Vec::<String>::new());
}

#[test]
fn a_public_method_after_a_cfg_test_comment_or_declared_async_is_found() {
    let text = r####"
impl Engine {
    // Tests live under #[cfg(test)] below.
    pub fn otlp_ingest(&self, samples: &[OtlpSample]) -> usize { 0 }
    pub async fn otlp_ingest_async(&self, samples: &[OtlpSample]) {}
    pub(crate) fn inner(&self, s: OtlpSample) {}
    #[cfg(test)]
    pub fn only_in_tests(&self, s: OtlpSample) {}
}
"####;
    assert_eq!(
        scan(text),
        [
            "x.rs: `otlp_ingest` names otlp::OtlpSample",
            "x.rs: `otlp_ingest_async` names otlp::OtlpSample",
        ]
    );
}

#[test]
fn a_log_export_mentioned_only_in_comments_still_counts() {
    let text = r#"
// pub fn not_code() {}
pub trait Logger {}
pub struct StderrLogger;
/// Uses `log::line`.
pub fn line() {}
pub(crate) fn hidden() {}
#[cfg(test)]
pub fn test_only() {}
"#;
    let names: Vec<String> = vis_items(text)
        .into_iter()
        .filter(|i| i.vis == "pub")
        .map(|i| i.name)
        .collect();
    assert_eq!(names, ["Logger", "StderrLogger", "line"]);
}

/// Task #95: the shared mutation fixture turns both guards red on its real
/// offenders only. Its `pub(crate) mod checks` lives in `tests.rs` through
/// `#[path]`; its `pub async fn offender` names that module's type; and the
/// signatures in a comment, a raw string and the nested test-only items are
/// not code.
#[test]
fn both_guards_flag_only_the_real_offenders_in_the_shared_fixture() {
    let fixture = rust_source::GUARD_FIXTURE;
    let types = crate_private_types_in(fixture, |file| match file {
        "tests.rs" => "pub struct OtlpSample;\n".to_string(),
        "with space.rs" => "pub struct Spaced;\n".to_string(),
        "sub\\module.rs" => "pub struct Backslashed;\n".to_string(),
        other => panic!("the guard read {other}, not the file #[path] names"),
    });
    let pair = |m: &str, t: &str| (m.to_string(), t.to_string());
    assert_eq!(
        types,
        [
            pair("checks", "OtlpSample"),
            pair("spaced", "Spaced"),
            pair("backslashed", "Backslashed"),
            pair("inline_types", "InlineType")
        ]
    );
    assert_eq!(
        public_fns_naming(&[("x.rs".into(), fixture.into())], &types),
        [
            "x.rs: `offender` names checks::OtlpSample",
            "x.rs: `offender` names inline_types::InlineType",
        ]
    );
    let exported: Vec<String> = vis_items(fixture)
        .into_iter()
        .filter(|i| i.vis == "pub")
        .map(|i| i.name)
        .collect();
    assert_eq!(exported, ["bounded", "exported"]);
}
