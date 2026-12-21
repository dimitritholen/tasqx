//! A user's theme file: parsed, then merged onto its base.

use std::collections::BTreeMap;

use crate::theme::rgb::Rgb;
use crate::theme::roles::Theme;
use crate::theme::style::StyleSpec;

/// A parsed user theme file (before merging onto its base).
#[derive(Clone, Debug, Default)]
pub struct UserTheme {
    pub name: Option<String>,
    pub extends: Option<String>,
    pub palette: BTreeMap<String, Rgb>,
    pub(super) roles: BTreeMap<String, StyleSpec>,
    pub(super) ramp: Option<Vec<String>>,
    /// Values the parser had to throw away, as ready-to-print fragments (no file
    /// path — `load_reporting` prefixes that). Recorded here because this is the
    /// last point that still holds the raw text that failed to parse; by the time
    /// the overlay reaches `merge`, a mistyped `#gggggg` is indistinguishable
    /// from an anchor the user never wrote.
    pub dropped: Vec<String>,
}

/// Parse a user theme TOML string into an overlay (DESIGN.md §8 shape). Dotted
/// role keys (`priority.H`, `urgency.ramp`) arrive nested under `[roles]`; we
/// flatten them back to literal role names.
pub fn parse_user_theme(src: &str) -> Result<UserTheme, String> {
    let doc: toml_edit::DocumentMut = src
        .parse()
        .map_err(|e| format!("invalid theme TOML: {e}"))?;
    let mut ut = UserTheme {
        name: doc.get("name").and_then(|v| v.as_str()).map(str::to_string),
        extends: doc
            .get("extends")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        ..Default::default()
    };

    if let Some(pal) = doc.get("palette").and_then(|v| v.as_table_like()) {
        for (k, v) in sorted(pal) {
            match v.as_str().and_then(Rgb::parse_hex) {
                Some(hex) => {
                    ut.palette.insert(k.to_string(), hex);
                }
                // A `filter_map` here left `#gggggg` as a parse-clean file whose
                // color simply never applies — the quietest failure in the whole
                // theme path, with nothing on stderr to connect the missing color
                // to the typo that caused it.
                None => ut.dropped.push(format!(
                    "palette.{k} = {} is not #rrggbb; ignored",
                    plain(v)
                )),
            }
        }
    }

    if let Some(roles) = doc.get("roles").and_then(|v| v.as_table_like()) {
        flatten_roles("", roles, &mut ut);
    }

    Ok(ut)
}

/// A table's entries in key order — the order the `toml::Table` this was read
/// through before #737 iterated in, so which of two arrays becomes the ramp and
/// the order of the dropped-value notes do not move with the file's layout.
fn sorted(t: &dyn toml_edit::TableLike) -> Vec<(&str, &toml_edit::Item)> {
    let mut entries: Vec<_> = t.iter().collect();
    entries.sort_unstable_by_key(|(k, _)| *k);
    entries
}

/// A value as TOML spells it, without the file's own spacing, comments or
/// quoting: `'lit'` is quoted back as `"lit"`, as the old parser printed it.
pub(super) fn plain(v: &toml_edit::Item) -> String {
    let Some(v) = v.as_value() else {
        return v.to_string().trim().to_string();
    };
    let mut v = match v {
        toml_edit::Value::String(s) => toml_edit::Value::from(s.value().as_str()),
        toml_edit::Value::Integer(n) => toml_edit::Value::from(*n.value()),
        toml_edit::Value::Float(f) => toml_edit::Value::from(*f.value()),
        other => other.clone(),
    };
    v.decor_mut().clear();
    v.to_string()
}

/// Recursively flatten a `[roles]` table into literal `a.b` role names,
/// separating style tables from the `urgency.ramp` array.
fn flatten_roles(prefix: &str, table: &dyn toml_edit::TableLike, ut: &mut UserTheme) {
    for (k, v) in sorted(table) {
        let name = if prefix.is_empty() {
            k.to_string()
        } else {
            format!("{prefix}.{k}")
        };
        if let Some(arr) = v.as_array() {
            let ramp: Vec<String> = arr
                .iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect();
            // Any array role is treated as the (single) urgency ramp.
            ut.ramp = Some(ramp);
        } else if v.is_array_of_tables() {
            // An array of tables holds no strings, so it is an empty ramp.
            ut.ramp = Some(Vec::new());
        } else if let Some(t) = v.as_table_like() {
            if is_style_table(t) {
                ut.roles.insert(name, style_from_table(t));
            } else {
                flatten_roles(&name, t, ut);
            }
        }
    }
}

/// A style table holds only scalar style keys; a namespace table holds sub-tables.
fn is_style_table(t: &dyn toml_edit::TableLike) -> bool {
    t.iter()
        .all(|(_, v)| v.is_str() || v.as_bool().is_some() || v.is_integer())
        && t.iter()
            .any(|(k, _)| matches!(k, "fg" | "bg" | "bold" | "dim" | "underline"))
}

fn style_from_table(t: &dyn toml_edit::TableLike) -> StyleSpec {
    // `None` for an absent key so merge() inherits that attribute from the base
    // role; only keys the user actually wrote override.
    StyleSpec {
        fg: t.get("fg").and_then(|v| v.as_str()).map(str::to_string),
        bg: t.get("bg").and_then(|v| v.as_str()).map(str::to_string),
        bold: t.get("bold").and_then(|v| v.as_bool()),
        dim: t.get("dim").and_then(|v| v.as_bool()),
        underline: t.get("underline").and_then(|v| v.as_bool()),
    }
}

/// Merge a `UserTheme` overlay onto a base theme: only keys present in the
/// overlay override; everything else falls through to `base` (partial override).
pub fn merge(base: &Theme, user: &UserTheme) -> Theme {
    let mut palette = base.palette.clone();
    for (k, v) in &user.palette {
        palette.insert(k.clone(), *v);
    }

    // Resolve an overlay role spec against the *merged* palette.
    let resolve = |fg: Option<&str>| -> Option<Rgb> {
        let s = fg?;
        if let Some(c) = Rgb::parse_hex(s) {
            Some(c)
        } else {
            palette.get(s).copied()
        }
    };

    // Attribute-partial override: start from the base role's resolved style and
    // apply only the attributes the overlay actually specifies. A color-only
    // override (`fg` alone) therefore keeps the base role's bold/dim/underline,
    // which matters most under NO_COLOR where emphasis is the only signal left.
    let mut roles = base.roles.clone();
    let mut derived = base.derived.clone();
    for (k, spec) in &user.roles {
        // A role the base derives from another starts from what it reads
        // now, and from here on is the file's own.
        let mut style = roles.get(k).copied().unwrap_or_else(|| base.role(k));
        derived.remove(k);
        if spec.fg.is_some() {
            style.fg = resolve(spec.fg.as_deref());
        }
        if spec.bg.is_some() {
            style.bg = resolve(spec.bg.as_deref());
        }
        if let Some(b) = spec.bold {
            style.bold = b;
        }
        if let Some(d) = spec.dim {
            style.dim = d;
        }
        if let Some(u) = spec.underline {
            style.underline = u;
        }
        roles.insert(k.clone(), style);
    }

    let ramp = match &user.ramp {
        Some(list) => list.iter().filter_map(|h| Rgb::parse_hex(h)).collect(),
        None => base.ramp.clone(),
    };

    Theme {
        name: user.name.clone().unwrap_or_else(|| base.name.clone()),
        palette,
        roles,
        derived,
        ramp,
    }
    .grounded()
}

#[cfg(test)]
mod tests;
