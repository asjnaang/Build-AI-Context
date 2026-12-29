//! The `ids` section of the code graph: where each UI identifier is declared and where it is used, so an
//! identifier seen in a running app, a UI test or a crash report leads to its source.
//!
//! Each file is read once with one table of patterns per language. Constants such as `Tags.LOGIN` are looked
//! up in a second pass that runs only when a file names one. Nothing is guessed: an identifier that cannot be
//! read from the source is listed with its expression.

use crate::graph::{self, Symbol};
use crate::scan::SourceFile;
use rayon::prelude::*;
use regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

macro_rules! cached {
    ($pattern:expr) => {{
        static CELL: OnceLock<Regex> = OnceLock::new();
        CELL.get_or_init(|| graph::re($pattern))
    }};
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    Declared,
    Used,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Declared => "declared",
            Role::Used => "used",
        }
    }
}

/// One place that declares or uses an identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub role: Role,
    pub platform: &'static str,
    pub path: String,
    pub line: usize,
    /// The class or function the place lies in.
    pub owner: Option<String>,
    /// The component that carries the identifier: a layout tag, a JSX element or a composable.
    pub element: Option<String>,
    /// How the source writes the identifier, when that is not the identifier itself.
    pub source: Option<String>,
}

/// Identifiers by the form they are matched on. Text built at run time is `*`, as in `row_*`.
#[derive(Debug, Clone, Default)]
pub struct UiIds {
    pub ids: BTreeMap<String, Vec<Place>>,
    pub unresolved: Vec<Place>,
}

impl UiIds {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty() && self.unresolved.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    Kotlin,
    Java,
    Swift,
    ObjC,
    Dart,
    Js,
    /// HTML, Vue and Svelte.
    Markup,
    /// Android resources.
    Xml,
}

fn lang_of(rel_path: &str) -> Option<Lang> {
    let suffix = crate::paths::suffix(crate::paths::name(rel_path)).to_lowercase();
    Some(match suffix.as_str() {
        ".kt" | ".kts" => Lang::Kotlin,
        ".java" => Lang::Java,
        ".swift" => Lang::Swift,
        ".m" | ".mm" => Lang::ObjC,
        ".dart" => Lang::Dart,
        ".ts" | ".tsx" | ".js" | ".jsx" | ".mjs" | ".cjs" => Lang::Js,
        ".html" | ".vue" | ".svelte" => Lang::Markup,
        ".xml" if rel_path.starts_with("res/") || rel_path.contains("/res/") => Lang::Xml,
        _ => return None,
    })
}

/// Whether a file can hold identifiers: some are read for nothing else.
pub fn can_hold(rel_path: &str) -> bool {
    lang_of(rel_path).is_some()
}

/// What the source gives as an identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    /// The text, with `*` for each part built at run time.
    Text(String),
    /// A name to look up: `LOGIN` or `Tags.LOGIN`.
    Name(String),
    Unknown,
}

#[derive(Debug, Clone)]
struct Found {
    value: Value,
    place: Place,
    offset: usize,
    /// Listed only when the project declares the identifier: the same syntax also takes other text.
    only_declared: bool,
}

#[derive(Default)]
pub(crate) struct FileIds {
    found: Vec<Found>,
    /// Names that are parameters here, so no constant explains them.
    parameters: HashSet<String>,
    /// The package, and the names and packages the file imports.
    package: String,
    imports: HashSet<String>,
    lang: Option<Lang>,
    /// View binding: classes such as `LoginBinding` the file imports, and the properties it reads.
    bindings: Vec<String>,
    reads: Vec<(String, Place)>,
}

/// The identifiers of one file, before constants of other files are known. `symbols` are the graph's.
pub(crate) fn of_file(file: &SourceFile, text: &str, symbols: &[Symbol]) -> Option<FileIds> {
    read_file(&file.rel_path, lang_of(&file.rel_path)?, text, symbols)
}

/// Join what the files declare and use.
pub(crate) fn collect(files: &[SourceFile], read: &[(&SourceFile, FileIds)]) -> UiIds {
    let constants = Constants::of(files, read);

    let mut result = UiIds::default();
    let mut later = Vec::new();
    for (file, ids) in read {
        for found in &ids.found {
            let mut place = found.place.clone();
            let id = match &found.value {
                Value::Text(text) => Some(text.clone()),
                Value::Name(name) => constants.resolve(name, &file.rel_path, found.offset),
                Value::Unknown => None,
            };
            match id.map(|text| normalize(&text)) {
                Some(id) if id.chars().any(|c| c != '*') => {
                    if place.source.as_deref() == Some(id.as_str()) {
                        place.source = None;
                    }
                    if found.only_declared {
                        later.push((id, place));
                    } else {
                        result.ids.entry(id).or_default().push(place);
                    }
                }
                _ if found.only_declared => {}
                _ => result.unresolved.push(place),
            }
        }
    }
    let bound = binding_properties(&result);
    for (_, ids) in read {
        for (property, place) in &ids.reads {
            for class in &ids.bindings {
                if let Some(id) = bound.get(&(class.clone(), property.clone())) {
                    later.push((id.clone(), place.clone()));
                }
            }
        }
    }
    for (id, place) in later {
        if let Some(places) = result.ids.get_mut(&id) {
            places.push(place);
        }
    }
    for places in result.ids.values_mut() {
        tidy(places);
    }
    tidy(&mut result.unresolved);
    result
}

/// Declarations first, and one line for each owner in a file.
fn tidy(places: &mut Vec<Place>) {
    places.sort_by(|a, b| (a.role, &a.path, a.line).cmp(&(b.role, &b.path, b.line)));
    let mut seen = HashSet::new();
    places.retain(|p| {
        seen.insert((
            p.role,
            p.path.clone(),
            p.owner.clone(),
            p.element.clone(),
            p.source.clone(),
        ))
    });
}

/// The form identifiers are matched on: `com.app:id/login`, `@+id/login` and `login` are one.
pub fn normalize(id: &str) -> String {
    let id = id.trim();
    let name = cached!(r"^(?:@\+?(?:[\w.]+:)?id/|[A-Za-z][\w.]*:id/)(.+)$")
        .captures(id)
        .map_or(id, |m| m.get(1).unwrap().as_str());
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `login_btn` is `loginBtn` in a view binding class.
fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in name.chars() {
        if matches!(c, '_' | '.' | '-') {
            upper = !out.is_empty();
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// Which identifier a property of a view binding class stands for.
fn binding_properties(ids: &UiIds) -> HashMap<(String, String), String> {
    let mut map = HashMap::new();
    for (id, places) in &ids.ids {
        for place in places {
            if place.role != Role::Declared || !place.path.ends_with(".xml") {
                continue;
            }
            let name = crate::paths::name(&place.path).trim_end_matches(".xml");
            let mut class = camel(name);
            if let Some(first) = class.get(..1).map(str::to_uppercase) {
                class.replace_range(..1, &first);
            }
            map.insert((class + "Binding", camel(id)), id.clone());
        }
    }
    map
}

// ---------------------------------------------------------------------------------------------------
// One file

struct Pattern {
    role: Role,
    regex: &'static Regex,
    /// An expression that cannot be read is worth a line; an ordinary `id={id}` is not.
    report_unknown: bool,
    only_declared: bool,
    /// An attribute, which only counts inside a tag.
    attribute: bool,
}

const fn pattern(role: Role, regex: &'static Regex) -> Pattern {
    Pattern {
        role,
        regex,
        report_unknown: true,
        only_declared: false,
        attribute: false,
    }
}

/// Each pattern ends where the identifier's expression starts.
fn patterns(lang: Lang) -> Vec<Pattern> {
    use Role::*;
    let attributes = || {
        [
            Pattern {
                attribute: true,
                ..pattern(
                    Declared,
                    cached!(
                        r#"\s(?:v-bind:|:|\[attr\.)?(?:data-testid|data-test-id|data-test|data-cy|data-qa|testID)\]?\s*="#
                    ),
                )
            },
            Pattern {
                attribute: true,
                report_unknown: false,
                ..pattern(Declared, cached!(r"\s(?:v-bind:|:)?(?:id|nativeID)\s*="))
            },
        ]
    };
    match lang {
        Lang::Kotlin | Lang::Java => vec![
            pattern(
                Declared,
                cached!(r"\.testTag\s*\(\s*(?:tag\s*=\s*)?|\btestTag\s*=\s*"),
            ),
            pattern(
                Used,
                cached!(
                    r"\b(?:onNodeWithTag|onAllNodesWithTag|hasTestTag)\s*\(\s*(?:testTag\s*=\s*)?"
                ),
            ),
            Pattern {
                report_unknown: false,
                ..pattern(Used, cached!(r"\bBy\.res\s*\(\s*(?:[^,()]+,\s*)?"))
            },
        ],
        Lang::Swift => vec![
            pattern(
                Declared,
                cached!(
                    r"\.accessibilityIdentifier\s*\(\s*|\.accessibility\s*\(\s*identifier\s*:\s*|\baccessibilityIdentifier\??\s*[=:]\s*"
                ),
            ),
            Pattern {
                only_declared: true,
                ..pattern(
                    Used,
                    cached!(
                        r"\.(?:buttons|staticTexts|textFields|secureTextFields|textViews|searchFields|otherElements|images|icons|cells|switches|toggles|sliders|steppers|pickers|datePickers|tables|collectionViews|scrollViews|webViews|links|segmentedControls|alerts|sheets|menus|menuItems|tabs|navigationBars|toolbars|activityIndicators|progressIndicators|any)\s*\[\s*|\.matching\s*\(\s*identifier\s*:\s*"
                    ),
                )
            },
        ],
        Lang::ObjC => vec![pattern(
            Declared,
            cached!(r"\baccessibilityIdentifier\s*=\s*@?|\bsetAccessibilityIdentifier\s*:\s*@?"),
        )],
        Lang::Dart => vec![
            Pattern {
                report_unknown: false,
                ..pattern(
                    Declared,
                    cached!(r"\b(?:ValueKey|Key|PageStorageKey)(?:<[^<>()]*>)?\s*\(\s*"),
                )
            },
            pattern(
                Declared,
                cached!(r"\bSemantics\s*\((?:[^()]*,)?\s*identifier\s*:\s*"),
            ),
            pattern(Used, cached!(r"\bbySemanticsIdentifier\s*\(\s*")),
        ],
        Lang::Js => {
            let mut all = vec![
                pattern(
                    Used,
                    cached!(
                        r"\b(?:get|query|find)(?:All)?ByTestId\s*(?:<[^<>()]*>)?\s*\(\s*|\bby\.id\s*\(\s*"
                    ),
                ),
                Pattern {
                    report_unknown: false,
                    ..pattern(Used, cached!(r"\bgetElementById\s*\(\s*"))
                },
                pattern(
                    Declared,
                    cached!(r#"['"](?:data-testid|data-test-id|data-cy|data-qa)['"]\s*:\s*"#),
                ),
            ];
            all.extend(attributes());
            all
        }
        Lang::Markup => attributes().into(),
        Lang::Xml => Vec::new(),
    }
}

fn read_file(path: &str, lang: Lang, text: &str, symbols: &[Symbol]) -> Option<FileIds> {
    // Most files have none, so look before doing any real work.
    let hint = match lang {
        Lang::Kotlin | Lang::Java => {
            cached!(r"testTag|WithTag|TestTag|\bR\.id\.|\bBy\.res\b|databinding\.")
        }
        Lang::Swift => cached!(r"accessibilityIdentifier|XCUI|identifier:"),
        Lang::ObjC => cached!(r"ccessibilityIdentifier"),
        Lang::Dart => cached!(r"Key(?:<[^<>()]*>)?\s*\(|dentifier"),
        Lang::Js | Lang::Markup => {
            cached!(r"data-(?:test|cy|qa)|testID|TestId|\bid\s*=|nativeID|ElementById|by\.id")
        }
        Lang::Xml => cached!(r#"android:id|type\s*=\s*"id""#),
    };
    if !hint.is_match(text) {
        return None;
    }
    let lines = graph::Lines::of(text);
    let source = Source::of(text, lang);
    let mut ids = FileIds::default();
    if lang == Lang::Xml {
        read_xml(path, &source.code, &lines, &mut ids.found);
        return Some(ids);
    }
    let platform = match lang {
        Lang::Kotlin | Lang::Java => "android",
        Lang::Swift | Lang::ObjC => "ios",
        Lang::Dart => "flutter",
        _ if cached!(r#"['"][\w@/.-]*react-native[\w@/.-]*['"]"#).is_match(text) => "react-native",
        _ => "web",
    };
    let place = |role: Role, at: usize| Place {
        role,
        platform,
        path: path.to_string(),
        line: lines.at(at),
        owner: None,
        element: None,
        source: None,
    };
    for pattern in patterns(lang) {
        for m in pattern.regex.find_iter(&source.code) {
            let (start, end) = (m.start(), m.end());
            if lines.is_long(start) {
                continue;
            }
            // A match that starts inside a string is text about an identifier. A quoted key starts with its quote.
            if source.in_string(start) && !m.as_str().starts_with(['"', '\'']) {
                continue;
            }
            let mut place = place(pattern.role, start + usize::from(pattern.attribute));
            let value = if pattern.attribute {
                let Some(tag) = open_tag(&source, start) else {
                    continue;
                };
                // The parts of a drawing refer to each other by id; none is an element a user meets.
                if !pattern.report_unknown && is_drawing(tag) {
                    continue;
                }
                place.element = Some(tag.to_string());
                if m.as_str().contains("testID") {
                    place.platform = "react-native";
                }
                let bound = m.as_str().trim_start().starts_with([':', '[', 'v']);
                attribute_value(&source.code, end, bound)
            } else {
                if is_definition(&source.code, start) || source.code[end..].starts_with('=') {
                    continue;
                }
                if lang == Lang::Dart
                    && cached!(r"\bbyKey\s*\(\s*(?:const\s+)?$").is_match(before(
                        &source.code,
                        start,
                        80,
                    ))
                {
                    place.role = Role::Used;
                }
                if m.as_str().starts_with("Semantics") {
                    place.element = Some("Semantics".to_string());
                }
                expression(&source.code, end)
            };
            let (value, written) = value;
            if value == Value::Unknown && !pattern.report_unknown {
                continue;
            }
            // `accessibilityIdentifier: String` declares a parameter.
            if lang == Lang::Swift && matches!(&value, Value::Name(n) if n == "String") {
                continue;
            }
            place.source = Some(written);
            ids.found.push(Found {
                only_declared: pattern.only_declared
                    || !pattern.report_unknown && matches!(value, Value::Name(_)),
                value,
                place,
                offset: start,
            });
        }
    }
    if matches!(lang, Lang::Kotlin | Lang::Java) {
        for m in cached!(r"((?:[\w]+\.)*)R\.id\.(\w+)").captures_iter(&source.code) {
            let at = m.get(0).unwrap().start();
            if &m[1] != "android." && !source.in_string(at) {
                ids.found.push(Found {
                    value: Value::Text(m[2].to_string()),
                    place: place(Role::Used, at),
                    offset: at,
                    only_declared: false,
                });
            }
        }
        for m in cached!(r"(?m)^\s*import\s+[\w.]+\.databinding\.(\w+Binding)\b")
            .captures_iter(&source.code)
        {
            ids.bindings.push(m[1].to_string());
        }
        if !ids.bindings.is_empty() {
            for m in cached!(r"\b\w*[bB]inding(?:\?|!!)?\.(\w+)").captures_iter(&source.code) {
                let at = m.get(0).unwrap().start();
                ids.reads.push((m[1].to_string(), place(Role::Used, at)));
            }
            // `binding.apply { loginBtn.show() }`: every name inside may be one; only the layout's own are kept.
            let scopes = cached!(
                r"\b\w*[bB]inding(?:\?|!!)?\.(?:apply|run)\s*\{|\bwith\s*\(\s*\w*[bB]inding\s*\)\s*\{"
            );
            let inside: Vec<(usize, usize)> = scopes
                .find_iter(&source.code)
                .map(|m| (m.end(), source.block_end(m.end())))
                .collect();
            for (from, to) in inside {
                for m in cached!(r"(?:^|[^\w.])([a-z]\w*)").captures_iter(&source.code[from..to]) {
                    let name = m.get(1).unwrap();
                    if !source.in_string(from + name.start()) {
                        let read = place(Role::Used, from + name.start());
                        ids.reads.push((name.as_str().to_string(), read));
                    }
                }
            }
        }
    }
    if lang == Lang::Js {
        for m in cached!(r#"\[(?:data-testid|data-test-id|data-test|data-cy|data-qa)\s*=\s*\\?["']?([\w.:/ -]+)\\?["']?\]"#)
            .captures_iter(&source.code)
        {
            let at = m.get(0).unwrap().start();
            ids.found.push(Found {
                value: Value::Text(m[1].to_string()),
                place: place(Role::Used, at),
                offset: at,
                only_declared: false,
            });
        }
    }
    ids.read_names(&source.code, lang);
    let mut asked: Vec<(usize, &mut Place)> = ids
        .found
        .iter_mut()
        .map(|f| (f.offset, &mut f.place))
        .collect();
    asked.sort_by_key(|(at, _)| *at);
    source.fill_owners(symbols, &lines, lang, asked);
    ids.reads.sort_by_key(|(_, p)| p.line);
    let reads = ids.reads.iter_mut().map(|(_, p)| {
        let at = lines.start(p.line);
        (at, p)
    });
    source.fill_owners(symbols, &lines, lang, reads.collect());
    Some(ids)
}

/// `fun Modifier.testTag(tag: String)` defines the function.
fn is_definition(code: &str, at: usize) -> bool {
    let line = &code[code[..at].rfind('\n').map_or(0, |i| i + 1)..at];
    cached!(r"\b(?:fun|func)\s+[\w<>. ]*$").is_match(line)
}

fn is_drawing(tag: &str) -> bool {
    matches!(
        tag,
        "clipPath"
            | "linearGradient"
            | "radialGradient"
            | "mask"
            | "filter"
            | "pattern"
            | "symbol"
            | "g"
            | "path"
            | "rect"
            | "circle"
            | "defs"
            | "use"
            | "marker"
            | "stop"
    )
}

/// The tag whose attributes `at` lies among.
fn open_tag(source: &Source, at: usize) -> Option<&str> {
    // Without the insides of strings: a `>` in `v-if="n > 0"` ends no tag.
    let (code, bytes) = (&source.code, &source.bare);
    let from = at.saturating_sub(4000);
    let mut depth = 0i32;
    for i in (from..at).rev() {
        match bytes[i] {
            b'}' => depth += 1,
            b'{' => depth -= 1,
            _ if depth > 0 => {}
            b'>' if i > 0 && bytes[i - 1] != b'=' => return None,
            b'<' => {
                let len = bytes[i + 1..]
                    .iter()
                    .take_while(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':')
                    })
                    .count();
                if len == 0 || !bytes[i + 1].is_ascii_alphabetic() {
                    return None;
                }
                return Some(&code[i + 1..i + 1 + len]);
            }
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    None
}

/// The value of `name=`: quoted text, or `{expression}`. A bound attribute's quotes hold an expression.
fn attribute_value(code: &str, at: usize, bound: bool) -> (Value, String) {
    let at = at + code[at..].len() - code[at..].trim_start().len();
    let rest = &code[at..];
    let Some(quote @ ('"' | '\'')) = rest.chars().next() else {
        return if rest.starts_with('{') {
            expression(code, at + 1)
        } else {
            (Value::Unknown, String::new())
        };
    };
    let Some(len) = rest[1..].find(quote) else {
        return (Value::Unknown, String::new());
    };
    let inner = &rest[1..1 + len];
    if bound {
        return expression(inner, 0);
    }
    // Templates: {{ jinja }}, <% erb %>, ${ jsp } and { svelte }.
    let text = cached!(r"\{\{.*?\}\}|<%.*?%>|\$?\{[^{}]*\}").replace_all(inner, "*");
    (Value::Text(text.into_owned()), inner.to_string())
}

/// The expression at `at`: text, a name, or text with run-time parts joined by `+`. Also as it is written.
fn expression(code: &str, at: usize) -> (Value, String) {
    let at = at + code[at..].len() - code[at..].trim_start().len();
    let mut end = at;
    let mut text = String::new();
    let mut name = None;
    let mut parts = 0;
    let value = loop {
        let rest = &code[end..];
        if let Some((literal, len)) = literal(rest) {
            text.push_str(&literal);
            end += len;
        } else if let Some(m) =
            cached!(r"^(?:(?:this|self|Self)\.)?([A-Za-z_$][\w$]*(?:\??\.[A-Za-z_$][\w$]*)*)")
                .captures(rest)
        {
            let found = m[1].replace('?', "");
            name = Some(found.trim_end_matches(".rawValue").to_string());
            text.push('*');
            end += m[0].len();
        } else {
            break Value::Unknown;
        }
        parts += 1;
        let after = code[end..].trim_start_matches([' ', '\t', '\r', '\n']);
        if after.starts_with('+') && !after.starts_with("++") {
            end = code.len() - after.len() + 1;
            end += code[end..].len() - code[end..].trim_start().len();
            continue;
        }
        let same_line = code[end..].trim_start_matches([' ', '\t']);
        let ends = same_line.is_empty()
            || same_line.starts_with([')', ',', ';', '}', ']', '\n', '\r', '>', '/', '"', '\'']);
        break match name {
            _ if !ends => Value::Unknown,
            Some(name) if parts == 1 => Value::Name(name),
            _ => Value::Text(text),
        };
    };
    (value, written(code, at))
}

/// An expression as the source writes it, on one line and not too long.
fn written(code: &str, at: usize) -> String {
    let mut depth = 0;
    let mut quote = None;
    let mut end = code.len();
    for (i, c) in code[at..].char_indices() {
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '(' | '[' | '{') => depth += 1,
            (None, ')' | ']' | '}' | ',' | ';') if depth == 0 => {
                end = at + i;
                break;
            }
            (None, ')' | ']' | '}') => depth -= 1,
            (None, '\n') if depth == 0 => {
                end = at + i;
                break;
            }
            _ => {}
        }
        if i > 200 {
            end = at + i;
            break;
        }
    }
    let line = code[at..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    // A plain literal is its own text.
    if let Some((text, len)) = literal(&line) {
        if len == line.len() && !text.contains('*') {
            return text;
        }
    }
    match line.char_indices().nth(80) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line,
    }
}

/// A string literal at the start of `code`: its text with `*` for interpolations, and its length.
fn literal(code: &str) -> Option<(String, usize)> {
    let quote = match code.chars().next()? {
        c @ ('"' | '\'' | '`') => c,
        _ => return None,
    };
    let mut out = String::new();
    let mut chars = code.char_indices().skip(1).peekable();
    while let Some((i, c)) = chars.next() {
        let next = chars.peek().map(|&(_, n)| n);
        let braces = match (c, next) {
            (c, _) if c == quote => return Some((out, i + 1)),
            // Swift: \(name)
            ('\\', Some('(')) => ('(', ')'),
            ('\\', _) => {
                if let Some((_, escaped)) = chars.next() {
                    out.push(escaped);
                }
                continue;
            }
            ('$', Some('{')) => ('{', '}'),
            // Kotlin and Dart: $name
            ('$', Some(n)) if quote != '`' && (n.is_alphabetic() || n == '_') => {
                while chars
                    .peek()
                    .is_some_and(|&(_, n)| n.is_alphanumeric() || n == '_')
                {
                    chars.next();
                }
                out.push('*');
                continue;
            }
            ('\n', _) if quote != '`' => return None,
            _ => {
                out.push(c);
                continue;
            }
        };
        let mut depth = 0;
        for (_, c) in chars.by_ref() {
            if c == braces.0 {
                depth += 1;
            } else if c == braces.1 {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
        }
        out.push('*');
    }
    None
}

// ---------------------------------------------------------------------------------------------------
// Android resources

fn read_xml(path: &str, code: &str, lines: &graph::Lines, found: &mut Vec<Found>) {
    let mut add = |at: usize, id: &str, element: Option<String>, owner: Option<String>| {
        found.push(Found {
            value: Value::Text(id.to_string()),
            place: Place {
                role: Role::Declared,
                platform: "android",
                path: path.to_string(),
                line: lines.at(at),
                owner,
                element,
                source: None,
            },
            offset: at,
            only_declared: false,
        });
    };
    let screen = cached!(r#"\btools:context\s*=\s*"([^"]+)""#)
        .captures(code)
        .map(|m| {
            crate::paths::suffix(&m[1])
                .trim_start_matches('.')
                .to_string()
        })
        .filter(|name| !name.is_empty());
    for m in cached!(r#"<([A-Za-z][\w.]*)(\s(?:"[^"]*"|'[^']*'|[^<>"'])*)>"#).captures_iter(code) {
        let attributes = m.get(2).unwrap();
        let tag = &m[1];
        if let Some(id) =
            cached!(r#"\bandroid:id\s*=\s*"@\+?id/([\w.]+)""#).captures(attributes.as_str())
        {
            // A navigation destination or a fragment names its class.
            let class = cached!(r#"\bandroid:name\s*=\s*"([^"]+)""#)
                .captures(attributes.as_str())
                .map(|c| c[1].rsplit('.').next().unwrap_or("").to_string());
            add(
                attributes.start() + id.get(0).unwrap().start(),
                &id[1],
                Some(tag.to_string()),
                class.or_else(|| screen.clone()),
            );
        } else if tag == "item" && cached!(r#"\btype\s*=\s*"id""#).is_match(attributes.as_str()) {
            if let Some(name) = cached!(r#"\bname\s*=\s*"([\w.]+)""#).captures(attributes.as_str())
            {
                add(
                    attributes.start() + name.get(0).unwrap().start(),
                    &name[1],
                    None,
                    None,
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------
// Source text without comments, and what encloses a position

struct Source {
    /// The text with comments blanked, byte for byte as long as the original.
    code: String,
    /// The same with the insides of strings blanked too, for counting brackets.
    bare: Vec<u8>,
}

struct Block {
    start: usize,
    end: usize,
    /// The type or constant the block belongs to: `Tags` in `object Tags {`.
    label: Option<String>,
}

impl Source {
    fn of(text: &str, lang: Lang) -> Source {
        let mut code = text.as_bytes().to_vec();
        let blank = |bytes: &mut [u8]| {
            for b in bytes {
                if *b != b'\n' {
                    *b = b' ';
                }
            }
        };
        if matches!(lang, Lang::Xml | Lang::Markup) {
            for m in cached!(r"(?s)<!--.*?-->").find_iter(text) {
                blank(&mut code[m.range()]);
            }
            let code = String::from_utf8(code).expect("whole characters are blanked");
            let mut bare = code.clone().into_bytes();
            for m in cached!(r#"=\s*(?:"[^"]*"|'[^']*')"#).find_iter(&code) {
                let inside = m.start() + m.as_str().find(['"', '\'']).unwrap_or(0) + 1;
                blank(&mut bare[inside..m.end() - 1]);
            }
            return Source { code, bare };
        }
        let mut bare = code.clone();
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let rest = &bytes[i..];
            let find = |from: usize, end: &[u8]| {
                rest[from..]
                    .windows(end.len())
                    .position(|w| w == end)
                    .map(|p| from + p + end.len())
            };
            if rest.starts_with(b"//") && !(lang == Lang::Js && i > 0 && bytes[i - 1] == b':') {
                let len = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
                blank(&mut code[i..i + len]);
                blank(&mut bare[i..i + len]);
                i += len;
            } else if rest.starts_with(b"/*") {
                let len = find(2, b"*/").unwrap_or(rest.len());
                blank(&mut code[i..i + len]);
                blank(&mut bare[i..i + len]);
                i += len;
            } else if rest.starts_with(b"\"\"\"") || lang == Lang::Dart && rest.starts_with(b"'''")
            {
                let len = find(3, &rest[..3]).unwrap_or(rest.len());
                blank(&mut bare[i..i + len]);
                i += len;
            } else if matches!(rest[0], b'"' | b'\'' | b'`') {
                // An apostrophe in JSX text closes nothing on its line, so it opens nothing.
                match string_len(rest) {
                    Some(len) => {
                        blank(&mut bare[i + 1..i + len - 1]);
                        i += len;
                    }
                    None => i += 1,
                }
            } else {
                i += 1;
            }
        }
        Source {
            code: String::from_utf8(code).expect("whole characters are blanked"),
            bare,
        }
    }

    /// Whether `at` lies inside a string, where `bare` is blank and `code` is not.
    fn in_string(&self, at: usize) -> bool {
        let code = self.code.as_bytes();
        (at..code.len())
            .find(|&i| !code[i].is_ascii_whitespace())
            .is_some_and(|i| self.bare[i] != code[i])
    }

    /// Give each asked place, in rising order, the symbol and the component around it.
    fn fill_owners(
        &self,
        symbols: &[Symbol],
        lines: &graph::Lines,
        lang: Lang,
        asked: Vec<(usize, &mut Place)>,
    ) {
        struct Open<'a> {
            name: &'a str,
            depth: usize,
            parens: usize,
            in_body: bool,
        }
        let mut starts: Vec<(usize, &str)> = symbols
            .iter()
            .filter_map(|s| Some((lines.start(s.line?), s.name.as_str())))
            .collect();
        starts.sort_by_key(|(at, _)| *at);
        let mut starts = starts.into_iter().peekable();
        let mut asked = asked.into_iter().peekable();
        let mut open: Vec<Open> = Vec::new();
        let mut parens: Vec<usize> = Vec::new();
        let mut depth = 0usize;
        for (i, &b) in self.bare.iter().enumerate() {
            if asked.peek().is_none() {
                return;
            }
            while let Some((_, name)) = starts.next_if(|(at, _)| *at <= i) {
                open.retain(|o| o.depth < depth || o.in_body);
                open.push(Open {
                    name,
                    depth,
                    parens: parens.len(),
                    in_body: false,
                });
            }
            while let Some((_, place)) = asked.next_if(|(at, _)| *at <= i) {
                place.owner = open.last().map(|top| match open.iter().rev().nth(1) {
                    Some(outer) if !top.name.contains('.') => {
                        format!("{}.{}", outer.name, top.name)
                    }
                    _ => top.name.to_string(),
                });
                if place.element.is_none() && matches!(lang, Lang::Kotlin | Lang::Dart) {
                    place.element = parens.last().and_then(|&at| self.callee(at));
                } else if matches!(lang, Lang::Swift | Lang::ObjC) && place.role == Role::Declared {
                    place.element = self.receiver(i);
                }
            }
            match b {
                b'(' => parens.push(i),
                b')' => {
                    parens.pop();
                }
                b'{' => {
                    if let Some(top) = open.last_mut() {
                        if !top.in_body && top.depth == depth && top.parens == parens.len() {
                            top.in_body = true;
                        }
                    }
                    depth += 1;
                }
                b'}' => {
                    depth = depth.saturating_sub(1);
                    open.retain(|o| o.depth < depth || o.depth == depth && !o.in_body);
                }
                _ => {}
            }
        }
    }

    /// The component called at this bracket, such as `Button` in `Button(`.
    fn callee(&self, paren: usize) -> Option<String> {
        cached!(r"\b([A-Z]\w*)(?:\.\w+)?\s*$")
            .captures(&self.code[line_start(&self.code, paren)..paren])
            .map(|m| m[1].to_string())
    }

    /// The view whose property is set: `loginButton` in `loginButton.accessibilityIdentifier =`.
    fn receiver(&self, at: usize) -> Option<String> {
        cached!(r"(\w+)[?!]?(?:\.|\s+)?$")
            .captures(&self.code[line_start(&self.code, at)..at])
            .map(|m| m[1].to_string())
            .filter(|name| name != "self")
    }

    /// Where the block that is open at `at` closes.
    fn block_end(&self, at: usize) -> usize {
        let mut depth = 0;
        for (i, b) in self.bare[at..].iter().enumerate() {
            match b {
                b'{' => depth += 1,
                b'}' if depth == 0 => return at + i,
                b'}' => depth -= 1,
                _ => {}
            }
        }
        self.bare.len()
    }

    fn blocks(&self) -> Vec<Block> {
        let mut blocks: Vec<Block> = Vec::new();
        let mut open = Vec::new();
        for (i, &b) in self.bare.iter().enumerate() {
            if b == b'{' {
                let head = before(&self.code, i, 200);
                let head = &head[head.rfind([';', '{', '}']).map_or(0, |p| p + 1)..];
                let label = cached!(
                    r"(?:\b(?:object|class|enum|struct|interface|extension|protocol|const|let|var|val)\s+(\w+)[^\n]*|\b(\w+)\s*:\s*)$"
                )
                .captures(head.trim_end())
                .and_then(|m| m.get(1).or(m.get(2)))
                .map(|m| m.as_str().to_string());
                open.push(blocks.len());
                blocks.push(Block {
                    start: i,
                    end: self.bare.len(),
                    label,
                });
            } else if b == b'}' {
                if let Some(index) = open.pop() {
                    blocks[index].end = i;
                }
            }
        }
        blocks
    }
}

/// At most `len` bytes before a position.
fn before(code: &str, at: usize, len: usize) -> &str {
    let mut from = at.saturating_sub(len);
    while !code.is_char_boundary(from) {
        from += 1;
    }
    &code[from..at]
}

fn line_start(code: &str, at: usize) -> usize {
    code[..at].rfind('\n').map_or(0, |i| i + 1)
}

/// The length of the string that starts `bytes`, if it is closed. Only a template string spans lines.
fn string_len(bytes: &[u8]) -> Option<usize> {
    let quote = bytes[0];
    let mut i = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'\n' if quote != b'`' => return None,
            b if b == quote => return Some(i + 1),
            _ => {}
        }
        i += 1;
    }
    None
}

// ---------------------------------------------------------------------------------------------------
// Constants

/// Languages that can name each other's constants.
fn family(lang: Lang) -> u8 {
    match lang {
        Lang::Kotlin | Lang::Java => 0,
        Lang::Swift | Lang::ObjC => 1,
        Lang::Dart => 2,
        Lang::Js | Lang::Markup | Lang::Xml => 3,
    }
}

fn package_of(code: &str) -> String {
    cached!(r"(?m)^\s*package\s+([\w.]+)")
        .captures(code)
        .map_or(String::new(), |m| m[1].to_string())
}

impl FileIds {
    /// What decides whether a constant's name means that constant in this file.
    fn read_names(&mut self, code: &str, lang: Lang) {
        self.lang = Some(lang);
        let names: HashSet<&str> = self
            .found
            .iter()
            .filter_map(|f| match &f.value {
                Value::Name(name) => Some(name.split('.').next().unwrap_or(name)),
                _ => None,
            })
            .collect();
        if names.is_empty() {
            return;
        }
        self.package = package_of(code);
        let statements = cached!(r"(?s)\bimport\b[^;\n{]*(?:\{[^}]*\})?[^;\n]*");
        for statement in statements.find_iter(code) {
            for m in cached!(r"[\w$]+(?:\.[\w$]+)*(?:\.\*)?").find_iter(statement.as_str()) {
                let path = m.as_str();
                self.imports
                    .insert(path.rsplit('.').next().unwrap_or(path).to_string());
                self.imports.insert(path.to_string());
            }
        }
        // `tag: String`, `String tag,`, `(tag) =>`, `tag =>` and `function Row({ tag })`.
        let typed = cached!(r"(?:\b(\w+)\s+)?\b([A-Za-z_$][\w$]*)\??\s*:\s*[A-Za-z(\[{]");
        for m in typed.captures_iter(code) {
            let keyword = m.get(1).map_or("", |k| k.as_str());
            if !matches!(keyword, "val" | "var" | "let" | "const") && names.contains(&m[2]) {
                self.parameters.insert(m[2].to_string());
            }
        }
        let lists = cached!(
            r"\bfunction\b[^(){}]*\(([^()]*)\)|\(([^()]*)\)\s*=>|\b([\w$]+)\s*=>|\(([^()]*\b(?:String|Key)\??\s+\w+[^()]*)\)\s*(?:async\s*)?\{"
        );
        for m in lists.captures_iter(code) {
            for list in m.iter().skip(1).flatten() {
                for word in cached!(r"[\w$]+").find_iter(list.as_str()) {
                    if names.contains(word.as_str()) {
                        self.parameters.insert(word.as_str().to_string());
                    }
                }
            }
        }
    }
}

struct Constant {
    value: String,
    label: Option<String>,
    family: u8,
    package: String,
    path: String,
    /// Where the constant is visible by its bare name, or `None` for the whole file.
    scope: Option<(usize, usize)>,
}

/// String constants by name, for the names the identifiers use.
struct Constants<'a> {
    by_name: HashMap<String, Vec<Constant>>,
    /// The same by owner, `None` for constants outside any type: a common name can have thousands.
    by_owner: HashMap<(Option<String>, String), Vec<usize>>,
    by_file: HashMap<(String, String), Vec<usize>>,
    users: HashMap<&'a str, &'a FileIds>,
}

impl<'a> Constants<'a> {
    fn of(files: &[SourceFile], read: &'a [(&SourceFile, FileIds)]) -> Constants<'a> {
        let mut result = Constants {
            by_name: HashMap::new(),
            by_owner: HashMap::new(),
            by_file: HashMap::new(),
            users: read
                .iter()
                .map(|(file, ids)| (file.rel_path.as_str(), ids))
                .collect(),
        };
        // `item.id` can only mean a constant of its own file, which saves reading every other one for `id`.
        let mut everywhere: HashSet<&str> = HashSet::new();
        let mut nearby: HashSet<(&str, &str)> = HashSet::new();
        for (file, ids) in read {
            for found in &ids.found {
                let Value::Name(name) = &found.value else {
                    continue;
                };
                let first = name.split('.').next().unwrap_or(name);
                let last = name.rsplit('.').next().unwrap_or(name);
                if ids.parameters.contains(first) {
                    continue;
                }
                nearby.insert((&file.rel_path, last));
                if ids.can_reach(name) {
                    everywhere.insert(last);
                }
            }
        }
        if nearby.is_empty() {
            return result;
        }
        let definition =
            cached!(r#"\b([A-Za-z_$][\w$]*)\s*(?::\s*[\w.<>?]+\s*)?(?:=|:)\s*(?:["'`])"#);
        let found: Vec<Vec<(String, Constant)>> = files
            .par_iter()
            .filter_map(|file| {
                let lang = lang_of(&file.rel_path)?;
                if matches!(lang, Lang::Xml | Lang::Markup | Lang::ObjC) {
                    return None;
                }
                let text = graph::source_text(file);
                let wanted = |m: &regex::Captures| {
                    let name = m.get(1).unwrap().as_str();
                    everywhere.contains(name) || nearby.contains(&(file.rel_path.as_str(), name))
                };
                if !definition.captures_iter(&text).any(|m| wanted(&m)) {
                    return None;
                }
                Some(constants_in(file, lang, &text, definition, wanted))
            })
            .collect();
        for (name, constant) in found.into_iter().flatten() {
            let all = result.by_name.entry(name.clone()).or_default();
            let top = constant.scope.is_none();
            if constant.label.is_some() || top {
                let owner = (constant.label.clone(), name.clone());
                result.by_owner.entry(owner).or_default().push(all.len());
            }
            let file = (constant.path.clone(), name);
            result.by_file.entry(file).or_default().push(all.len());
            all.push(constant);
        }
        result
    }

    /// The one value a name can have where it stands, or `None` when there is none or more than one.
    fn resolve(&self, name: &str, path: &str, at: usize) -> Option<String> {
        let ids = self.users.get(path)?;
        let mut parts = name.rsplit('.');
        let last = parts.next()?;
        let owner = parts.next();
        if ids.parameters.contains(name.split('.').next()?) {
            return None;
        }
        let all = self.by_name.get(last)?;
        let one = |found: Vec<&Constant>| {
            let first = found.first()?.value.clone();
            found.iter().all(|c| c.value == first).then_some(first)
        };
        let near: Vec<&Constant> = self
            .by_file
            .get(&(path.to_string(), last.to_string()))
            .into_iter()
            .flatten()
            .map(|&i| &all[i])
            .filter(|c| match owner {
                Some(owner) => c.label.as_deref() == Some(owner),
                None => c.scope.map_or(true, |(from, to)| from <= at && at <= to),
            })
            .collect();
        if !near.is_empty() {
            return one(near);
        }
        if !ids.can_reach(name) {
            return None;
        }
        let family = family(ids.lang?);
        let far = self
            .by_owner
            .get(&(owner.map(str::to_string), last.to_string()))?
            .iter()
            .map(|&i| &all[i])
            .filter(|c| c.family == family && c.path != path && ids.sees(name, c))
            .collect();
        one(far)
    }
}

impl FileIds {
    /// Whether a name could stand for a constant of another file: `user.id` is a property, `Tags.ID` is not.
    fn can_reach(&self, name: &str) -> bool {
        let first = name.split('.').next().unwrap_or(name);
        let type_name = first.starts_with(|c: char| c.is_uppercase());
        match self.lang {
            Some(Lang::Js) => self.imports.contains(first),
            Some(Lang::Swift | Lang::Dart | Lang::Kotlin | Lang::Java) => {
                type_name || !name.contains('.')
            }
            _ => false,
        }
    }

    /// Whether the name means this constant here. Kotlin and Java have packages; the other languages import by
    /// file or, in Swift, see the whole module.
    fn sees(&self, name: &str, constant: &Constant) -> bool {
        match self.lang {
            Some(Lang::Kotlin | Lang::Java) => {
                let first = name.split('.').next().unwrap_or(name);
                constant.package == self.package
                    || self.imports.contains(first)
                    || self.imports.contains(&format!("{}.*", constant.package))
            }
            _ => true,
        }
    }
}

fn constants_in(
    file: &SourceFile,
    lang: Lang,
    text: &str,
    definition: &Regex,
    wanted: impl Fn(&regex::Captures) -> bool,
) -> Vec<(String, Constant)> {
    let source = Source::of(text, lang);
    let blocks = source.blocks();
    let package = package_of(&source.code);
    let mut constants = Vec::new();
    for m in definition.captures_iter(&source.code) {
        let (whole, name) = (m.get(0).unwrap(), m.get(1).unwrap());
        if !wanted(&m) || source.in_string(name.start()) {
            continue;
        }
        // `name: "x"` is a constant in an object literal, and an argument anywhere else.
        let head = before(&source.code, name.start(), 200);
        let head = head[head.rfind('\n').map_or(0, |i| i + 1)..].trim();
        let declared = cached!(r"\b(?:val|let|const|static|final|case|String)\b").is_match(head);
        let member = lang == Lang::Js && (head.is_empty() || head.ends_with(['{', ',']));
        if !declared && !member {
            continue;
        }
        let Some((value, _)) = literal(&source.code[whole.end() - 1..]) else {
            continue;
        };
        let around: Vec<&Block> = blocks
            .iter()
            .filter(|b| b.start < name.start() && name.start() < b.end)
            .collect();
        let label = around.iter().rev().find_map(|b| b.label.clone());
        // What a companion object holds is visible in the class around it.
        let scope = around
            .iter()
            .rev()
            .find(|b| b.label.is_some() || !is_companion(&source.code, b.start))
            .map(|b| (b.start, b.end));
        constants.push((
            name.as_str().to_string(),
            Constant {
                value,
                label,
                family: family(lang),
                package: package.clone(),
                path: file.rel_path.clone(),
                scope,
            },
        ));
    }
    constants
}

fn is_companion(code: &str, brace: usize) -> bool {
    before(code, brace, 200)
        .trim_end()
        .ends_with("companion object")
}
