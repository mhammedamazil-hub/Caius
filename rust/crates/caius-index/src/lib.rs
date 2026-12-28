//! Symbol index and repo map built with tree-sitter.
#![forbid(unsafe_code)]

use caius_types::{estimate_tokens, secret::is_secret_path};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tree_sitter::{Language, Node, Parser};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Symbol {
    pub name: String,
    pub kind: &'static str,
    pub line: usize,
    pub signature: String,
}

#[derive(Debug, Clone, Default)]
struct FileEntry {
    hash: Option<blake3::Hash>,
    symbols: Vec<Symbol>,
    imports: Vec<String>,
    /// How often each identifier appears.
    idents: HashMap<String, u32>,
}

#[derive(Default)]
pub struct Index {
    files: HashMap<PathBuf, FileEntry>,
}

const MAX_FILE: u64 = 512 * 1024;
const MAX_FILES: usize = 20_000;

fn language(path: &Path) -> Option<Language> {
    Some(match path.extension()?.to_str()? {
        "rs" => tree_sitter_rust::LANGUAGE.into(),
        "ts" | "mts" | "cts" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        "tsx" => tree_sitter_typescript::LANGUAGE_TSX.into(),
        "js" | "jsx" | "mjs" | "cjs" => tree_sitter_javascript::LANGUAGE.into(),
        "py" => tree_sitter_python::LANGUAGE.into(),
        "go" => tree_sitter_go::LANGUAGE.into(),
        _ => return None,
    })
}

fn kind_of(node: &str) -> Option<&'static str> {
    Some(match node {
        "function_item"
        | "function_signature_item"
        | "function_declaration"
        | "function_definition"
        | "generator_function_declaration" => "function",
        "method_definition" | "method_declaration" => "method",
        "struct_item" => "struct",
        "enum_item" | "enum_declaration" => "enum",
        "trait_item" => "trait",
        "interface_declaration" => "interface",
        "class_declaration" | "class_definition" | "abstract_class_declaration" => "class",
        "type_item" | "type_alias_declaration" | "type_spec" => "type",
        "const_item" | "static_item" => "const",
        "mod_item" => "module",
        "macro_definition" => "macro",
        _ => return None,
    })
}

fn visit(root: Node, src: &str, out: &mut FileEntry) {
    // Explicit stack: deeply nested files must not overflow the thread stack.
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        let text = |n: Node| src.get(n.byte_range()).unwrap_or("");
        let kind = n.kind();
        if matches!(kind, "use_declaration" | "import_statement" | "import_from_statement" | "import_spec") {
            out.imports.push(caius_types::clip(text(n), 200).to_string());
        }
        let arrow = kind == "variable_declarator"
            && n.child_by_field_name("value")
                .is_some_and(|v| matches!(v.kind(), "arrow_function" | "function_expression"));
        if let Some(k) = kind_of(kind).or(arrow.then_some("function"))
            && let Some(name) = n.child_by_field_name("name")
        {
            let end = n.child_by_field_name("body").map_or(n.end_byte(), |b| b.start_byte());
            let sig = src.get(n.start_byte()..end).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
            out.symbols.push(Symbol {
                name: text(name).into(),
                kind: k,
                line: n.start_position().row + 1,
                signature: caius_types::clip(sig.trim_end_matches(['{', '=', ' ']), 160).into(),
            });
        }
        if n.child_count() == 0 && kind.ends_with("identifier") {
            *out.idents.entry(text(n).to_string()).or_default() += 1;
        }
        let mut c = n.walk();
        let kids: Vec<Node> = n.children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
}

impl Index {
    /// Bring the index up to date. Unchanged files (by content hash) are not parsed again (IDX-03).
    /// Returns how many files were parsed.
    pub fn refresh(&mut self, root: &Path) -> usize {
        let mut seen = std::collections::HashSet::new();
        let mut parsed = 0;
        for e in ignore::WalkBuilder::new(root).hidden(true).max_filesize(Some(MAX_FILE)).build().flatten() {
            let p = e.path();
            let Some(lang) = language(p) else { continue };
            if !e.file_type().is_some_and(|t| t.is_file()) || is_secret_path(&p.to_string_lossy()) {
                continue;
            }
            if seen.len() >= MAX_FILES {
                break;
            }
            let Ok(src) = std::fs::read_to_string(p) else { continue };
            let rel = p.strip_prefix(root).unwrap_or(p).to_path_buf();
            seen.insert(rel.clone());
            let hash = blake3::hash(src.as_bytes());
            if self.files.get(&rel).is_some_and(|f| f.hash == Some(hash)) {
                continue;
            }
            let mut parser = Parser::new();
            if parser.set_language(&lang).is_err() {
                continue;
            }
            let Some(tree) = parser.parse(&src, None) else { continue };
            let mut f = FileEntry { hash: Some(hash), ..Default::default() };
            visit(tree.root_node(), &src, &mut f);
            self.files.insert(rel, f);
            parsed += 1;
        }
        self.files.retain(|p, _| seen.contains(p));
        parsed
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    /// Exact matches first, then case-insensitive substring matches.
    pub fn find(&self, name: &str, kind: Option<&str>) -> Vec<(PathBuf, Symbol)> {
        let low = name.to_lowercase();
        let mut hits: Vec<(PathBuf, Symbol)> = self
            .files
            .iter()
            .flat_map(|(p, f)| f.symbols.iter().map(move |s| (p, s)))
            .filter(|(_, s)| s.name.to_lowercase().contains(&low) && kind.is_none_or(|k| k == s.kind))
            .map(|(p, s)| (p.clone(), s.clone()))
            .collect();
        hits.sort_by(|a, b| {
            (a.1.name != name, a.1.name.len(), &a.0, a.1.line).cmp(&(b.1.name != name, b.1.name.len(), &b.0, b.1.line))
        });
        hits
    }

    /// Outline of the most referenced files, within a token budget (IDX-04, IDX-05).
    pub fn map(&self, query: &str, budget: u32) -> String {
        let mut refs: HashMap<&str, u32> = HashMap::new();
        for f in self.files.values() {
            for (k, n) in &f.idents {
                *refs.entry(k).or_default() += n;
            }
        }
        let words: Vec<String> = query
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|w| w.len() > 2)
            .map(str::to_lowercase)
            .collect();
        let relevant = |s: &str| words.iter().any(|w| s.to_lowercase().contains(w));
        let mut ranked: Vec<(f64, &PathBuf, &FileEntry)> = self
            .files
            .iter()
            .filter(|(_, f)| !f.symbols.is_empty())
            .map(|(p, f)| {
                let r: f64 = f
                    .symbols
                    .iter()
                    .map(|s| {
                        f64::from(refs.get(s.name.as_str()).copied().unwrap_or(0)).ln_1p()
                            * if relevant(&s.name) { 5.0 } else { 1.0 }
                    })
                    .sum();
                // Damp by symbol count so huge files do not always win.
                (r / (f.symbols.len() as f64).sqrt() * if relevant(&p.to_string_lossy()) { 3.0 } else { 1.0 }, p, f)
            })
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
        let mut out = String::new();
        for (_, p, f) in ranked {
            let mut syms: Vec<&Symbol> = f.symbols.iter().collect();
            syms.sort_by_key(|s| std::cmp::Reverse(refs.get(s.name.as_str()).copied().unwrap_or(0)));
            syms.truncate(8);
            syms.sort_by_key(|s| s.line);
            let mut part = format!("{}\n", p.display());
            for s in syms {
                part.push_str(&format!("  {}: {}\n", s.line, s.signature));
            }
            if estimate_tokens(&out) + estimate_tokens(&part) > budget {
                break;
            }
            out.push_str(&part);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_five_languages_incrementally() {
        let d = tempfile::tempdir().unwrap();
        let w = |n: &str, s: &str| std::fs::write(d.path().join(n), s).unwrap();
        std::fs::create_dir(d.path().join(".git")).unwrap();
        w(".gitignore", "skip.rs\n");
        w("a.rs", "use std::fs;\npub struct Cat;\nimpl Cat { pub fn meow(&self) -> u8 { 1 } }\n");
        w("b.ts", "export interface Dog { n: number }\nexport const bark = (x: number) => x;\n");
        w("c.js", "function run() {}\nclass Fox { jump() {} }\n");
        w("d.py", "import os\nclass Owl:\n    def hoot(self):\n        pass\n");
        w("e.go", "package main\ntype Bee struct{}\nfunc (b Bee) Buzz() {}\n");
        w("skip.rs", "fn hidden() {}\n");
        let mut i = Index::default();
        assert_eq!(i.refresh(d.path()), 5);
        for (n, k) in [
            ("Cat", "struct"),
            ("meow", "function"),
            ("Dog", "interface"),
            ("bark", "function"),
            ("run", "function"),
            ("jump", "method"),
            ("Owl", "class"),
            ("hoot", "function"),
            ("Bee", "type"),
            ("Buzz", "method"),
        ] {
            let f = i.find(n, None);
            assert_eq!(f.first().map(|x| x.1.kind), Some(k), "{n}");
        }
        assert!(i.find("hidden", None).is_empty());
        assert_eq!(i.find("meow", None)[0].1.line, 3);
        assert_eq!(i.refresh(d.path()), 0, "unchanged files are not parsed again");
        w("a.rs", "fn other() {}\n");
        assert_eq!(i.refresh(d.path()), 1);
        assert!(i.find("Cat", None).is_empty());
        let m = i.map("bark", 40);
        assert!(m.contains("b.ts") && estimate_tokens(&m) <= 40, "{m}");
    }
}

/// Measurement for docs/HANDOFF.md: `cargo test --release -p caius-index -- --ignored --nocapture`
#[cfg(test)]
mod perf {
    use super::*;

    #[test]
    #[ignore = "measurement, not a check"]
    fn index_10k_files() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..10_000 {
            let body: String =
                (0..15).map(|j| format!("pub fn f{i}_{j}(x: u32) -> u32 {{\n    helper(x) + {j}\n}}\n")).collect();
            std::fs::write(d.path().join(format!("m{i}.rs")), body).unwrap();
        }
        let mut ix = Index::default();
        let t = std::time::Instant::now();
        let n = ix.refresh(d.path());
        println!("cold index of {n} files: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        ix.refresh(d.path());
        println!("refresh without changes: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let m = ix.map("helper", 1500);
        println!("map of {} bytes: {:?}", m.len(), t.elapsed());
    }
}
