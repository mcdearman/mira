//! A script as a tree: what the node editor shows of a Meadow script, and how an edit made
//! there goes back into the script's text.
//!
//! The text stays the one truth. MeadowBoot reads a script into a tree that loses nothing
//! (`meadowboot syntax --json`, format `meadow-syntax/1`): every token is a leaf with its
//! text, whitespace and comments among them, so the leaves in order are the file again, byte
//! for byte. A box in the editor is a node of that tree; changing it is replacing its span of
//! the text and reading the text again, so an edit in either place is the same edit.
//!
//! Each declaration at the top carries an id made from its name (`value:main`,
//! `type:Shape/Circle`), the same from one reading to the next however the rest of the file
//! changes, so the editor keeps its boxes where they were; a definition renamed is one id gone
//! and one come, of the same kind and in the same place.

use std::path::Path;

use crate::reflect::{json, Value};

/// The format this reads.
pub const FORMAT: &str = "meadow-syntax/1";

/// A node of a script's tree: a rule of the grammar with the nodes it is made of, or a token
/// with its text.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// The grammar rule's name (`FunItem`), or the token's (`lower`, `whitespace`).
    pub kind: String,
    /// Where it is in the file: byte offsets, the end not included.
    pub span: (usize, usize),
    /// A token's text; nothing for a rule.
    pub text: Option<String>,
    /// Whether it is whitespace or a comment.
    pub trivia: bool,
    /// A top-level declaration's id, which outlasts edits elsewhere in the file.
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
/// (MeadowBoot's own longest sources nest some 260 deep.)
const DEEPEST: usize = 1024;

/// Room on the stack for reading a tree that deep, on a thread of its own.
const STACK: usize = 64 << 20;

impl SyntaxTree {
    /// Reads MeadowBoot's account of a script (`meadow-syntax/1`).
    pub fn from_json(text: &str) -> Result<Self, String> {
        // A tree is deep, and so is its JSON (each level a node and its list of children):
        // read on a thread with room for it, whichever thread asks.
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("reading a script's tree".to_owned())
                .stack_size(STACK)
                .spawn_scoped(scope, || Self::read(text))
                .map_err(|err| format!("no thread to read the tree on: {err}"))?
                .join()
                .map_err(|_| "reading the tree failed".to_owned())?
        })
    }

    fn read(text: &str) -> Result<Self, String> {
        let value = json::parse_to_depth(text, 2 * DEEPEST + 8).map_err(|err| format!("not JSON: {err:?}"))?;
        let format = value.field("format").and_then(text_of);
        if format != Some(FORMAT) {
            return Err(format!("the tree is in the format {format:?}, and this reads {FORMAT}"));
        }
        let errors = match value.field("errors") {
            Some(Value::List(errors)) => errors
                .iter()
                .map(|error| Ok(SyntaxError { span: span_of(error)?, message: error.field("message").and_then(text_of).unwrap_or_default().to_owned() }))
                .collect::<Result<_, String>>()?,
            _ => Vec::new(),
        };
        let tree = node(value.field("tree").ok_or("the account has no `tree`")?, 0)?;
        Ok(Self {
            file: value.field("file").and_then(text_of).unwrap_or_default().to_owned(),
            bytes: value.field("bytes").and_then(Value::as_f64).map_or(tree.span.1, |n| n as usize),
            errors,
            tree,
        })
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

    /// The node at a declaration's id (its definition, where it has a signature too).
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

/// How the declarations of a script read before an edit are found in it after: each id
/// there before and after is the same declaration; and one gone where one has come, of the
/// same kind and in the same place among the others, is a rename, from the first to the
/// second.
pub fn renames(before: &[Declaration], after: &[Declaration]) -> Vec<(String, String)> {
    let kind = |id: &str| id.split(':').next().unwrap_or_default().to_owned();
    let kept = |id: &str, among: &[Declaration]| among.iter().any(|declaration| declaration.id == id);
    let mut renamed = Vec::new();
    for (place, old) in before.iter().enumerate() {
        if kept(&old.id, after) {
            continue;
        }
        if let Some(new) = after.get(place).filter(|new| !kept(&new.id, before) && kind(&new.id) == kind(&old.id) && new.role == old.role) {
            renamed.push((old.id.clone(), new.id.clone()));
        }
    }
    renamed
}

/// Reads a script as a tree with MeadowBoot (`meadowboot syntax --json`); an error saying
/// why if it can't (a MeadowBoot from before it could). A script with mistakes in it is still
/// read: they are in the tree's `errors`, and its nodes are there round them.
pub fn read_script(path: &Path) -> Result<SyntaxTree, String> {
    syntax(std::process::Command::new(meadowboot()).args(["syntax", "--json"]).arg(path), None, &path.display().to_string())
}

/// Reads text not saved yet (what is in an editor) as the tree of the script `name`.
pub fn read_text(name: &str, text: &str) -> Result<SyntaxTree, String> {
    // MeadowBoot reads exactly as many bytes as it is told: it has no other way to know
    // where the text ends without losing a line ending.
    let length = text.len().to_string();
    syntax(std::process::Command::new(meadowboot()).args(["syntax", "--json", "--stdin", &length, name]), Some(text), name)
}

pub(crate) fn meadowboot() -> std::path::PathBuf {
    std::env::var_os("MIRA_MEADOWBOOT").map_or_else(|| std::path::PathBuf::from("meadowboot"), std::path::PathBuf::from)
}

/// The longest MeadowBoot is given to read a script as a tree.
const LONGEST_READ: std::time::Duration = std::time::Duration::from_secs(90);

fn syntax(command: &mut std::process::Command, input: Option<&str>, name: &str) -> Result<SyntaxTree, String> {
    let output = output_within(command, input, LONGEST_READ)?;
    if !output.status.success() {
        return Err(format!("MeadowBoot didn't read {name} as a tree: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    SyntaxTree::from_json(&String::from_utf8_lossy(&output.stdout))
}

/// What MeadowBoot, run as `command` (given `input` on standard input, if any), writes once
/// it has finished; stopped, and an error, if it hasn't within `limit`.
pub(crate) fn output_within(command: &mut std::process::Command, input: Option<&str>, limit: std::time::Duration) -> Result<std::process::Output, String> {
    use std::io::{Read, Write};
    use std::process::Stdio;
    let mut child = command
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("can't run MeadowBoot: {err}"))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        // Written beside the reading, so that a large script can't stall on a full pipe.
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
                return Err(format!("MeadowBoot didn't finish within {} s, and was stopped", limit.as_secs()));
            }
            Err(err) => return Err(format!("MeadowBoot stopped: {err}")),
        }
    };
    Ok(std::process::Output { status, stdout: stdout.join().unwrap_or_default(), stderr: stderr.join().unwrap_or_default() })
}

fn text_of(value: &Value) -> Option<&str> {
    match value {
        Value::Text(text) => Some(text),
        _ => None,
    }
}

fn span_of(value: &Value) -> Result<(usize, usize), String> {
    let number = |at: &Value| at.as_f64().filter(|n| *n >= 0.0 && n.fract() == 0.0).map(|n| n as usize);
    match value.field("span") {
        Some(Value::List(ends)) if ends.len() == 2 => match (number(&ends[0]), number(&ends[1])) {
            (Some(start), Some(end)) if start <= end => Ok((start, end)),
            _ => Err("a span is two places, the first no later than the second".to_owned()),
        },
        _ => Err("a node has no `span`".to_owned()),
    }
}

fn node(value: &Value, depth: usize) -> Result<Node, String> {
    if depth > DEEPEST {
        return Err(format!("the tree is deeper than {DEEPEST}"));
    }
    let kind = value.field("kind").and_then(text_of).ok_or("a node has no `kind`")?.to_owned();
    let children = match value.field("children") {
        Some(Value::List(children)) => children.iter().map(|child| node(child, depth + 1)).collect::<Result<_, _>>()?,
        _ => Vec::new(),
    };
    Ok(Node {
        kind,
        span: span_of(value)?,
        text: value.field("text").and_then(text_of).map(str::to_owned),
        trivia: matches!(value.field("trivia"), Some(Value::Bool(true))),
        id: value.field("id").and_then(text_of).map(str::to_owned),
        role: value.field("role").and_then(text_of).map(str::to_owned),
        children,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A script as MeadowBoot gives it, with the lexer's names for tokens.
    const GREETING: &str = r#"{
      "format": "meadow-syntax/1",
      "file": "src/Main.mw",
      "bytes": 31,
      "errors": [],
      "tree": {"kind": "File", "span": [0, 31], "children": [
        {"kind": "comment", "trivia": true, "span": [0, 11], "text": "-- greeting"},
        {"kind": "whitespace", "trivia": true, "span": [11, 12], "text": "\n"},
        {"kind": "Decl", "span": [12, 30], "id": "value:main", "role": "definition", "children": [
          {"kind": "FunItem", "span": [12, 30], "children": [
            {"kind": "Fun", "span": [12, 15], "text": "fun"},
            {"kind": "whitespace", "trivia": true, "span": [15, 16], "text": " "},
            {"kind": "Vid", "span": [16, 20], "children": [{"kind": "LowerIdent", "span": [16, 20], "text": "main"}]},
            {"kind": "whitespace", "trivia": true, "span": [20, 21], "text": " "},
            {"kind": "Eq", "span": [21, 22], "text": "="},
            {"kind": "whitespace", "trivia": true, "span": [22, 23], "text": " "},
            {"kind": "Lit", "span": [23, 30], "children": [{"kind": "Int", "span": [23, 30], "text": "1234567"}]}]}]},
        {"kind": "whitespace", "trivia": true, "span": [30, 31], "text": "\n"}]}
    }"#;
    const SOURCE: &str = "-- greeting\nfun main = 1234567\n";

    #[test]
    fn a_script_is_read_as_a_tree_that_loses_nothing() {
        let tree = SyntaxTree::from_json(GREETING).unwrap();
        assert_eq!(tree.text(), SOURCE);
        assert!(tree.is_of(SOURCE));
        assert!(!tree.is_of("-- greeting\nfun main = 7654321\n"), "another text");
        assert!(!tree.is_of(&SOURCE[..30]), "a shorter one");
        assert_eq!(tree.declarations(), vec![Declaration { id: "value:main".into(), role: "definition".into(), span: (12, 30) }]);
        assert_eq!(tree.declaration("value:main").map(|node| node.kind.as_str()), Some("Decl"));
    }

    /// An edit to a box is an edit to the text at the box's span; nothing else changes.
    #[test]
    fn an_edit_in_the_editor_is_an_edit_to_the_text() {
        let tree = SyntaxTree::from_json(GREETING).unwrap();
        let number = &tree.declaration("value:main").unwrap().children[0].children[6];
        assert_eq!(number.kind, "Lit");
        let edited = splice(SOURCE, number.span, "7").unwrap();
        assert_eq!(edited, "-- greeting\nfun main = 7\n");
        assert!(splice(SOURCE, (30, 40), "x").is_err());
        assert!(splice(SOURCE, (5, 4), "x").is_err());
        assert!(splice("é", (1, 2), "x").is_err(), "cuts a character in two");
    }

    #[test]
    fn a_tree_not_in_the_format_or_not_whole_is_refused() {
        assert!(SyntaxTree::from_json(&GREETING.replace("meadow-syntax/1", "meadow-syntax/2")).is_err());
        assert!(SyntaxTree::from_json(&GREETING.replace("\"span\": [12, 15], ", "")).is_err());
        assert!(SyntaxTree::from_json(&GREETING.replace("[16, 20]", "[20, 16]")).is_err());
        assert!(SyntaxTree::from_json("not json").is_err());
        // Spans that don't match the leaves: read, but not taken for the text's tree.
        let shifted = SyntaxTree::from_json(&GREETING.replace("\"span\": [23, 30], \"text\"", "\"span\": [24, 31], \"text\"")).unwrap();
        assert!(!shifted.is_of(SOURCE));
        // Nested without end.
        let deep = |levels: usize| format!("{{\"format\": \"meadow-syntax/1\", \"tree\": {}{}}}", "{\"kind\": \"A\", \"span\": [0, 0], \"children\": [".repeat(levels), "]}".repeat(levels));
        assert!(SyntaxTree::from_json(&deep(1100)).is_err());
        // As deep as MeadowBoot's own sources, and more: read.
        assert!(SyntaxTree::from_json(&deep(600)).is_ok());
    }

    /// A signature and its definition share an id; the definition is the declaration's box.
    #[test]
    fn a_signature_and_its_definition_are_one_declaration() {
        // The script `-- hi`, `fun f : Int`, `fun f = 1`, a line each, as MeadowBoot reads it.
        let leaf = |kind: &str, at: usize, text: &str| format!(r#"{{"kind": "{kind}", "span": [{at}, {}], "text": {text:?}{}}}"#, at + text.len(), if kind == "whitespace" || kind == "comment" { r#", "trivia": true"# } else { "" });
        let decl = |role: &str, from: usize, to: usize, parts: Vec<String>| format!(r#"{{"kind": "Decl", "span": [{from}, {to}], "id": "value:f", "role": "{role}", "children": [{{"kind": "FunItem", "span": [{from}, {to}], "children": [{}]}}]}}"#, parts.join(", "));
        let signature = decl("signature", 6, 17, vec![leaf("Fun", 6, "fun"), leaf("whitespace", 9, " "), leaf("LowerIdent", 10, "f"), leaf("whitespace", 11, " "), leaf("Colon", 12, ":"), leaf("whitespace", 13, " "), leaf("UpperIdent", 14, "Int")]);
        let definition = decl("definition", 18, 27, vec![leaf("Fun", 18, "fun"), leaf("whitespace", 21, " "), leaf("LowerIdent", 22, "f"), leaf("whitespace", 23, " "), leaf("Eq", 24, "="), leaf("whitespace", 25, " "), leaf("Int", 26, "1")]);
        let json = format!(
            r#"{{"format": "meadow-syntax/1", "file": "ex.mw", "bytes": 28, "errors": [], "tree": {{"kind": "File", "span": [0, 28], "children": [{}, {}, {signature}, {}, {definition}, {}]}}}}"#,
            leaf("comment", 0, "-- hi"),
            leaf("whitespace", 5, "\n"),
            leaf("whitespace", 17, "\n"),
            leaf("whitespace", 27, "\n")
        );
        let tree = SyntaxTree::from_json(&json).unwrap();
        let source = "-- hi\nfun f : Int\nfun f = 1\n";
        assert!(tree.is_of(source), "{:?}", tree.text());
        let roles: Vec<_> = tree.declarations().into_iter().map(|declaration| (declaration.id, declaration.role)).collect();
        assert_eq!(roles, [("value:f".to_owned(), "signature".to_owned()), ("value:f".to_owned(), "definition".to_owned())]);
        assert_eq!(tree.declaration("value:f").unwrap().span, (18, 27));
    }

    /// Declarations kept by their ids through an edit; one renamed is found as such.
    #[test]
    fn a_declaration_renamed_is_found_as_one() {
        let at = |id: &str, place: usize| Declaration { id: id.into(), role: "definition".into(), span: (place * 10, place * 10 + 5) };
        let before = [at("value:main", 0), at("value:step", 1), at("type:Shape", 2)];
        let after = [at("value:main", 0), at("value:advance", 1), at("type:Shape", 2)];
        assert_eq!(renames(&before, &after), vec![("value:step".into(), "value:advance".into())]);
        // Gone and replaced by one of another kind: not a rename.
        let other = [at("value:main", 0), at("type:Step", 1), at("type:Shape", 2)];
        assert!(renames(&before, &other).is_empty());
        assert!(renames(&before, &before).is_empty());
    }

    /// Whether there is a MeadowBoot to run; told, and failed, if one is required and isn't.
    fn have_meadowboot() -> bool {
        if std::process::Command::new(meadowboot()).arg("--version").output().is_ok() {
            return true;
        }
        assert!(std::env::var("MIRA_REQUIRE_MEADOWBOOT").as_deref() != Ok("1"), "MeadowBoot is required but could not be run");
        eprintln!("skipped: MeadowBoot is not here, so real trees were not read");
        false
    }

    /// Every Meadow script mira has, read as a tree by the real MeadowBoot: each tree gives
    /// back its file to the byte, with no mistakes; each declaration's id is its own (for its
    /// role) and its name is in its text; and the text read from an editor (standard input)
    /// is the same tree as the file.
    #[test]
    fn every_script_mira_has_reads_as_a_tree_that_gives_it_back() {
        if !have_meadowboot() {
            return;
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let scripts = ["bindings/meadow/src/Lib.mw", "examples/nine_greens/Greens.mw", "examples/retro_dunk/Dunk.mw", "examples/sacred_sites/Sites.mw", "examples/sound/Sound.mw", "examples/tail_lights_script/TailLights.mw", "examples/voxel_world/World.mw"];
        for script in scripts {
            let path = root.join(script);
            let source = std::fs::read_to_string(&path).unwrap();
            let tree = read_script(&path).unwrap_or_else(|err| panic!("{script}: {err}"));
            assert!(tree.errors.is_empty(), "{script}: {:?}", tree.errors.first());
            assert_eq!(tree.bytes, source.len(), "{script}");
            assert!(tree.is_of(&source), "{script}: the tree doesn't give the file back");
            let declarations = tree.declarations();
            assert!(!declarations.is_empty(), "{script}: no declarations");
            let mut seen = std::collections::HashSet::new();
            for declaration in &declarations {
                assert!(seen.insert((declaration.id.clone(), declaration.role.clone())), "{script}: {} {} twice", declaration.role, declaration.id);
                let name = declaration.id.split_once(':').map_or(declaration.id.as_str(), |(_, name)| name);
                let name = name.split(['/', '#']).next_back().filter(|name| !name.is_empty()).unwrap_or(name);
                let name = name.split('#').next().unwrap_or(name);
                let (from, to) = declaration.span;
                assert!(source.get(from..to).is_some_and(|text| text.contains(name.split('/').next_back().unwrap_or(name))), "{script}: {} not in its own text", declaration.id);
                assert!(tree.declaration(&declaration.id).is_some(), "{script}: {} not found by its id", declaration.id);
            }
            // As an editor has it, not yet saved.
            let typed = read_text(script, &source).unwrap_or_else(|err| panic!("{script} from standard input: {err}"));
            assert!(typed.is_of(&source), "{script} from standard input");
            assert_eq!(typed.declarations().len(), declarations.len(), "{script}");
        }
    }

    /// A definition renamed in its text, and read again, is known to be the one it was.
    #[test]
    fn a_definition_renamed_in_its_text_is_known_by_the_real_meadowboot() {
        if !have_meadowboot() {
            return;
        }
        let before = "fun greet (n : Int) : Int = n + 1

fun main () : Int = greet 41
";
        let after = before.replace("greet", "welcome");
        let (a, b) = (read_text("Greet.mw", before).unwrap(), read_text("Greet.mw", &after).unwrap());
        assert!(a.errors.is_empty() && b.errors.is_empty(), "{:?} {:?}", a.errors, b.errors);
        let renamed = renames(&a.declarations(), &b.declarations());
        assert!(renamed.iter().any(|(from, to)| from.ends_with("greet") && to.ends_with("welcome")), "{renamed:?}");
    }
}
