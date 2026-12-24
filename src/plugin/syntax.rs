//! A script as a tree: what the node editor shows of an Idyll script, and how an edit made
//! there goes back into the script's text.
//!
//! The text stays the one truth. Idyll reads a script into a tree that loses nothing
//! (`idyll tree`, which writes it as indented text: a node a line, its kind, and for a token
//! its text, quoted): every token is a leaf with its text, whitespace, comments and the
//! layout's own tokens (which have no text) among them, so the leaves in order are the file
//! again, byte for byte. Where each node is in the file is worked out here, from the leaves'
//! texts. A box in the editor is a node of that tree; changing it is replacing its span of
//! the text and reading the text again, so an edit in either place is the same edit.
//!
//! Each declaration at the top is given an id here, made from its name (`value:main`,
//! `type:Shape`, `use:Std.Ffi as Ffi`), the same from one reading to the next however the
//! rest of the file changes, so the editor keeps its boxes where they were:
//!
//! - a definition's signature and its equations share `value:<name>`, with the roles
//!   `signature` and `definition` (an operator's name is in parentheses, `value:(<+>)`);
//! - a data type or a record is `type:<Name>`, each of its constructors
//!   `type:<Name>/<Constructor>` and each of a record's fields `type:<Name>/<field>`;
//! - an effect is `effect:<Name>`, each of its operations `effect:<Name>/<op>`; a trait
//!   `trait:<Name>`, each of its methods `trait:<Name>/<method>`; an instance
//!   `instance:<its name, or its head>`; a fixity `fixity:<its operators>`;
//! - a `use` is `use:` and what it says after `use`;
//! - the declarations of a module written inside the file are found as those at the top
//!   are, their names under the module's (`value:Inner.f`);
//! - a second of one name (an error, as Idyll has it, but a file being written has them) is
//!   `#2` after it (`value:f#2`), a third `#3`.

use std::{collections::HashMap, path::Path};

/// The format this reads: what `idyll tree` writes of a file.
pub const FORMAT: &str = "idyll tree";

/// A node of a script's tree: a rule of the grammar with the nodes it is made of, or a token
/// with its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// The grammar rule's name (`DataDecl`), or the token's (`LowerIdent`, `Whitespace`).
    pub kind: String,
    /// Where it is in the file: byte offsets, the end not included.
    pub span: (usize, usize),
    /// A token's text; nothing for a rule.
    pub text: Option<String>,
    /// Whether it is whitespace, a comment, or a token the layout put in (with no text).
    pub trivia: bool,
    /// A declaration's id, which outlasts edits elsewhere in the file.
    pub id: Option<String>,
    /// `definition` or `signature`, for a declaration.
    pub role: Option<String>,
    pub children: Vec<Node>,
}

/// A problem the reading found, where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxError {
    pub span: (usize, usize),
    pub message: String,
}

/// A script read as a tree.
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxTree {
    pub file: String,
    pub bytes: usize,
    pub errors: Vec<SyntaxError>,
    pub tree: Node,
}

/// One declaration at the top of a script: a box of its own in the editor.
#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    pub id: String,
    pub role: String,
    pub span: (usize, usize),
}

/// Deepest a tree is read: a file nested deeper than this is not a script anyone wrote.
const DEEPEST: usize = 1024;

impl SyntaxTree {
    /// Reads what `idyll tree` says of one file (the `== <file>` line it starts with, what
    /// the parser found wrong, a line each, and the tree), as the tree of the script `file`,
    /// with its declarations' ids.
    pub fn from_tree_text(file: &str, said: &str) -> Result<Self, String> {
        let mut lines = said.lines().peekable();
        if lines.peek().is_some_and(|line| line.starts_with("== ")) {
            lines.next();
        }
        let mut errors = Vec::new();
        let mut stack: Vec<Node> = Vec::new();
        let mut root: Option<Node> = None;
        let mut at = 0usize;
        // A node done: under the one above it, or the root.
        let finish = |stack: &mut Vec<Node>, root: &mut Option<Node>, at: usize| {
            let mut done = stack.pop().expect("a node to finish");
            done.span.1 = at;
            match stack.last_mut() {
                Some(parent) => parent.children.push(done),
                None => *root = Some(done),
            }
        };
        for line in lines {
            if line.is_empty() {
                continue;
            }
            if root.is_none() && stack.is_empty() {
                if let Some(why) = line.strip_prefix("(could not read it: ") {
                    return Err(format!("Idyll could not read {file}: {}", why.strip_suffix(')').unwrap_or(why)));
                }
                if let Some(error) = line.strip_prefix("error at ") {
                    let (place, message) = error.split_once(": ").ok_or_else(|| format!("an error Idyll gave is not `error at <byte>: <what>`: {line}"))?;
                    let place: usize = place.parse().map_err(|_| format!("an error Idyll gave is at no byte: {line}"))?;
                    errors.push(SyntaxError { span: (place, place), message: message.to_owned() });
                    continue;
                }
            }
            let written = line.trim_start_matches(' ');
            let indent = line.len() - written.len();
            if indent % 2 != 0 {
                return Err(format!("a line of the tree is set {indent} spaces in, not a level's two: {line}"));
            }
            let depth = indent / 2;
            if depth > DEEPEST {
                return Err(format!("the tree is deeper than {DEEPEST}"));
            }
            if depth > stack.len() {
                return Err(format!("a line of the tree is under nothing: {line}"));
            }
            // What this line is under is the node a level up: those as deep or deeper are done.
            while stack.len() > depth {
                finish(&mut stack, &mut root, at);
            }
            if root.is_some() {
                return Err(format!("the tree has more than one root: {line}"));
            }
            if stack.last().is_some_and(|parent| parent.text.is_some()) {
                return Err(format!("a token has something under it: {line}"));
            }
            let (kind, text) = match written.split_once(' ') {
                Some((kind, quoted)) => (kind, Some(unquoted(quoted).ok_or_else(|| format!("a token's text is not quoted as Idyll quotes it: {line}"))?)),
                None => (written, None),
            };
            if kind.is_empty() || !kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(format!("the tree has a node of no kind: {line}"));
            }
            let start = at;
            if let Some(text) = &text {
                at += text.len();
            }
            let trivia = matches!(kind, "Whitespace" | "Comment") || text.as_deref() == Some("");
            stack.push(Node { kind: kind.to_owned(), span: (start, at), text, trivia, id: None, role: None, children: Vec::new() });
        }
        while !stack.is_empty() {
            finish(&mut stack, &mut root, at);
        }
        let mut tree = root.ok_or_else(|| format!("Idyll gave no tree of {file}"))?;
        declare(&mut tree);
        // An error is where the token it is about is.
        for error in &mut errors {
            if let Some(leaf) = leaf_at(&tree, error.span.0) {
                error.span = leaf.span;
            }
        }
        Ok(Self { file: file.to_owned(), bytes: at, errors, tree })
    }

    /// The file again, from the tree's leaves.
    pub fn text(&self) -> String {
        let mut text = String::with_capacity(self.bytes);
        let mut stack = vec![&self.tree];
        while let Some(node) = stack.pop() {
            if let Some(leaf) = &node.text {
                text.push_str(leaf);
            }
            stack.extend(node.children.iter().rev());
        }
        text
    }

    /// Whether this is the tree of `source`: its leaves are the text, byte for byte, and
    /// each node's span is where its leaves are. Edits are only made through a tree that is.
    pub fn is_of(&self, source: &str) -> bool {
        fn spans_hold(node: &Node, at: &mut usize, source: &str) -> bool {
            if node.span.0 != *at && !(node.children.is_empty() && node.text.is_none()) {
                return false;
            }
            if let Some(text) = &node.text {
                if source.get(*at..*at + text.len()) != Some(text.as_str()) || node.span != (*at, *at + text.len()) {
                    return false;
                }
                *at += text.len();
                return true;
            }
            node.children.iter().all(|child| spans_hold(child, at, source)) && node.span.1 == *at
        }
        let mut at = 0;
        spans_hold(&self.tree, &mut at, source) && at == source.len()
    }

    /// The declarations at the top of the script, in order.
    pub fn declarations(&self) -> Vec<Declaration> {
        let mut found = Vec::new();
        let mut stack = vec![&self.tree];
        while let Some(node) = stack.pop() {
            match &node.id {
                Some(id) => found.push(Declaration { id: id.clone(), role: node.role.clone().unwrap_or_default(), span: node.span }),
                // Declarations are found at the top, or within a module at the top: not
                // looked for inside one.
                None => stack.extend(node.children.iter().rev()),
            }
        }
        found
    }

    /// The node at a declaration's id (its first equation, where it has a signature too); a
    /// constructor, a field, an operation or a method by its own (`type:Shape/Circle`).
    pub fn declaration(&self, id: &str) -> Option<&Node> {
        let mut found = None;
        let mut stack = vec![&self.tree];
        while let Some(node) = stack.pop() {
            if node.id.as_deref() == Some(id) {
                if node.role.as_deref() != Some("signature") {
                    return Some(node);
                }
                found = found.or(Some(node));
                continue;
            }
            stack.extend(node.children.iter().rev());
        }
        found
    }
}

/// `quoted`'s text, as Idyll quotes a token's: in double quotes, with `\\`, `\"`, `\'`, `\n`,
/// `\r`, `\t`, `\0` and `\u{…}` for what isn't written as itself. Nothing if it isn't so.
fn unquoted(quoted: &str) -> Option<String> {
    let inner = quoted.strip_prefix('"')?.strip_suffix('"')?;
    let mut text = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => text.push(match chars.next()? {
                '\\' => '\\',
                '"' => '"',
                '\'' => '\'',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '0' => '\0',
                'u' => {
                    if chars.next()? != '{' {
                        return None;
                    }
                    let mut hex = String::new();
                    loop {
                        match chars.next()? {
                            '}' => break,
                            digit if digit.is_ascii_hexdigit() && hex.len() < 6 => hex.push(digit),
                            _ => return None,
                        }
                    }
                    char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?
                }
                _ => return None,
            }),
            // A quote not escaped ends the text: there is nothing after it.
            '"' => return None,
            c => text.push(c),
        }
    }
    Some(text)
}

/// The leaf that starts at a byte, other than the layout's (which have no text), if any.
fn leaf_at(tree: &Node, at: usize) -> Option<&Node> {
    let mut stack = vec![tree];
    while let Some(node) = stack.pop() {
        if node.span.0 > at || node.span.1 < at {
            continue;
        }
        if node.text.as_deref().is_some_and(|text| !text.is_empty()) && node.span.0 == at {
            return Some(node);
        }
        stack.extend(node.children.iter().rev());
    }
    None
}

// --- declarations ---------------------------------------------------------------------------

/// The ids given so far, and what was given last: for telling a definition's next equation
/// from a second definition of its name.
#[derive(Default)]
struct Names {
    /// How many of each id there have been.
    seen: HashMap<String, usize>,
    /// Each value's latest declaration, and whether it has an equation yet.
    open: HashMap<String, (String, bool)>,
    /// The id of the item before, if it had one.
    last: Option<String>,
}

impl Names {
    /// A new declaration's id, from `base` (`type:Shape`): `#2` after it for a second.
    fn fresh(&mut self, base: &str) -> String {
        let count = self.seen.entry(base.to_owned()).or_insert(0);
        *count += 1;
        match *count {
            1 => base.to_owned(),
            n => format!("{base}#{n}"),
        }
    }

    /// A value's id, for its signature or an equation: an equation goes with the
    /// declaration of its name that has none yet, or with the item just before (its other
    /// equations); anything else is a declaration of its own.
    fn value(&mut self, base: &str, definition: bool) -> String {
        if definition {
            if let Some((id, defined)) = self.open.get_mut(base) {
                if !*defined || self.last.as_deref() == Some(id.as_str()) {
                    *defined = true;
                    return id.clone();
                }
            }
        }
        let id = self.fresh(base);
        self.open.insert(base.to_owned(), (id.clone(), definition));
        id
    }
}

/// Gives the declarations of a file (the items of its top, and of the modules there) their
/// ids and roles.
fn declare(file: &mut Node) {
    declare_items(&mut file.children, "", &mut Names::default());
}

fn declare_items(items: &mut [Node], within: &str, names: &mut Names) {
    for item in items {
        if item.kind != "Item" {
            if !item.trivia && !matches!(item.kind.as_str(), "LaidSemi" | "WrittenSemi") {
                names.last = None;
            }
            continue;
        }
        let Some(body) = item.children.iter_mut().rev().find(|child| !child.trivia && child.kind != "AttrLine") else { continue };
        let (id, role) = match body.kind.as_str() {
            "ModuleDecl" => {
                let module = format!("{within}{}.", token(body, "UpperIdent").unwrap_or_default());
                declare_items(&mut body.children, &module, names);
                names.last = None;
                continue;
            }
            "DataDecl" | "RecordDecl" => {
                let id = names.fresh(&format!("type:{within}{}", token(body, "UpperIdent").unwrap_or_default()));
                declare_members(body, &id, &["Ctor", "CtorSig", "FieldDecl"]);
                (id, "definition")
            }
            "EffectDecl" => {
                let id = names.fresh(&format!("effect:{within}{}", token(body, "UpperIdent").unwrap_or_default()));
                declare_members(body, &id, &["OpSig"]);
                (id, "definition")
            }
            "TraitDecl" => {
                let named = first(body, &["Op"]).and_then(trait_name).unwrap_or_default();
                let id = names.fresh(&format!("trait:{within}{named}"));
                // Its methods: each signature and default, by its name.
                let mut methods = Names::default();
                for line in body.children.iter_mut().filter(|child| child.kind == "Line") {
                    if let Some((name, role)) = line_declares(line) {
                        line.id = Some(methods.value(&format!("{id}/{name}"), role == "definition"));
                        line.role = Some(role.to_owned());
                        methods.last.clone_from(&line.id);
                    }
                }
                (id, "definition")
            }
            "InstanceDecl" => {
                let named = first(body, &["InstanceName"]).and_then(|name| token(name, "LowerIdent"));
                let head = || first(body, &["Op", "Lam", "LetE", "CaseE", "IfE", "HandleE"]).map(spelled).unwrap_or_default();
                (names.fresh(&format!("instance:{within}{}", named.unwrap_or_else(head))), "definition")
            }
            "UseDecl" => {
                let said = spelled(body);
                (names.fresh(&format!("use:{within}{}", said.strip_prefix("use ").unwrap_or(&said))), "definition")
            }
            "FixityDecl" => {
                let ops: Vec<String> = body.children.iter().filter(|child| matches!(child.kind.as_str(), "BareOp" | "ParenOp")).map(spelled).collect();
                (names.fresh(&format!("fixity:{within}{}", ops.join(", "))), "definition")
            }
            "Line" => match line_declares(body) {
                Some((name, role)) => (names.value(&format!("value:{within}{name}"), role == "definition"), role),
                // The program's expression.
                None => {
                    names.last = None;
                    continue;
                }
            },
            _ => {
                names.last = None;
                continue;
            }
        };
        names.last = Some(id.clone());
        item.id = Some(id);
        item.role = Some(role.to_owned());
    }
}

/// Gives each of a declaration's members of the kinds `kinds` (its constructors, fields or
/// operations), under it, the id `<owner>/<name>`.
fn declare_members(owner: &mut Node, id: &str, kinds: &[&str]) {
    let mut names = Names::default();
    let mut stack: Vec<&mut Node> = owner.children.iter_mut().rev().collect();
    while let Some(node) = stack.pop() {
        if kinds.contains(&node.kind.as_str()) {
            let name = match node.kind.as_str() {
                "FieldDecl" | "OpSig" => token(node, "LowerIdent"),
                _ => first(node, &["PlainCtor", "ParenCtor"]).map(|name| match name.kind.as_str() {
                    "ParenCtor" => format!("({})", name.children.iter().filter(|leaf| !leaf.trivia && !matches!(leaf.kind.as_str(), "LParen" | "RParen")).filter_map(|leaf| leaf.text.as_deref()).collect::<String>()),
                    _ => token(name, "UpperIdent").unwrap_or_default(),
                }),
            };
            if let Some(name) = name.filter(|name| !name.is_empty()) {
                node.id = Some(names.fresh(&format!("{id}/{name}")));
                node.role = Some("definition".to_owned());
            }
            continue;
        }
        stack.extend(node.children.iter_mut().rev());
    }
}

/// What a line (an item's, a `let`'s, a `where`'s, a trait's or an instance's) declares: the
/// name it gives a value (`f`, an operator's `(<+>)`) and whether it is its `signature` or a
/// `definition` (an equation); nothing for an expression.
pub fn line_declares(line: &Node) -> Option<(String, &'static str)> {
    let equation = line.children.iter().any(|child| matches!(child.kind.as_str(), "Plain" | "Guards"));
    let lhs = line.children.iter().find(|child| !child.trivia)?;
    if lhs.kind != "Op" {
        return None;
    }
    let chain = first(lhs, &["Chain"])?;
    let annotated = first(lhs, &["Annot"]).is_some();
    if equation {
        return defined_name(chain).map(|name| (name, "definition"));
    }
    let apps: Vec<&Node> = chain.children.iter().filter(|child| !child.trivia).collect();
    let atoms = |app: &Node| app.children.iter().filter(|child| !child.trivia).count();
    if annotated {
        return (apps.len() == 1 && atoms(apps[0]) == 1).then(|| defined_name(chain)).flatten().map(|name| (name, "signature"));
    }
    // `f Nil impossible`: an equation with nothing to say.
    let last = apps.last().and_then(|app| app.children.iter().rev().find(|child| !child.trivia));
    if last.is_some_and(|atom| atom.kind == "Name" && token(atom, "LowerIdent").as_deref() == Some("impossible")) {
        return defined_name(chain).map(|name| (name, "definition"));
    }
    None
}

/// The name an equation's or a signature's left-hand side defines: its first name, or the
/// operator it is written with (`a <+> b`, `(<+>) : …`), in parentheses.
fn defined_name(chain: &Node) -> Option<String> {
    let operator = |leaf: &Node| -> Option<String> {
        let text = leaf.text.as_deref()?;
        match leaf.kind.as_str() {
            "OpIdent" | "ConOpIdent" => Some(format!("({text})")),
            "BacktickIdent" => Some(text.trim_matches('`').to_owned()),
            _ => None,
        }
    };
    if let Some(link) = first(chain, &["Link"]) {
        return link.children.iter().find(|child| !child.trivia).and_then(operator);
    }
    let atom = first(chain, &["App"])?.children.iter().find(|child| !child.trivia)?;
    match atom.kind.as_str() {
        // A value named with a capital is a type given a name (`Pair : Type`, `Pair = (Int,
        // Int)`): Idyll's checker knows it as `value:Pair`, so it is declared as one here.
        "Name" => token(atom, "LowerIdent").or_else(|| token(atom, "UpperIdent")),
        "OpName" => atom.children.iter().find(|child| !child.trivia && child.kind != "LParen").and_then(operator),
        _ => None,
    }
}

/// A trait's name, from its head (`Show a`, `Eq a => Ord (a : Type)`).
fn trait_name(head: &Node) -> Option<String> {
    let head = match first(head, &["Constraint"]) {
        Some(constraint) => first(constraint, &["Op"])?,
        None => head,
    };
    let app = first(first(head, &["Chain"])?, &["App"])?;
    token(app.children.iter().find(|child| !child.trivia)?, "UpperIdent")
}

/// The first child of a node of one of `kinds`.
fn first<'a>(node: &'a Node, kinds: &[&str]) -> Option<&'a Node> {
    node.children.iter().find(|child| kinds.contains(&child.kind.as_str()))
}

/// The text of the first leaf of a kind straight under a node.
fn token(node: &Node, kind: &str) -> Option<String> {
    node.children.iter().find(|child| child.kind == kind).and_then(|child| child.text.clone())
}

/// What a node says, its tokens a space apart (but none inside brackets, or before a
/// comma): `Std.Ffi as Ffi (call, Ptr)`.
fn spelled(node: &Node) -> String {
    let mut said = String::new();
    let mut stack = vec![node];
    while let Some(node) = stack.pop() {
        stack.extend(node.children.iter().rev());
        let Some(text) = node.text.as_deref().filter(|_| !node.trivia) else { continue };
        let tight = said.is_empty() || said.ends_with(['(', '[', '{']) || matches!(text, ")" | "]" | "}" | ",");
        if !tight {
            said.push(' ');
        }
        said.push_str(text);
    }
    said
}

// --- reading with Idyll -------------------------------------------------------------------

/// Reads a script as a tree with Idyll (`idyll tree`); an error saying why if it can't. A
/// script with mistakes in it is still read: they are in the tree's `errors`, and its nodes
/// are there round them.
pub fn read_script(path: &Path) -> Result<SyntaxTree, String> {
    let source = std::fs::read_to_string(path).map_err(|err| format!("can't read {}: {err}", path.display()))?;
    tree_of(path, &path.display().to_string(), &source)
}

/// Reads text not saved yet (what is in an editor) as the tree of the script `name`.
pub fn read_text(name: &str, text: &str) -> Result<SyntaxTree, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    // Idyll reads files only: the text is written to one of this user's own, taken away once
    // it has been read.
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let folder = crate::private_temp::private_temp("mira-script-trees").map_err(|err| format!("no folder to read {name} in: {err}"))?;
    let file = folder.join(format!("{}-{}.idl", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&file, text).map_err(|err| format!("can't write {name} out to be read: {err}"))?;
    let read = tree_of(&file, name, text);
    let _ = std::fs::remove_file(&file);
    read
}

/// The Idyll scripts are read with: the one they are built with.
pub(crate) fn idyll() -> std::path::PathBuf {
    super::scripts::idyll()
}

/// The longest Idyll is given to read a script as a tree.
const LONGEST_READ: std::time::Duration = std::time::Duration::from_secs(90);

/// The tree Idyll reads in the file `path`, whose text is `source`, as the script `name`:
/// refused unless its leaves are `source`, byte for byte.
fn tree_of(path: &Path, name: &str, source: &str) -> Result<SyntaxTree, String> {
    let output = output_within(std::process::Command::new(idyll()).arg("tree").arg(path), None, LONGEST_READ)?;
    if !output.status.success() {
        return Err(format!("Idyll didn't read {name} as a tree: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    let tree = SyntaxTree::from_tree_text(name, &String::from_utf8_lossy(&output.stdout))?;
    if !tree.is_of(source) {
        return Err(format!("the tree Idyll read of {name} is not its text"));
    }
    Ok(tree)
}

/// What a program, run as `command` (given `input` on standard input, if any), writes once
/// it has finished; stopped, and an error, if it hasn't within `limit`.
pub(crate) fn output_within(command: &mut std::process::Command, input: Option<&str>, limit: std::time::Duration) -> Result<std::process::Output, String> {
    use std::io::{Read, Write};
    use std::process::Stdio;
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("can't run {program}: {err}"))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        // Written beside the reading, so that a large text can't stall on a full pipe.
        let text = text.to_owned();
        std::thread::spawn(move || {
            let _ = stdin.write_all(text.as_bytes());
        });
    }
    // Read beside the waiting, so that a full pipe can't stall it.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut said = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut said);
            }
            said
        })
    };
    let stdout = drain(child.stdout.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let stderr = drain(child.stderr.take().map(|pipe| Box::new(pipe) as Box<dyn Read + Send>));
    let began = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if began.elapsed() < limit => std::thread::sleep(std::time::Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} didn't finish within {} s, and was stopped", limit.as_secs()));
            }
            Err(err) => return Err(format!("{program} stopped: {err}")),
        }
    };
    Ok(std::process::Output { status, stdout: stdout.join().unwrap_or_default(), stderr: stderr.join().unwrap_or_default() })
}

/// `source` with the bytes of `span` replaced by `with`: an edit made in the editor, made to
/// the text. Refused for a span that isn't within the text, or cuts a character in two.
pub fn splice(source: &str, span: (usize, usize), with: &str) -> Result<String, String> {
    let (start, end) = span;
    if start > end || end > source.len() || !source.is_char_boundary(start) || !source.is_char_boundary(end) {
        return Err(format!("{start}..{end} is not a place in the script's {} bytes", source.len()));
    }
    let mut edited = String::with_capacity(source.len() - (end - start) + with.len());
    edited.push_str(&source[..start]);
    edited.push_str(with);
    edited.push_str(&source[end..]);
    Ok(edited)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `-- greeting`, `main = 1234567`, a line each, as `idyll tree` gives it.
    const GREETING: &str = r#"== src/Main.idl
File
  VLBrace ""
  Comment "-- greeting"
  Whitespace "\n"
  LaidSemi
    VSemi ""
  Item
    Line
      Op
        Chain
          App
            Name
              LowerIdent "main"
      Whitespace " "
      Plain
        Equals "="
        Whitespace " "
        Op
          Chain
            App
              Number
                Decimal "1234567"
  VRBrace ""
  Whitespace "\n"
"#;
    const SOURCE: &str = "-- greeting\nmain = 1234567\n";

    #[test]
    fn a_script_is_read_as_a_tree_that_loses_nothing() {
        let tree = SyntaxTree::from_tree_text("src/Main.idl", GREETING).unwrap();
        assert_eq!(tree.text(), SOURCE);
        assert!(tree.is_of(SOURCE));
        assert_eq!(tree.bytes, SOURCE.len());
        assert!(tree.errors.is_empty());
        assert!(!tree.is_of("-- greeting\nmain = 7654321\n"), "another text");
        assert!(!tree.is_of(&SOURCE[..25]), "a shorter one");
        assert_eq!(tree.declarations(), vec![Declaration { id: "value:main".into(), role: "definition".into(), span: (12, 26) }]);
        assert_eq!(tree.declaration("value:main").map(|node| node.kind.as_str()), Some("Item"));
        // Whitespace, comments and the layout's own tokens are trivia; nothing else is.
        let leaves: Vec<(&str, bool)> = {
            let mut found = Vec::new();
            let mut stack = vec![&tree.tree];
            while let Some(node) = stack.pop() {
                if node.text.is_some() {
                    found.push((node.kind.as_str(), node.trivia));
                }
                stack.extend(node.children.iter().rev());
            }
            found
        };
        assert_eq!(leaves.iter().filter(|(_, trivia)| *trivia).count(), 8);
        assert!(leaves.contains(&("LowerIdent", false)) && leaves.contains(&("VSemi", true)));
    }

    /// An edit to a box is an edit to the text at the box's span; nothing else changes.
    #[test]
    fn an_edit_in_the_editor_is_an_edit_to_the_text() {
        let tree = SyntaxTree::from_tree_text("src/Main.idl", GREETING).unwrap();
        let line = &tree.declaration("value:main").unwrap().children[0];
        let number = &line.children[2].children[2];
        assert_eq!(number.kind, "Op");
        let edited = splice(SOURCE, number.span, "7").unwrap();
        assert_eq!(edited, "-- greeting\nmain = 7\n");
        assert!(splice(SOURCE, (20, 40), "x").is_err());
        assert!(splice(SOURCE, (5, 4), "x").is_err());
        assert!(splice("é", (1, 2), "x").is_err(), "cuts a character in two");
    }

    /// Token texts come quoted as Idyll quotes them, and are read back to the byte.
    #[test]
    fn quoted_texts_are_read_back_as_written() {
        assert_eq!(unquoted(r#""a\"b\\c\n\t\r\0'\'""#).as_deref(), Some("a\"b\\c\n\t\r\0''"));
        assert_eq!(unquoted(r#""\u{1}\u{7f}\u{301}é😀\u{e0001}""#).as_deref(), Some("\u{1}\u{7f}\u{301}é😀\u{e0001}"));
        assert_eq!(unquoted(r#""""#).as_deref(), Some(""));
        for wrong in [r#""a"#, r#"a""#, r#""a"b""#, r#""\q""#, r#""\u{}""#, r#""\u{110000}""#, r#""\u{d800}""#, r#""\u{1234567}""#, r#""\u12""#, r#""\""#] {
            assert_eq!(unquoted(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_tree_not_whole_or_not_as_idyll_writes_one_is_refused() {
        assert!(SyntaxTree::from_tree_text("x", "").is_err(), "no tree");
        assert!(SyntaxTree::from_tree_text("x", "== x\n(could not read it: No such file or directory (os error 2))\n").unwrap_err().contains("No such file"));
        assert!(SyntaxTree::from_tree_text("x", &GREETING.replace("    Line", "     Line")).is_err(), "set in by an odd number");
        assert!(SyntaxTree::from_tree_text("x", &GREETING.replace("  Item\n", "  Item\n      Item\n")).is_err(), "under nothing");
        assert!(SyntaxTree::from_tree_text("x", &format!("{GREETING}File\n")).is_err(), "two roots");
        assert!(SyntaxTree::from_tree_text("x", &GREETING.replace("Equals \"=\"", "Equals \"=\"\n          Name")).is_err(), "under a token");
        assert!(SyntaxTree::from_tree_text("x", &GREETING.replace("\"main\"", "main")).is_err(), "not quoted");
        // Nested without end.
        let deep = |levels: usize| (0..levels).map(|depth| format!("{}A\n", "  ".repeat(depth))).collect::<String>();
        assert!(SyntaxTree::from_tree_text("x", &deep(1100)).is_err());
        assert!(SyntaxTree::from_tree_text("x", &deep(600)).is_ok());
    }

    /// What the parser found wrong is read, each where the token it is about is.
    #[test]
    fn mistakes_are_read_where_they_are() {
        let said = "== x\nerror at 4: expected Term\nerror at 99: past the end\nFile\n  VLBrace \"\"\n  Item\n    Line\n      Op\n        Chain\n          App\n            Name\n              LowerIdent \"x\"\n      Whitespace \" \"\n      Plain\n        Equals \"=\"\n  Whitespace \" \"\n  ErrorNode\n    RParen \")\"\n  VRBrace \"\"\n";
        let tree = SyntaxTree::from_tree_text("x", said).unwrap();
        assert!(tree.is_of("x = )"));
        assert_eq!(tree.errors, [SyntaxError { span: (4, 5), message: "expected Term".into() }, SyntaxError { span: (99, 99), message: "past the end".into() }]);
    }

    /// The tree of a script written here, as the real Idyll reads it.
    fn written(text: &str) -> SyntaxTree {
        let tree = read_text("Written.idl", text).unwrap();
        assert!(tree.errors.is_empty(), "{:?}", tree.errors);
        assert!(tree.is_of(text));
        tree
    }

    /// Whether there is an Idyll to run; told, and failed, if one is required and isn't.
    fn have_idyll() -> bool {
        if std::process::Command::new(idyll()).arg("--version").output().is_ok() {
            return true;
        }
        assert!(std::env::var("MIRA_REQUIRE_IDYLL").as_deref() != Ok("1"), "Idyll is required but could not be run");
        eprintln!("skipped: Idyll is not here, so real trees were not read");
        false
    }

    fn ids(tree: &SyntaxTree) -> Vec<(String, String)> {
        tree.declarations().into_iter().map(|declaration| (declaration.id, declaration.role)).collect()
    }

    /// A signature and its equations share an id; the first equation is the declaration's
    /// node. A second definition of one name is `#2`.
    #[test]
    fn a_signature_and_its_equations_are_one_declaration() {
        if !have_idyll() {
            return;
        }
        let text = "-- hi\n@pub\nf : Int -> Int\nf 0 = 1\nf n = n\n\ng = f 2\n\nf x = x\n";
        let tree = written(text);
        let pairs = |list: &[(&str, &str)]| list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        assert_eq!(ids(&tree), pairs(&[("value:f", "signature"), ("value:f", "definition"), ("value:f", "definition"), ("value:g", "definition"), ("value:f#2", "definition")]));
        let first = tree.declaration("value:f").unwrap();
        assert_eq!(&text[first.span.0..first.span.1], "f 0 = 1");
        let signature = tree.declarations()[0].span;
        assert_eq!(&text[signature.0..signature.1], "@pub\nf : Int -> Int", "its attribute with it");
    }

    /// Every kind of declaration Idyll has, with its id; constructors, fields, operations and
    /// methods found by theirs, under their declaration's.
    #[test]
    fn every_kind_of_declaration_has_its_id() {
        if !have_idyll() {
            return;
        }
        let text = concat!(
            "use Std.Ffi as Ffi (call, Ptr)\n",
            "infixl 6 <+>, <:>\n",
            "data Shape = Circle Float | Square Float\n",
            "data Vec : Int -> Type where\n  VNil : Vec 0\n  (:>) : Int -> Vec 0\n",
            "record Point = { x : Int, y : Int }\n",
            "effect Log where\n  log : String -> ()\n",
            "trait Show a where\n  show : a -> String\n  show x = \"?\"\n",
            "instance Show Int where\n  show n = \"n\"\n",
            "instance loud : Show Bool where\n  show b = \"b\"\n",
            "module Inner where\n  g : Int\n  g = 1\n",
            "(<+>) : Int -> Int -> Int\n",
            "a <+> b = a + b\n",
            "one : Int = 1\n",
            "Pair : Type\n",
            "Pair = (Int, Int)\n",
            "v Nil impossible\n",
            "one\n",
        );
        let tree = written(text);
        let found: Vec<String> = ids(&tree).into_iter().map(|(id, role)| format!("{id} {role}")).collect();
        assert_eq!(
            found,
            [
                "use:Std.Ffi as Ffi (call, Ptr) definition",
                "fixity:<+>, <:> definition",
                "type:Shape definition",
                "type:Vec definition",
                "type:Point definition",
                "effect:Log definition",
                "trait:Show definition",
                "instance:Show Int definition",
                "instance:loud definition",
                "value:Inner.g signature",
                "value:Inner.g definition",
                "value:(<+>) signature",
                "value:(<+>) definition",
                "value:one definition",
                "value:Pair signature",
                "value:Pair definition",
                "value:v definition",
            ]
        );
        for (member, text_of) in [("type:Shape/Circle", "Circle Float"), ("type:Vec/(:>)", "(:>) : Int -> Vec 0"), ("type:Point/y", "y : Int"), ("effect:Log/log", "log : String -> ()"), ("trait:Show/show", "show x = \"?\"")] {
            let node = tree.declaration(member).unwrap_or_else(|| panic!("no {member}"));
            assert_eq!(&text[node.span.0..node.span.1], text_of, "{member}");
        }
    }

    /// Every Idyll script mira has (its bindings, and some written here), read as a tree by
    /// the real Idyll: each tree gives back its file to the byte, with no mistakes; each
    /// declaration's id is its own (for its role) and its name is in its text; and the text
    /// read from an editor is the same tree as the file.
    #[test]
    fn every_script_mira_has_reads_as_a_tree_that_gives_it_back() {
        if !have_idyll() {
            return;
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let written = [
            ("Escapes.idl", "-- \"quoted\" \\ and\ttabbed\r\nmain : () -> String\nmain () = \"a\\\"b\\\\c\\n\" ++ \"é😀\u{301}\"\n"),
            ("Shapes.idl", "use Shape.*\n\ndata Shape = Circle Float | Square Float\n\narea : Shape -> Float\narea s = case s of\n  Circle r -> r * r\n  Square w -> w\n"),
        ];
        let mut scripts: Vec<(String, String)> = vec![("bindings/idyll/src/Lib.idl".into(), std::fs::read_to_string(root.join("bindings/idyll/src/Lib.idl")).unwrap())];
        let folder = std::env::temp_dir().join(format!("mira-syntax-scripts-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, text) in written {
            std::fs::write(folder.join(name), text).unwrap();
            scripts.push((folder.join(name).display().to_string(), text.to_owned()));
        }
        for (script, source) in &scripts {
            let tree = read_script(Path::new(script)).unwrap_or_else(|err| panic!("{script}: {err}"));
            assert!(tree.errors.is_empty(), "{script}: {:?}", tree.errors.first());
            assert_eq!(tree.bytes, source.len(), "{script}");
            assert!(tree.is_of(source), "{script}: the tree doesn't give the file back");
            let declarations = tree.declarations();
            assert!(!declarations.is_empty(), "{script}: no declarations");
            let mut seen = std::collections::HashSet::new();
            for declaration in &declarations {
                if declaration.role == "signature" || declaration.id.starts_with("use:") || declaration.id.starts_with("instance:") {
                    assert!(seen.insert((declaration.id.clone(), declaration.role.clone())), "{script}: {} {} twice", declaration.role, declaration.id);
                }
                assert!(tree.declaration(&declaration.id).is_some(), "{script}: {} not found by its id", declaration.id);
                let Some(("value" | "type" | "effect" | "trait", name)) = declaration.id.split_once(':') else { continue };
                let name = name.split('#').next().unwrap_or(name).rsplit('.').next().unwrap_or(name);
                let (from, to) = declaration.span;
                assert!(source.get(from..to).is_some_and(|text| text.contains(name.trim_matches(['(', ')']))), "{script}: {} not in its own text", declaration.id);
            }
            // As an editor has it, not yet saved.
            let typed = read_text(script, source).unwrap_or_else(|err| panic!("{script} as typed: {err}"));
            assert!(typed.is_of(source), "{script} as typed");
            assert_eq!(typed.declarations(), declarations, "{script}");
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A script with a mistake in it is still read, round the mistake, which is said where
    /// it is.
    #[test]
    fn a_script_with_a_mistake_is_read_round_it() {
        if !have_idyll() {
            return;
        }
        let text = "-- éé\nf = 1\ng = )\nh = f\n";
        let tree = read_text("Wrong.idl", text).unwrap();
        assert!(tree.is_of(text));
        let error = tree.errors.first().expect("a mistake");
        assert_eq!(&text[error.span.0..error.span.1], ")", "{:?}", tree.errors);
        assert!(ids(&tree).iter().any(|(id, _)| id == "value:f") && ids(&tree).iter().any(|(id, _)| id == "value:h"), "{:?}", ids(&tree));
        // A file not there is said to be.
        assert!(read_script(Path::new("/no/such/Script.idl")).is_err());
    }

    /// A program that never finishes is stopped, and said to have been, within its time.
    #[test]
    fn a_reading_that_never_ends_is_stopped() {
        let mut hang = match cfg!(windows) {
            true => {
                let mut ping = std::process::Command::new("ping");
                ping.args(["-n", "60", "127.0.0.1"]);
                ping
            }
            false => {
                let mut sleep = std::process::Command::new("sleep");
                sleep.arg("60");
                sleep
            }
        };
        let began = std::time::Instant::now();
        let err = output_within(&mut hang, None, std::time::Duration::from_secs(1)).unwrap_err();
        assert!(err.contains("didn't finish"), "{err}");
        assert!(began.elapsed() < std::time::Duration::from_secs(10), "{:?}", began.elapsed());
        // And one that does is heard out.
        let mut quick = match cfg!(windows) {
            true => {
                let mut cmd = std::process::Command::new("cmd");
                cmd.args(["/C", "echo said"]);
                cmd
            }
            false => {
                let mut echo = std::process::Command::new("echo");
                echo.arg("said");
                echo
            }
        };
        let output = output_within(&mut quick, None, std::time::Duration::from_secs(30)).unwrap();
        assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("said"));
        // Given text on standard input.
        let mut back = match cfg!(windows) {
            true => {
                let mut findstr = std::process::Command::new("findstr");
                findstr.arg("^");
                findstr
            }
            false => std::process::Command::new("cat"),
        };
        let output = output_within(&mut back, Some("given\n"), std::time::Duration::from_secs(30)).unwrap();
        assert!(String::from_utf8_lossy(&output.stdout).contains("given"), "{output:?}");
    }
}
