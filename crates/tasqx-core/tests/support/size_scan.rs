//! Measures every fn in a Rust source text for `size_limits.rs` (D333): code
//! lines, parameters and deepest nesting. `syn` parses the file, so every
//! `cfg` branch and all test code is measured on every platform. What stands
//! inside a macro, called or defined, is tokens to the parser and is not.

use proc_macro2::{Span, TokenStream, TokenTree};
use std::collections::HashMap;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

/// One fn, or one closure.
pub struct Item {
    /// Its path in the file: `tests::name`, `impl<T> From<T> for B<T>::from`,
    /// `outer::{closure}`. The second of a name ends in ` #2`.
    pub name: String,
    /// Lines of the body that carry a token, the lines of its braces left out.
    /// 0 for a closure in a fn, whose lines are the fn's.
    pub lines: usize,
    /// Parameters without `self`. 0 in a trait impl: the trait decided them.
    pub args: usize,
    /// The most blocks open at once inside the body. 0 for a closure in a fn.
    pub nesting: usize,
}

pub fn measure(text: &str) -> syn::Result<Vec<Item>> {
    let tokens: TokenStream = text.parse()?;
    let mut scan = Scan {
        text,
        code: vec![false; text.lines().count() + 2],
        path: Vec::new(),
        current: None,
        depth: 0,
        in_trait_impl: false,
        items: Vec::new(),
    };
    mark(text, tokens.clone(), &mut scan.code);
    scan.visit_file(&syn::parse2(tokens)?);
    let mut seen = HashMap::new();
    for item in &mut scan.items {
        let count = seen.entry(item.name.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            item.name.push_str(&format!(" #{count}"));
        }
    }
    Ok(scan.items)
}

/// Sets `code` for every 1-based line of `text` that carries a token. A doc
/// comment arrives as a `#[doc = ".."]` whose tokens all point at the comment.
fn mark(text: &str, stream: TokenStream, code: &mut [bool]) {
    for tree in stream {
        let source = &text[tree.span().byte_range()];
        if source.starts_with("//") || source.starts_with("/*") {
            continue;
        }
        if let TokenTree::Group(group) = tree {
            mark_span(group.span_open(), code);
            mark_span(group.span_close(), code);
            mark(text, group.stream(), code);
        } else {
            mark_span(tree.span(), code);
        }
    }
}

fn mark_span(span: Span, code: &mut [bool]) {
    code[span.start().line..=span.end().line].fill(true);
}

/// `header` on one line, as rustfmt writes it when it fits.
fn unwrapped(header: &str) -> String {
    let words: Vec<&str> = header.split_whitespace().collect();
    [("< ", "<"), ("( ", "("), (", >", ">"), (", )", ")")]
        .iter()
        .fold(words.join(" "), |line, (from, to)| line.replace(from, to))
}

struct Scan<'a> {
    text: &'a str,
    code: Vec<bool>,
    path: Vec<String>,
    /// The item being read, as an index into `items`.
    current: Option<usize>,
    /// Blocks open inside it.
    depth: usize,
    in_trait_impl: bool,
    items: Vec<Item>,
}

impl Scan<'_> {
    /// Runs `read` with `name` on the path.
    fn scoped(&mut self, name: String, read: impl FnOnce(&mut Self)) {
        self.path.push(name);
        read(self);
        self.path.pop();
    }

    fn add(&mut self, lines: usize, args: usize) {
        self.items.push(Item {
            name: self.path.join("::"),
            lines,
            args,
            nesting: 0,
        });
    }

    /// Adds an item and runs `read` over its body, whose blocks count for it.
    fn body(&mut self, lines: usize, args: usize, read: impl FnOnce(&mut Self)) {
        self.add(lines, args);
        let outer = (self.current, self.depth);
        (self.current, self.depth) = (Some(self.items.len() - 1), 0);
        read(self);
        (self.current, self.depth) = outer;
    }

    fn function(&mut self, sig: &syn::Signature, args: usize, body: Option<&syn::Block>) {
        let lines = body.map_or(0, |b| self.lines_in(b));
        self.scoped(sig.ident.to_string(), |scan| {
            scan.body(lines, args, |scan| {
                if let Some(block) = body {
                    visit::visit_block(scan, block);
                }
            });
        });
    }

    /// The code lines between the braces of `block`.
    fn lines_in(&self, block: &syn::Block) -> usize {
        let braces = block.brace_token.span;
        self.count(braces.open().start().line + 1, braces.close().end().line)
    }

    /// The code lines from line `from` up to line `to`.
    fn count(&self, from: usize, to: usize) -> usize {
        let lines = self.code.get(from..to).unwrap_or_default();
        lines.iter().filter(|c| **c).count()
    }
}

/// The parameters of `sig` besides `self`.
fn args(sig: &syn::Signature) -> usize {
    let typed = |arg: &&syn::FnArg| matches!(arg, syn::FnArg::Typed(_));
    sig.inputs.iter().filter(typed).count()
}

impl<'ast> Visit<'ast> for Scan<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        self.scoped(item.ident.to_string(), |s| visit::visit_item_mod(s, item));
    }

    fn visit_item_trait(&mut self, item: &'ast syn::ItemTrait) {
        self.scoped(item.ident.to_string(), |s| visit::visit_item_trait(s, item));
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        let from = item.impl_token.span.byte_range().start;
        let to = item.brace_token.span.open().byte_range().start;
        let header = unwrapped(&self.text[from..to]);
        let outer = std::mem::replace(&mut self.in_trait_impl, item.trait_.is_some());
        self.scoped(header, |s| visit::visit_item_impl(s, item));
        self.in_trait_impl = outer;
    }

    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        self.scoped(item.ident.to_string(), |s| visit::visit_item_const(s, item));
    }

    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        self.scoped(item.ident.to_string(), |s| {
            visit::visit_item_static(s, item);
        });
    }

    fn visit_impl_item_const(&mut self, item: &'ast syn::ImplItemConst) {
        self.scoped(item.ident.to_string(), |s| {
            visit::visit_impl_item_const(s, item);
        });
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.function(&item.sig, args(&item.sig), Some(&item.block));
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        let args = if self.in_trait_impl {
            0
        } else {
            args(&item.sig)
        };
        self.function(&item.sig, args, Some(&item.block));
    }

    fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
        self.function(&item.sig, args(&item.sig), item.default.as_ref());
    }

    fn visit_expr_closure(&mut self, closure: &'ast syn::ExprClosure) {
        let args = closure.inputs.len();
        if self.current.is_some() {
            self.scoped("{closure}".into(), |scan| scan.add(0, args));
            return visit::visit_expr_closure(self, closure);
        }
        let block = match &*closure.body {
            syn::Expr::Block(body) => Some(&body.block),
            syn::Expr::Unsafe(body) => Some(&body.block),
            _ => None,
        };
        self.scoped("{closure}".into(), |scan| match (block, &*closure.body) {
            (Some(block), _) => {
                let lines = scan.lines_in(block);
                scan.body(lines, args, |s| visit::visit_block(s, block));
            }
            (None, body) => {
                let span = body.span();
                let lines = scan.count(span.start().line, span.end().line + 1);
                scan.body(lines, args, |s| s.visit_expr(body));
            }
        });
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        self.depth += 1;
        if let Some(item) = self.current {
            let deepest = &mut self.items[item].nesting;
            *deepest = self.depth.max(*deepest);
        }
        visit::visit_block(self, block);
        self.depth -= 1;
    }
}
