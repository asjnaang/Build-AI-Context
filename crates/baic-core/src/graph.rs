//! The code graph (`--graph`): a catalog of symbols per file, ranked by PageRank over local imports, and
//! the import list. Python files are read like the stdlib `ast` top level (via tree-sitter-python); other
//! languages use the same regex engines as the Python CLI without its optional tree-sitter extra.

use crate::cancel::Cancel;
use crate::pyjson;
use crate::scan::SourceFile;
use crate::sizecap::{self, JsonSection, Section};
use crate::text;
use crate::ui_ids::{self, FileIds, Place, UiIds};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

pub const GRAPHABLE_EXTENSIONS: &[&str] = &[
    ".py", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".java", ".kt", ".kts", ".swift", ".dart",
];
const JS_SUFFIXES: &[&str] = &[".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs"];
const JS_INDEX_NAMES: &[&str] = &[
    "index.ts",
    "index.tsx",
    "index.js",
    "index.jsx",
    "index.mjs",
    "index.cjs",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub kind: String,
    pub name: String,
    pub line: Option<usize>,
}

fn sym(kind: &str, name: impl Into<String>, line: usize) -> Symbol {
    Symbol {
        kind: kind.to_string(),
        name: name.into(),
        line: Some(line),
    }
}

#[derive(Debug, Clone, Default)]
pub struct FileFacts {
    pub path: String,
    pub symbols: Vec<Symbol>,
    pub imports: Vec<String>,
    pub engine: &'static str,
    pub error: bool,
}

pub fn is_graphable(rel_path: &str) -> bool {
    let suffix = crate::paths::suffix(crate::paths::name(rel_path)).to_lowercase();
    GRAPHABLE_EXTENSIONS.contains(&suffix.as_str())
}

/// The text Python builds for a file: decoded lines joined with `\n`.
pub(crate) fn source_text(file: &SourceFile) -> String {
    match &file.bytes {
        Some(bytes) => text::splitlines(&text::decode(bytes)).join("\n"),
        None => String::new(),
    }
}

fn keep_func_name(name: &str) -> bool {
    static DUNDER: OnceLock<Regex> = OnceLock::new();
    name == "__init__"
        || !DUNDER
            .get_or_init(|| Regex::new(r"^__\w+__$").unwrap())
            .is_match(name)
}

fn unique(values: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    values
        .into_iter()
        .filter(|v| !v.is_empty() && seen.insert(v.clone()))
        .collect()
}

fn dedupe_symbols(symbols: Vec<Symbol>) -> Vec<Symbol> {
    let mut seen = HashSet::new();
    symbols
        .into_iter()
        .filter(|s| seen.insert((s.kind.clone(), s.name.clone())))
        .collect()
}

/// `extract_file`.
pub fn extract_file(file: &SourceFile) -> FileFacts {
    extract_text(file, &source_text(file))
}

fn extract_text(file: &SourceFile, text: &str) -> FileFacts {
    let path = file.rel_path.clone();
    let suffix = crate::paths::suffix(crate::paths::name(&path)).to_lowercase();
    if suffix == ".py" {
        return extract_python(path, text);
    }
    extract_heuristic(path, &suffix, text)
}

// ---------------------------------------------------------------------------------------------------
// Python: the module's top level, as `ast.parse(text).body` gives it.

fn node_text<'a>(node: tree_sitter::Node, src: &'a [u8]) -> &'a str {
    std::str::from_utf8(&src[node.byte_range()]).unwrap_or_default()
}

/// A dotted name as `ast` normalizes it (`a . b` is `a.b`).
fn dotted(node: tree_sitter::Node, src: &[u8]) -> String {
    let mut cursor = node.walk();
    let parts: Vec<&str> = node
        .named_children(&mut cursor)
        .filter(|c| c.kind() == "identifier")
        .map(|c| node_text(c, src))
        .collect();
    if parts.is_empty() {
        node_text(node, src).to_string()
    } else {
        parts.join(".")
    }
}

fn line_of(node: tree_sitter::Node) -> usize {
    node.start_position().row + 1
}

/// Unwrap `decorated_definition` to the class or function it decorates.
fn definition(node: tree_sitter::Node) -> tree_sitter::Node {
    if node.kind() == "decorated_definition" {
        if let Some(inner) = node.child_by_field_name("definition") {
            return inner;
        }
    }
    node
}

fn extract_python(path: String, text: &str) -> FileFacts {
    let error = || FileFacts {
        path: path.clone(),
        engine: "error",
        error: true,
        ..Default::default()
    };
    // CPython refuses a byte-order mark or a NUL inside a source string.
    if text.starts_with('\u{feff}') || text.contains('\0') {
        return error();
    }
    let mut parser = tree_sitter::Parser::new();
    if parser
        .set_language(&tree_sitter_python::LANGUAGE.into())
        .is_err()
    {
        return error();
    }
    let src = text.as_bytes();
    let Some(tree) = parser.parse(src, None) else {
        return error();
    };
    let root = tree.root_node();
    if root.has_error() {
        return error();
    }
    let mut symbols = Vec::new();
    let mut imports = Vec::new();
    let mut cursor = root.walk();
    for top in root.named_children(&mut cursor) {
        let node = definition(top);
        match node.kind() {
            "class_definition" => {
                let Some(name) = node.child_by_field_name("name") else {
                    continue;
                };
                let class_name = node_text(name, src).to_string();
                symbols.push(sym("class", class_name.clone(), line_of(node)));
                if let Some(body) = node.child_by_field_name("body") {
                    let mut inner = body.walk();
                    for child in body.named_children(&mut inner) {
                        let def = definition(child);
                        if def.kind() != "function_definition" {
                            continue;
                        }
                        if let Some(fname) = def.child_by_field_name("name") {
                            let fname = node_text(fname, src);
                            if keep_func_name(fname) {
                                symbols.push(sym(
                                    "method",
                                    format!("{class_name}.{fname}"),
                                    line_of(def),
                                ));
                            }
                        }
                    }
                }
            }
            "function_definition" => {
                if let Some(fname) = node.child_by_field_name("name") {
                    let fname = node_text(fname, src);
                    if keep_func_name(fname) {
                        symbols.push(sym("fn", fname, line_of(node)));
                    }
                }
            }
            "import_statement" => {
                let mut c = node.walk();
                for name in node.children_by_field_name("name", &mut c) {
                    let target = if name.kind() == "aliased_import" {
                        name.child_by_field_name("name").map(|n| dotted(n, src))
                    } else {
                        Some(dotted(name, src))
                    };
                    if let Some(target) = target {
                        if !target.is_empty() && target != "__future__" {
                            imports.push(target);
                        }
                    }
                }
            }
            "import_from_statement" => {
                let Some(module) = node.child_by_field_name("module_name") else {
                    continue;
                };
                if module.kind() == "relative_import" {
                    let mut c = module.walk();
                    let mut dots = String::new();
                    let mut name = String::new();
                    for part in module.named_children(&mut c) {
                        match part.kind() {
                            "import_prefix" => dots = node_text(part, src).replace(' ', ""),
                            "dotted_name" => name = dotted(part, src),
                            _ => {}
                        }
                    }
                    imports.push(format!("{dots}{name}"));
                } else {
                    let name = dotted(module, src);
                    if name != "__future__" {
                        imports.push(name);
                    }
                }
            }
            _ => {}
        }
    }
    FileFacts {
        path,
        symbols,
        imports: unique(imports),
        engine: "ast",
        error: false,
    }
}

// ---------------------------------------------------------------------------------------------------
// Regex engines for the other languages.

pub(crate) fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("graph patterns compile")
}

macro_rules! cached {
    ($pattern:expr) => {{
        static CELL: OnceLock<Regex> = OnceLock::new();
        CELL.get_or_init(|| re($pattern))
    }};
}

/// Line numbers of byte positions. Counting from the start for every symbol took a minute on a 2 MB bundle.
pub(crate) struct Lines {
    newlines: Vec<usize>,
    len: usize,
}

impl Lines {
    pub(crate) fn of(text: &str) -> Self {
        Lines {
            newlines: text.match_indices('\n').map(|(at, _)| at).collect(),
            len: text.len(),
        }
    }

    pub(crate) fn at(&self, index: usize) -> usize {
        self.newlines.partition_point(|&newline| newline < index) + 1
    }

    /// Whether a position lies on a line only a minifier writes.
    pub(crate) fn is_long(&self, index: usize) -> bool {
        let line = self.at(index);
        self.start(line + 1).min(self.len) - self.start(line) > 5000
    }

    /// Where a line starts, counted from 1.
    pub(crate) fn start(&self, line: usize) -> usize {
        match line {
            0 | 1 => 0,
            _ => self
                .newlines
                .get(line - 2)
                .map_or(usize::MAX, |&newline| newline + 1),
        }
    }
}

fn py_strip(line: &str) -> &str {
    line.trim_matches(text::is_py_space)
}

fn extract_heuristic(path: String, suffix: &str, text: &str) -> FileFacts {
    let mut symbols = Vec::new();
    let mut imports = Vec::new();
    match suffix {
        ".js" | ".jsx" | ".mjs" | ".cjs" | ".ts" | ".tsx" => {
            for m in cached!(
                r#"(?:import|export)\s+(?:type\s+)?(?:[^'"\n]+?\s+from\s+)?['"]([^'"]+)['"]"#
            )
            .captures_iter(text)
            {
                imports.push(m[1].to_string());
            }
            for m in cached!(r#"require\s*\(\s*['"]([^'"]+)['"]\s*\)"#).captures_iter(text) {
                imports.push(m[1].to_string());
            }
            let lines = Lines::of(text);
            let mut add = |pattern: &Regex, kind: &str| {
                for m in pattern.captures_iter(text) {
                    symbols.push(sym(kind, &m[1], lines.at(m.get(0).unwrap().start())));
                }
            };
            add(
                cached!(
                    r"(?m)^[ \t]*(?:export\s+)?(?:default\s+)?(?:async\s+)?function\s+((?:[^\W\d]|\$)[\w$]*)"
                ),
                "fn",
            );
            add(
                cached!(r"(?m)^[ \t]*(?:export\s+)?(?:default\s+)?class\s+((?:[^\W\d]|\$)[\w$]*)"),
                "class",
            );
            add(
                cached!(
                    r"(?m)^[ \t]*(?:export\s+)?(?:const|let|var)\s+((?:[^\W\d]|\$)[\w$]*)\s*=\s*(?:async\s*)?(?:\([^)]*\)|(?:[^\W\d]|\$)[\w$]*)\s*=>"
                ),
                "fn",
            );
            add(
                cached!(r"(?m)^[ \t]*(?:export\s+)?interface\s+((?:[^\W\d]|\$)[\w$]*)"),
                "interface",
            );
            add(
                cached!(r"(?m)^[ \t]*(?:export\s+)?type\s+((?:[^\W\d]|\$)[\w$]*)\s*="),
                "type",
            );
            let functions: HashSet<(String, Option<usize>)> = symbols
                .iter()
                .filter(|s| s.kind == "fn")
                .map(|s| (s.name.clone(), s.line))
                .collect();
            let constant = cached!(
                r"(?m)^[ \t]*export[ \t]+(?:declare[ \t]+)?const[ \t]+((?:[^\W\d]|\$)[\w$]*)\s*[:=]"
            );
            // What follows the name when the value is a function: a type, then `function` or parameters and an arrow.
            let function_value = cached!(
                r"\A(?::[^=\n]*(?:=>[^=\n]*){0,20})?=\s*(?:async\b\s*)?(?:function\b|(?:<[^=()]*>\s*)?(?:\([^()]*(?:\([^()]*\)[^()]*){0,20}\)(?:\s*:[^=\n]*)?|(?:[^\W\d]|\$)[\w$]*)\s*=>)"
            );
            for m in constant.captures_iter(text) {
                let whole = m.get(0).unwrap();
                let line = lines.at(whole.start());
                if !functions.contains(&(m[1].to_string(), Some(line))) {
                    // The match ends with the `:` or `=` that the value pattern starts with.
                    let is_function = function_value.is_match(&text[whole.end() - 1..]);
                    let kind = if is_function { "fn" } else { "const" };
                    symbols.push(sym(kind, &m[1], line));
                }
            }
        }
        ".kt" | ".kts" => {
            imports.extend(import_lines(text, cached!(r"(?m)^import\s+([^\s;]+)")));
            symbols.extend(kotlin_symbols(text));
        }
        ".swift" => {
            imports.extend(import_lines(
                text,
                cached!(r"(?m)^import\s+([^\W\d][\w.]*)"),
            ));
            symbols.extend(swift_symbols(text));
        }
        ".java" => {
            imports.extend(import_lines(
                text,
                cached!(r"(?m)^import\s+(?:static\s+)?([^\s;]+)"),
            ));
            symbols.extend(java_symbols(text));
        }
        ".dart" => {
            imports.extend(import_lines(
                text,
                cached!(r#"(?m)^import\s+['"]([^'"]+)['"]"#),
            ));
            symbols.extend(dart_symbols(text));
        }
        _ => {}
    }
    FileFacts {
        path,
        symbols: dedupe_symbols(symbols),
        imports: unique(imports),
        engine: "heuristic",
        error: false,
    }
}

fn import_lines(text: &str, pattern: &Regex) -> Vec<String> {
    pattern
        .captures_iter(text)
        .map(|m| m[1].trim_end_matches(';').to_string())
        .collect()
}

fn kotlin_symbols(text: &str) -> Vec<Symbol> {
    let class_re = cached!(
        r"^(?:@[\w.:]+(?:\([^()]*\))?\s+)*(?:(?:public|private|internal|protected|open|data|sealed|abstract|final|inner|value|inline|annotation|companion|expect|actual|external|fun)\s+)*(class|object|interface|enum\s+class)\s+([^\W\d][\w]*)"
    );
    // Type parameters and the receiver of an extension stand before the name.
    let fn_re = cached!(
        r"^(?:@[\w.:]+(?:\([^()]*\))?\s+)*(?:(?:public|private|internal|protected|override|suspend|open|abstract|final|inline|infix|operator|tailrec|external|expect|actual)\s+)*fun\s+(?:[^()]*[.\s>])?([^\W\d][\w]*)\s*\("
    );
    let mut symbols = Vec::new();
    let mut owners = KotlinOwners::default();
    for (index, raw) in text::splitlines(text).into_iter().enumerate() {
        let lineno = index + 1;
        let line = py_strip(raw);
        owners.start_line(line);
        if let Some(m) = class_re.captures(line) {
            let kind = if m[1].contains("enum") { "enum" } else { &m[1] };
            symbols.push(sym(kind, &m[2], lineno));
            owners.declare(&m[2]);
        } else if let Some(m) = fn_re.captures(line) {
            match owners.open.last() {
                Some((class, _)) => {
                    symbols.push(sym("method", format!("{class}.{}", &m[1]), lineno))
                }
                None => symbols.push(sym("fn", &m[1], lineno)),
            }
        }
        owners.end_line(line);
    }
    symbols
}

/// The types whose bodies a line lies in. A type without a body, such as an annotation class, owns nothing.
#[derive(Default)]
struct KotlinOwners {
    open: Vec<(String, i64)>,
    depth: i64,
    /// Declared, and its body not open yet.
    header: Option<String>,
    parens: i64,
    goes_on: bool,
}

impl KotlinOwners {
    fn start_line(&mut self, line: &str) {
        let header_line = self.parens > 0
            || self.goes_on
            || ["{", ":", "(", "where "]
                .iter()
                .any(|s| line.starts_with(s));
        if !line.is_empty() && !header_line {
            self.header = None;
        }
    }

    fn declare(&mut self, name: &str) {
        self.header = Some(name.to_string());
        self.parens = 0;
    }

    fn end_line(&mut self, line: &str) {
        for c in line.chars() {
            match c {
                '(' => self.parens += 1,
                ')' => self.parens -= 1,
                '{' => {
                    if self.parens <= 0 {
                        self.open
                            .extend(self.header.take().map(|name| (name, self.depth)));
                    }
                    self.depth += 1;
                }
                '}' => {
                    self.depth -= 1;
                    if self.open.last().is_some_and(|(_, at)| *at >= self.depth) {
                        self.open.pop();
                    }
                }
                _ => {}
            }
        }
        if self.header.is_none() {
            self.parens = 0;
        }
        self.goes_on = line.ends_with([',', ':']);
    }
}

fn swift_symbols(text: &str) -> Vec<Symbol> {
    let type_re = cached!(
        r"^(?:(?:public|private|internal|open|final|fileprivate)\s+)*(class|struct|enum|protocol|actor)\s+([^\W\d][\w]*)"
    );
    let fn_re = cached!(
        r"^(?:(?:public|private|internal|open|override|static|mutating)\s+)*func\s+([^\W\d][\w]*)\s*\("
    );
    let mut symbols = Vec::new();
    let mut current: Option<(String, String)> = None;
    let mut type_depth: Option<i64> = None;
    let mut depth: i64 = 0;
    for (index, raw) in text::splitlines(text).into_iter().enumerate() {
        let lineno = index + 1;
        let line = py_strip(raw);
        let closing = line.matches('}').count() as i64;
        if current.is_some() && type_depth.is_some_and(|d| depth - closing < d) {
            current = None;
            type_depth = None;
        }
        if let Some(m) = type_re.captures(line) {
            current = Some((m[1].to_string(), m[2].to_string()));
            type_depth = Some(depth);
            symbols.push(sym(&m[1], &m[2], lineno));
        } else if let Some(m) = fn_re.captures(line) {
            match &current {
                Some((kind, name)) if kind != "protocol" => {
                    symbols.push(sym("method", format!("{name}.{}", &m[1]), lineno))
                }
                _ => symbols.push(sym("fn", &m[1], lineno)),
            }
        }
        depth += line.matches('{').count() as i64 - closing;
    }
    symbols
}

fn java_symbols(text: &str) -> Vec<Symbol> {
    let type_re = cached!(
        r"^(?:(?:public|private|protected|abstract|final|static)\s+)*(class|interface|enum)\s+([^\W\d][\w]*)"
    );
    let method_re = cached!(
        r"^(?:(?:public|private|protected|static|final|synchronized|abstract)\s+)+(?:[\w.<>,\[\]?]+\s+)+([^\W\d][\w]*)\s*\("
    );
    let mut symbols = Vec::new();
    let mut current: Option<String> = None;
    for (index, raw) in text::splitlines(text).into_iter().enumerate() {
        let lineno = index + 1;
        let line = py_strip(raw);
        if let Some(m) = type_re.captures(line) {
            current = Some(m[2].to_string());
            symbols.push(sym(&m[1], &m[2], lineno));
            continue;
        }
        if let (Some(m), Some(class)) = (method_re.captures(line), &current) {
            let name = &m[1];
            if name != class && !["if", "for", "while", "switch"].contains(&name) {
                symbols.push(sym("method", format!("{class}.{name}"), lineno));
            }
        }
    }
    symbols
}

fn dart_symbols(text: &str) -> Vec<Symbol> {
    let lines = Lines::of(text);
    let mut symbols: Vec<Symbol> = Vec::new();
    for m in cached!(r"(?m)^[ \t]*(?:class|mixin)\s+([^\W\d][\w]*)").captures_iter(text) {
        symbols.push(sym("class", &m[1], lines.at(m.get(0).unwrap().start())));
    }
    for m in cached!(
        r"(?m)^[ \t]*(?:[^\W\d][\w<>,\s?]*\s+)?([^\W\d][\w]*)\s*\([^;]*\)\s*(?:async\s*)?\{"
    )
    .captures_iter(text)
    {
        let name = &m[1];
        if ["if", "for", "while", "switch", "catch"].contains(&name) {
            continue;
        }
        if symbols.iter().any(|s| s.name == name && s.kind == "class") {
            continue;
        }
        symbols.push(sym("fn", name, lines.at(m.get(0).unwrap().start())));
    }
    symbols
}

// ---------------------------------------------------------------------------------------------------
// Import resolution, PageRank and layout.

fn normalize_rel(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

fn suffix_lower(path: &str) -> String {
    crate::paths::suffix(crate::paths::name(path)).to_lowercase()
}

fn suffixes_for(from_path: &str) -> Vec<&'static str> {
    let preferred: &[&str] = match suffix_lower(from_path).as_str() {
        ".py" => &[".py"],
        ".js" | ".jsx" | ".mjs" | ".cjs" | ".ts" | ".tsx" => JS_SUFFIXES,
        ".kt" | ".kts" => &[".kt", ".kts", ".java"],
        ".java" => &[".java", ".kt", ".kts"],
        ".swift" => &[".swift"],
        ".dart" => &[".dart"],
        _ => &[],
    };
    let fallback = [".py"]
        .iter()
        .chain(JS_SUFFIXES)
        .chain(&[".kt", ".kts", ".swift", ".java", ".dart"]);
    let mut ordered = Vec::new();
    for s in preferred.iter().chain(fallback) {
        if !ordered.contains(s) {
            ordered.push(*s);
        }
    }
    ordered
}

/// `PurePosixPath(path).parent` as text (`""` for the top level).
fn parent(path: &str) -> String {
    match path.rfind('/') {
        Some(i) => path[..i].to_string(),
        None => String::new(),
    }
}

fn join(base: &str, rest: &str) -> String {
    if base.is_empty() || base == "." {
        rest.to_string()
    } else {
        format!("{base}/{rest}")
    }
}

fn match_existing(candidate: &str, paths: &HashSet<String>, from_path: &str) -> Option<String> {
    let normalized = normalize_rel(candidate);
    if paths.contains(&normalized) {
        return Some(normalized);
    }
    for suffix in suffixes_for(from_path) {
        let with = normalize_rel(&format!("{normalized}{suffix}"));
        if paths.contains(&with) {
            return Some(with);
        }
    }
    let from_suffix = suffix_lower(from_path);
    if from_suffix == ".py" || from_path.is_empty() {
        let init = normalize_rel(&format!("{normalized}/__init__.py"));
        if paths.contains(&init) {
            return Some(init);
        }
    }
    if JS_SUFFIXES.contains(&from_suffix.as_str()) || from_path.is_empty() {
        for index in JS_INDEX_NAMES {
            let indexed = normalize_rel(&format!("{normalized}/{index}"));
            if paths.contains(&indexed) {
                return Some(indexed);
            }
        }
    }
    None
}

fn resolve_import(
    from_path: &str,
    spec: &str,
    paths: &HashSet<String>,
    stems: &HashMap<String, Vec<String>>,
) -> Option<String> {
    if spec.is_empty() || spec == "__future__" {
        return None;
    }
    let origin = parent(from_path);
    if spec.starts_with('.') {
        if spec.starts_with("./") || spec.starts_with("../") {
            return match_existing(&join(&origin, spec), paths, from_path);
        }
        let dots = spec.len() - spec.trim_start_matches('.').len();
        let remainder = &spec[dots..];
        let mut dest = origin;
        for _ in 0..dots.saturating_sub(1) {
            dest = parent(&dest);
        }
        if !remainder.is_empty() {
            dest = join(&dest, &remainder.replace('.', "/"));
        }
        return match_existing(&dest, paths, from_path);
    }
    let pathish_suffixes = [".dart", ".kt", ".swift", ".java"];
    if spec.contains('/')
        || JS_SUFFIXES
            .iter()
            .chain(&pathish_suffixes)
            .any(|s| spec.ends_with(s))
    {
        if spec.starts_with("package:") {
            return None;
        }
        let candidate = if spec.starts_with('/') {
            spec.trim_start_matches('/').to_string()
        } else {
            join(&origin, spec)
        };
        return match_existing(&candidate, paths, from_path);
    }
    let cleaned = spec.trim_end_matches(['.', '*']);
    if let Some(found) = match_existing(&cleaned.replace('.', "/"), paths, from_path) {
        return Some(found);
    }
    let name = spec.rsplit('.').next().unwrap_or(spec);
    match stems.get(name) {
        Some(matches) if matches.len() == 1 => Some(matches[0].clone()),
        _ => None,
    }
}

/// `_collect_imports`: each import as (file, target, whether the target is a project file).
fn collect_imports(facts: &[FileFacts], files: &[SourceFile]) -> Vec<(String, String, bool)> {
    let paths: HashSet<String> = files.iter().map(|f| f.rel_path.clone()).collect();
    let mut stems: HashMap<String, Vec<String>> = HashMap::new();
    for path in &paths {
        stems
            .entry(crate::paths::stem(crate::paths::name(path)).to_string())
            .or_default()
            .push(path.clone());
    }
    let mut sorted: Vec<&FileFacts> = facts.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));
    let mut rows: Vec<(String, String, bool)> = Vec::new();
    for item in sorted {
        for raw in &item.imports {
            match resolve_import(&item.path, raw, &paths, &stems) {
                Some(found) => rows.push((item.path.clone(), found, true)),
                None => rows.push((item.path.clone(), raw.clone(), false)),
            }
        }
    }
    rows
}

/// The paths of the project files that `files` import.
pub fn imported_files(files: &[SourceFile], all_files: &[SourceFile]) -> HashSet<String> {
    let graphable = files.iter().filter(|f| is_graphable(&f.rel_path));
    let facts: Vec<FileFacts> = graphable.map(extract_file).collect();
    collect_imports(&facts, all_files)
        .into_iter()
        .filter(|(_, _, resolved)| *resolved)
        .map(|(_, target, _)| target)
        .collect()
}

/// CPython 3.12+ `sum()` of floats (Neumaier compensated summation).
fn py_sum(values: impl Iterator<Item = f64>) -> f64 {
    let mut total = 0.0f64;
    let mut compensation = 0.0f64;
    for x in values {
        let t = total + x;
        if total.abs() >= x.abs() {
            compensation += (total - t) + x;
        } else {
            compensation += (x - t) + total;
        }
        total = t;
    }
    if compensation != 0.0 && compensation.is_finite() {
        total += compensation;
    }
    total
}

fn pagerank(nodes: &[String], edges: &[(String, String)]) -> HashMap<String, f64> {
    const DAMPING: f64 = 0.85;
    let mut unique: Vec<&str> = Vec::new();
    let mut seen = HashSet::new();
    for node in nodes {
        if seen.insert(node.as_str()) {
            unique.push(node);
        }
    }
    if unique.is_empty() {
        return HashMap::new();
    }
    let n = unique.len() as f64;
    let mut incoming: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut outdeg: HashMap<&str, usize> = HashMap::new();
    for (src, dst) in edges {
        if seen.contains(src.as_str()) && seen.contains(dst.as_str()) && src != dst {
            incoming.entry(dst).or_default().push(src);
            *outdeg.entry(src).or_default() += 1;
        }
    }
    let mut rank: HashMap<&str, f64> = unique.iter().map(|&node| (node, 1.0 / n)).collect();
    for _ in 0..20 {
        let dangling = py_sum(
            unique
                .iter()
                .filter(|node| outdeg.get(*node).copied().unwrap_or(0) == 0)
                .map(|node| rank[node]),
        );
        let mut next = HashMap::new();
        for &node in &unique {
            let inbound = py_sum(
                incoming
                    .get(node)
                    .into_iter()
                    .flatten()
                    .map(|src| rank[src] / outdeg[src] as f64),
            );
            next.insert(
                node,
                (1.0 - DAMPING) / n + DAMPING * (inbound + dangling / n),
            );
        }
        rank = next;
    }
    rank.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

fn language_label(file: &SourceFile) -> String {
    match suffix_lower(&file.rel_path).as_str() {
        ".py" => "python",
        ".ts" | ".tsx" => "typescript",
        ".js" | ".jsx" | ".mjs" | ".cjs" => "javascript",
        ".kt" | ".kts" => "kotlin",
        ".java" => "java",
        ".swift" => "swift",
        ".dart" => "dart",
        _ => return file.category.clone(),
    }
    .to_string()
}

pub(crate) struct GraphData {
    root_name: String,
    file_count: usize,
    parsed: usize,
    skipped: usize,
    engines: String,
    languages: BTreeMap<String, usize>,
    pub(crate) catalog: Vec<FileFacts>,
    pub(crate) ranks: HashMap<String, f64>,
    imports: Vec<(String, String)>,
    ids: UiIds,
}

/// Once canceled, the files left are not read and the result is incomplete: the caller checks.
pub(crate) fn graph_data(
    files: &[SourceFile],
    root: &Path,
    with_ids: bool,
    cancel: &Cancel,
) -> GraphData {
    use rayon::prelude::*;
    let graphable: Vec<&SourceFile> = files.iter().filter(|f| is_graphable(&f.rel_path)).collect();
    // Symbols and identifiers in one pass, so that a file is decoded once.
    let read: Vec<(Option<FileFacts>, Option<FileIds>)> = files
        .par_iter()
        .map(|file| {
            let graphable = is_graphable(&file.rel_path);
            let can_hold = with_ids && ui_ids::can_hold(&file.rel_path);
            if !graphable && !can_hold || cancel.is_canceled() {
                return (None, None);
            }
            let text = source_text(file);
            let facts = graphable.then(|| extract_text(file, &text));
            let symbols = facts.as_ref().map_or(&[][..], |f| f.symbols.as_slice());
            let ids = can_hold.then(|| ui_ids::of_file(file, &text, symbols));
            (facts, ids.flatten())
        })
        .collect();
    let mut facts = Vec::with_capacity(graphable.len());
    let mut found = Vec::new();
    for (file, (file_facts, ids)) in files.iter().zip(read) {
        facts.extend(file_facts);
        found.extend(ids.map(|ids| (file, ids)));
    }
    let ids = ui_ids::collect(files, &found);
    let mut languages: BTreeMap<String, usize> = BTreeMap::new();
    for file in &graphable {
        *languages.entry(language_label(file)).or_default() += 1;
    }
    let parsed = facts.iter().filter(|f| !f.error).count();
    let used: HashSet<&str> = facts
        .iter()
        .filter(|f| !f.error)
        .map(|f| f.engine)
        .collect();
    let engines: Vec<&str> = ["ast", "tree-sitter", "heuristic"]
        .into_iter()
        .filter(|e| used.contains(e))
        .collect();
    let rows = collect_imports(&facts, files);
    let nodes: Vec<String> = facts.iter().map(|f| f.path.clone()).collect();
    let edges: Vec<(String, String)> = rows
        .iter()
        .filter(|(_, _, resolved)| *resolved)
        .map(|(s, d, _)| (s.clone(), d.clone()))
        .collect();
    let ranks = pagerank(&nodes, &edges);
    let mut catalog: Vec<FileFacts> = facts
        .into_iter()
        .filter(|f| !f.symbols.is_empty())
        .collect();
    catalog.sort_by(|a, b| {
        let ra = ranks.get(&a.path).copied().unwrap_or(0.0);
        let rb = ranks.get(&b.path).copied().unwrap_or(0.0);
        rb.partial_cmp(&ra)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.path.cmp(&b.path))
    });
    GraphData {
        root_name: root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        file_count: files.len(),
        parsed,
        skipped: files.len() - graphable.len(),
        engines: if engines.is_empty() {
            "none".to_string()
        } else {
            engines.join(", ")
        },
        languages,
        catalog,
        ranks,
        imports: rows.into_iter().map(|(s, d, _)| (s, d)).collect(),
        ids,
    }
}

fn symbol_line(symbol: &Symbol) -> String {
    match symbol.line {
        Some(line) if line > 0 => format!("{}: {} @{line},", symbol.kind, symbol.name),
        _ => format!("{}: {},", symbol.kind, symbol.name),
    }
}

/// `  declared: android res/layout/login.xml @42 in LoginFragment, Button = Tags.LOGIN,`
fn place_line(place: &Place) -> String {
    let mut line = format!(
        "  {}: {} {} @{}",
        place.role.name(),
        place.platform,
        place.path,
        place.line
    );
    let around: Vec<&str> = [&place.owner, &place.element]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();
    if !around.is_empty() {
        line += &format!(" in {}", around.join(" > "));
    }
    if let Some(source) = &place.source {
        line += &format!(" = {source}");
    }
    line + ","
}

fn place_json(place: &Place) -> Value {
    let mut entry = Map::new();
    entry.insert("role".into(), json!(place.role.name()));
    entry.insert("platform".into(), json!(place.platform));
    entry.insert("path".into(), json!(place.path));
    entry.insert("line".into(), json!(place.line));
    for (key, value) in [
        ("owner", &place.owner),
        ("element", &place.element),
        ("source", &place.source),
    ] {
        if let Some(value) = value {
            entry.insert(key.into(), json!(value));
        }
    }
    Value::Object(entry)
}

fn txt_layout(data: &GraphData) -> (Vec<String>, Vec<Section>) {
    let languages = if data.languages.is_empty() {
        "-".to_string()
    } else {
        data.languages
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let header = vec![
        format!("root: {}", data.root_name),
        format!("file_count: {}", data.file_count),
        format!("parsed: {}", data.parsed),
        format!("skipped: {}", data.skipped),
        format!("engine: {}", data.engines),
        format!("languages: {languages}"),
    ];
    let catalog = data
        .catalog
        .iter()
        .map(|item| {
            let mut lines = vec![
                format!("{}:", item.path),
                format!(
                    "  rank: {:.4},",
                    data.ranks.get(&item.path).copied().unwrap_or(0.0)
                ),
            ];
            lines.extend(item.symbols.iter().map(|s| format!("  {}", symbol_line(s))));
            lines.join("\n")
        })
        .collect();
    let imports = data
        .imports
        .iter()
        .map(|(s, d)| format!("{s} --> {d},"))
        .collect();
    let mut sections = vec![
        ("catalog:".to_string(), catalog),
        ("imports:".to_string(), imports),
    ];
    if !data.ids.is_empty() {
        let block = |id: &str, places: &[Place]| {
            let mut lines = vec![format!("{id}:")];
            lines.extend(places.iter().map(place_line));
            lines.join("\n")
        };
        let mut ids: Vec<String> = data.ids.ids.iter().map(|(id, p)| block(id, p)).collect();
        if !data.ids.unresolved.is_empty() {
            ids.push(block("(set at run time)", &data.ids.unresolved));
        }
        sections.push(("ids:".to_string(), ids));
    }
    (header, sections)
}

fn json_sections(data: &GraphData) -> (Map<String, Value>, Vec<JsonSection>) {
    let mut header = Map::new();
    header.insert("root".into(), json!(data.root_name));
    header.insert("file_count".into(), json!(data.file_count));
    header.insert("parsed".into(), json!(data.parsed));
    header.insert("skipped".into(), json!(data.skipped));
    header.insert("engine".into(), json!(data.engines));
    let languages: Map<String, Value> = data
        .languages
        .iter()
        .map(|(k, v)| (k.clone(), json!(v)))
        .collect();
    header.insert("languages".into(), Value::Object(languages));
    let catalog = data
        .catalog
        .iter()
        .map(|item| {
            let symbols: Vec<Value> = item
                .symbols
                .iter()
                .map(|s| {
                    let mut entry = Map::new();
                    entry.insert("kind".into(), json!(s.kind));
                    entry.insert("name".into(), json!(s.name));
                    if let Some(line) = s.line.filter(|&l| l > 0) {
                        entry.insert("line".into(), json!(line));
                    }
                    Value::Object(entry)
                })
                .collect();
            let rank = pyjson::round(data.ranks.get(&item.path).copied().unwrap_or(0.0), 6);
            let mut entry = Map::new();
            entry.insert("path".into(), json!(item.path));
            entry.insert(
                "rank".into(),
                Value::Number(serde_json::Number::from_f64(rank).unwrap_or(0.into())),
            );
            entry.insert("symbols".into(), Value::Array(symbols));
            Value::Object(entry)
        })
        .collect();
    let imports = data
        .imports
        .iter()
        .map(|(s, d)| json!({"from": s, "to": d}))
        .collect();
    let mut sections = vec![
        ("catalog".to_string(), catalog),
        ("imports".to_string(), imports),
    ];
    if !data.ids.is_empty() {
        let entry = |id: Value, places: &[Place]| {
            let places: Vec<Value> = places.iter().map(place_json).collect();
            json!({"id": id, "places": places})
        };
        let mut ids: Vec<Value> = (data.ids.ids.iter())
            .map(|(id, places)| entry(json!(id), places))
            .collect();
        if !data.ids.unresolved.is_empty() {
            ids.push(entry(Value::Null, &data.ids.unresolved));
        }
        sections.push(("ids".to_string(), ids));
    }
    (header, sections)
}

/// `generate_graph_parts`: the graph as one string, or parts that each fit the size cap.
pub fn generate_parts(
    files: &[SourceFile],
    root: &Path,
    json_format: bool,
    with_ids: bool,
    max_bytes: usize,
) -> Vec<String> {
    let data = graph_data(files, root, with_ids, &Cancel::default());
    if json_format {
        let (header, sections) = json_sections(&data);
        return sizecap::split_json(&header, &sections, Some(max_bytes), None);
    }
    let (header, sections) = txt_layout(&data);
    sizecap::split_text(&header, &sections, Some(max_bytes), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(text: &str) -> FileFacts {
        extract_python("m.py".to_string(), text)
    }

    #[test]
    fn python_top_level_like_ast() {
        let f = facts(
            "import a . b as c, d\nfrom . import x\nfrom ..p.q import y\nfrom __future__ import annotations\n\
             import __future__\n\nclass A:\n    @property\n    def p(self): pass\n    async def q(self): pass\n    \
             def __repr__(self): pass\n    def __init__(self): pass\n    try:\n        def hidden(self): pass\n    \
             except Exception:\n        pass\n\n@dec\ndef f(): pass\n\nif True:\n    def g(): pass\n\n\
             type X = int\ndef h[T](a: T): pass\n",
        );
        assert_eq!(f.engine, "ast");
        assert_eq!(f.imports, ["a.b", "d", ".", "..p.q"]);
        let names: Vec<(String, usize)> = f
            .symbols
            .iter()
            .map(|s| (s.name.clone(), s.line.unwrap()))
            .collect();
        assert_eq!(
            names,
            [
                ("A".to_string(), 7),
                ("A.p".to_string(), 9),
                ("A.q".to_string(), 10),
                ("A.__init__".to_string(), 12),
                ("f".to_string(), 19),
                ("h".to_string(), 25),
            ]
        );
    }

    #[test]
    fn syntax_errors_and_bom_are_errors() {
        assert!(facts("def f(:\n").error);
        assert!(facts("\u{feff}x = 1\n").error);
        assert!(!facts("x = 1\n").error);
    }

    #[test]
    fn compensated_sum_matches_cpython() {
        // math.fsum-like result that naive left-to-right addition misses.
        assert_eq!(py_sum([1e16, 1.0, -1e16].into_iter()), 1.0);
        assert_eq!(py_sum([0.1; 10].into_iter()), 1.0);
    }

    #[test]
    fn imports_resolve_like_python() {
        let paths: HashSet<String> = ["pkg/__init__.py", "pkg/mod.py", "web/index.ts", "web/a.ts"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let stems = HashMap::new();
        assert_eq!(
            resolve_import("pkg/x.py", ".mod", &paths, &stems).as_deref(),
            Some("pkg/mod.py")
        );
        assert_eq!(
            resolve_import("main.py", "pkg", &paths, &stems).as_deref(),
            Some("pkg/__init__.py")
        );
        assert_eq!(
            resolve_import("web/a.ts", "./", &paths, &stems).as_deref(),
            Some("web/index.ts")
        );
        assert_eq!(resolve_import("web/a.ts", "react", &paths, &stems), None);
    }
}

#[cfg(test)]
mod kotlin_outline {
    #[test]
    fn shared_cases() {
        let spec: serde_json::Value = serde_json::from_str(include_str!(
            "../../../ide/testdata/kotlin-outline-cases.json"
        ))
        .unwrap();
        for case in spec["cases"].as_array().unwrap() {
            let found: Vec<(String, String)> =
                super::kotlin_symbols(&format!("{}\n", case[0].as_str().unwrap()))
                    .into_iter()
                    .map(|s| (s.kind.to_string(), s.name.to_string()))
                    .collect();
            let wanted: Vec<(String, String)> = match case[1].as_str() {
                Some(kind) => vec![(kind.into(), case[2].as_str().unwrap().into())],
                None => vec![],
            };
            assert_eq!(found, wanted, "{case}");
        }
        for file in spec["files"].as_array().unwrap() {
            let found: Vec<String> = super::kotlin_symbols(file["text"].as_str().unwrap())
                .into_iter()
                .map(|s| format!("{} {}", s.kind, s.name))
                .collect();
            assert_eq!(
                serde_json::json!(found),
                file["symbols"],
                "{}",
                file["name"]
            );
        }
    }
}

#[cfg(test)]
mod js_constants {
    #[test]
    fn shared_cases() {
        let spec: serde_json::Value =
            serde_json::from_str(include_str!("../../../ide/testdata/js-constant-cases.json"))
                .unwrap();
        for case in spec["cases"].as_array().unwrap() {
            let facts =
                super::extract_heuristic("a.ts".into(), ".ts", case["text"].as_str().unwrap());
            let mut found: Vec<String> = facts
                .symbols
                .iter()
                .filter(|s| s.kind == "const" || s.kind == "fn")
                .map(|s| format!("{} {} @{}", s.kind, s.name, s.line.unwrap()))
                .collect();
            found.sort();
            assert_eq!(
                serde_json::json!(found),
                case["symbols"],
                "{}",
                case["name"]
            );
        }
    }
}

#[cfg(test)]
mod outline_lines {
    #[test]
    fn shared_cases() {
        let spec: serde_json::Value = serde_json::from_str(include_str!(
            "../../../ide/testdata/outline-line-cases.json"
        ))
        .unwrap();
        for case in spec["cases"].as_array().unwrap() {
            let facts = super::extract_heuristic(
                "a".into(),
                case["suffix"].as_str().unwrap(),
                case["text"].as_str().unwrap(),
            );
            let found: Vec<String> = facts
                .symbols
                .iter()
                .map(|s| format!("{} {} @{}", s.kind, s.name, s.line.unwrap()))
                .collect();
            assert_eq!(
                serde_json::json!(found),
                case["symbols"],
                "{}",
                case["name"]
            );
        }
    }
}
