// The server as a client meets it: the built binary, spoken to over its
// standard input and output in raw lines, and graded against the
// specification's own sentences, quoted where they are used. Revision
// 2026-07-28 is at https://modelcontextprotocol.io/specification/2026-07-28,
// and 2025-11-25 and 2025-06-18 beside it; the text quoted was read in the
// specification repository at tag 2026-07-28.

use std::collections::{BTreeMap, BTreeSet};
use std::env::consts::EXE_SUFFIX;
use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use colophon_mcp::machines::MACHINES;
use serde_json::{Value, json};
use sha2::Digest;

const MODERN: &str = "2026-07-28";
const LEGACY: [&str; 2] = ["2025-06-18", "2025-11-25"];
const TOOLS: [&str; 25] = [
    "call",
    "compare",
    "disassemble",
    "disc_insert",
    "disc_save",
    "find",
    "inspect",
    "journal",
    "machine_close",
    "machine_list",
    "machine_open",
    "monitor",
    "peek",
    "poke",
    "run",
    "screen",
    "set",
    "snapshot_save",
    "state_drop",
    "state_keep",
    "state_restore",
    "state_save",
    "step",
    "tape_insert",
    "type",
];
// Long past anything the server does, so that a server that has stopped
// answering fails a test rather than hanging it. On GitHub's macos-15-intel
// runner, the slowest the tests run on, a run of 600 frames has taken more
// than 10 seconds since the emulator gained its five types of 6845.
const PATIENCE: Duration = Duration::from_secs(60);

// Stand-ins for the firmware, at the sizes the machines read.
struct Roms(PathBuf);

impl Roms {
    fn new(files: &[(&str, usize)]) -> Roms {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "colophon-mcp-protocol-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("a scratch directory");
        for &(file, size) in files {
            fs::write(path.join(file), vec![0; size]).expect("a stand-in is written");
        }
        Roms(path)
    }

    fn all() -> Roms {
        Roms::new(&[
            ("cpc6128.rom", 0x8000),
            ("cpc664.rom", 0x8000),
            ("cpc464.rom", 0x8000),
            ("amsdos.rom", 0x4000),
            ("spectrum48.rom", 0x4000),
            ("spectrumplus2-0.rom", 0x4000),
            ("spectrumplus2-1.rom", 0x4000),
        ])
    }

    // Every stand-in, one of them beginning with a program the test wrote.
    fn programmed(file: &str, program: &[u8]) -> Roms {
        let roms = Roms::all();
        let path = roms.0.join(file);
        let mut contents = fs::read(&path).expect("a stand-in is read");
        contents[..program.len()].copy_from_slice(program);
        fs::write(path, contents).expect("a stand-in is written");
        roms
    }

    // Bytes written into a stand-in at an offset of its own.
    fn write_at(&self, file: &str, offset: usize, bytes: &[u8]) {
        let path = self.0.join(file);
        let mut contents = fs::read(&path).expect("a stand-in is read");
        contents[offset..offset + bytes.len()].copy_from_slice(bytes);
        fs::write(path, contents).expect("a stand-in is written");
    }

    // A file of the test's own beside the stand-ins.
    fn write(&self, name: &str, contents: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, contents).expect("a file is written");
        path
    }

    // The directory as a server beside it names its working directory, to
    // which std::path::absolute joins a relative path "without accessing the
    // filesystem" (https://doc.rust-lang.org/std/path/fn.absolute.html).
    // POSIX names it with "no components that are dot or dot-dot, or are
    // symbolic links" (POSIX.1-2024: getcwd;
    // https://pubs.opengroup.org/onlinepubs/9799919799/), as canonicalize
    // does. Windows names it with the short names it was given, where
    // canonicalize would lengthen them and "use extended length path syntax"
    // (https://doc.rust-lang.org/std/fs/fn.canonicalize.html).
    fn working_directory_of_a_server_beside(&self) -> PathBuf {
        if cfg!(unix) {
            fs::canonicalize(&self.0).unwrap()
        } else {
            self.0.clone()
        }
    }
}

impl Drop for Roms {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn server() -> Command {
    Command::new(env!("CARGO_BIN_EXE_colophon-mcp"))
}

struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    read: Vec<String>,
    next_id: u64,
    // The revision each request is made in; None for a legacy session,
    // whose revision was settled by initialize.
    revision: Option<&'static str>,
    // The tools as tools/list gave them, once asked.
    tools: Option<Value>,
}

impl Session {
    fn start(roms: &Roms) -> Session {
        Session::reading(&roms.0)
    }

    fn reading(roms: &Path) -> Session {
        Session::spawned(server().arg("--roms").arg(roms))
    }

    // A server whose working directory is the stand-ins', so that a relative
    // path, its own --roms among them, names a file beside them.
    fn beside(roms: &Roms) -> Session {
        Session::spawned(server().arg("--roms").arg(".").current_dir(&roms.0))
    }

    fn spawned(server: &mut Command) -> Session {
        let mut child = server
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the server starts");
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().expect("its output"));
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in stdout.lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Session {
            child,
            stdin,
            lines,
            read: Vec::new(),
            next_id: 0,
            revision: Some(MODERN),
            tools: None,
        }
    }

    // A session opened with initialize, in a revision before 2026-07-28.
    fn legacy(roms: &Roms, revision: &str) -> (Session, Value) {
        let mut session = Session::start(roms);
        session.revision = None;
        let answer = session.request(
            "initialize",
            json!({
                "protocolVersion": revision,
                "capabilities": {},
                "clientInfo": { "name": "colophon-mcp-tests", "version": "0" },
            }),
        );
        session.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        (session, answer)
    }

    fn send(&mut self, message: Value) {
        let stdin = self.stdin.as_mut().expect("the input is open");
        writeln!(stdin, "{message}").expect("the server reads its input");
        stdin.flush().expect("the line reaches the server");
    }

    fn receive(&mut self) -> Value {
        let line = self
            .lines
            .recv_timeout(PATIENCE)
            .expect("the server answers in time");
        self.read.push(line.clone());
        serde_json::from_str(&line).expect("every line is JSON")
    }

    fn request(&mut self, method: &str, mut params: Value) -> Value {
        self.next_id += 1;
        if let Some(revision) = self.revision {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": revision,
                "io.modelcontextprotocol/clientCapabilities": {},
            });
        }
        let id = self.next_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let response = self.receive();
        assert_eq!(response["id"], id, "{response}");
        response
    }

    fn result(&mut self, method: &str, params: Value) -> Value {
        let response = self.request(method, params);
        assert!(response["error"].is_null(), "{response}");
        response["result"].clone()
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        self.result(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        )
    }

    fn answer(&mut self, tool: &str, arguments: Value) -> Value {
        let result = self.call(tool, arguments);
        self.conforming(tool, &result)
    }

    // "If an output schema is provided: Servers MUST provide structured
    // results that conform to this schema." (2026-07-28, tools)
    fn conforming(&mut self, tool: &str, result: &Value) -> Value {
        assert_eq!(result["isError"], false, "{result}");
        let answer = result["structuredContent"].clone();
        if self.tools.is_none() {
            self.tools = Some(self.result("tools/list", json!({}))["tools"].clone());
        }
        let tools = self.tools.as_ref().expect("the tools are known");
        let schema = &tools
            .as_array()
            .expect("a list")
            .iter()
            .find(|listed| listed["name"] == tool)
            .expect("the tool is listed")["outputSchema"];
        if let Err(problem) = known(schema, tool).and_then(|()| fits(&answer, schema, schema, tool))
        {
            panic!("{problem}: {answer}");
        }
        answer
    }

    fn refusal(&mut self, tool: &str, arguments: Value) -> String {
        let result = self.call(tool, arguments);
        assert_eq!(result["isError"], true, "{result}");
        result["content"][0]["text"]
            .as_str()
            .expect("the refusal is told as text")
            .to_owned()
    }

    fn open(&mut self, machine: &str) -> String {
        self.open_with(machine, json!({}))
    }

    fn open_with(&mut self, machine: &str, mut arguments: Value) -> String {
        arguments["machine"] = json!(machine);
        let standing = self.answer("machine_open", arguments);
        assert_eq!(standing["machine"], machine, "{standing}");
        standing["handle"].as_str().expect("a handle").to_owned()
    }

    fn handles(&mut self) -> Vec<String> {
        let listing = self.answer("machine_list", json!({}));
        listing["machines"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|standing| standing["handle"].as_str().expect("a handle").to_owned())
            .collect()
    }

    // Closes the server's input and waits for it to stop, returning how it
    // ended, every line it wrote and what it said on its error output.
    fn finish(mut self) -> (ExitStatus, Vec<String>, String) {
        drop(self.stdin.take());
        let started = Instant::now();
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("the server is waited for") {
                break status;
            }
            assert!(
                started.elapsed() < PATIENCE,
                "the server outlives its input"
            );
            thread::sleep(Duration::from_millis(10));
        };
        while let Ok(line) = self.lines.recv_timeout(PATIENCE) {
            self.read.push(line);
        }
        let mut errors = String::new();
        if let Some(mut stderr) = self.child.stderr.take() {
            stderr
                .read_to_string(&mut errors)
                .expect("its error output is read");
        }
        (status, std::mem::take(&mut self.read), errors)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// Run as build_name runs it, without the variables a hook or `rebase --exec`
// sets, which would send it to the repository the hook runs in.
fn git_head(repository: &str) -> String {
    let variables = Command::new("git")
        .args(["rev-parse", "--local-env-vars"])
        .output()
        .expect("git runs");
    let mut git = Command::new("git");
    for variable in String::from_utf8_lossy(&variables.stdout).lines() {
        git.env_remove(variable);
    }
    let output = git
        .args(["-C", repository, "rev-parse", "HEAD"])
        .output()
        .expect("git runs");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .expect("a commit id")
        .trim()
        .to_owned()
}

// The keywords fits reads, and those that constrain nothing; a schema using
// any other is refused, so that nothing in it goes unchecked.
const KEYWORDS: &[&str] = &[
    "$ref",
    "anyOf",
    "oneOf",
    "type",
    "enum",
    "const",
    "minimum",
    "maximum",
    "properties",
    "required",
    "additionalProperties",
    "items",
    "minItems",
    "maxItems",
    "$defs",
    "$schema",
    "title",
    "description",
];

// Whether a schema uses only the keywords in KEYWORDS, in every part of it.
fn known(schema: &Value, at: &str) -> Result<(), String> {
    let keywords = match schema {
        Value::Bool(_) => return Ok(()),
        Value::Object(keywords) => keywords,
        _ => return Err(format!("{at}: {schema} is no schema")),
    };
    if let Some(unknown) = keywords
        .keys()
        .find(|keyword| !KEYWORDS.contains(&keyword.as_str()))
    {
        return Err(format!(
            "{at}: the schema uses {unknown}, which fits does not read"
        ));
    }
    for keyword in ["properties", "$defs"] {
        for (name, part) in schema[keyword].as_object().into_iter().flatten() {
            known(part, &format!("{at}.{keyword}.{name}"))?;
        }
    }
    for keyword in ["anyOf", "oneOf"] {
        for (index, part) in schema[keyword].as_array().into_iter().flatten().enumerate() {
            known(part, &format!("{at}.{keyword}[{index}]"))?;
        }
    }
    for keyword in ["items", "additionalProperties"] {
        if let Some(part) = schema.get(keyword) {
            known(part, &format!("{at}.{keyword}"))?;
        }
    }
    Ok(())
}

// Whether a value fits a schema, as far as JSON Schema's keywords in KEYWORDS
// go; known() has seen that the schema uses no other.
fn fits(value: &Value, schema: &Value, root: &Value, at: &str) -> Result<(), String> {
    if let Value::Bool(admits) = schema {
        return if *admits {
            Ok(())
        } else {
            Err(format!("{at}: {value} meets a schema that admits nothing"))
        };
    }
    if let Some(reference) = schema["$ref"].as_str() {
        let defined = reference
            .strip_prefix("#/$defs/")
            .and_then(|name| root["$defs"].get(name))
            .ok_or_else(|| format!("{at}: a reference to nothing, {reference}"))?;
        fits(value, defined, root, at)?;
    }
    let branches = schema["anyOf"].as_array();
    if branches.is_some_and(|branches| {
        !branches
            .iter()
            .any(|branch| fits(value, branch, root, at).is_ok())
    }) {
        return Err(format!("{at}: {value} fits none of {schema}"));
    }
    if let Some(kinds) = schema.get("type") {
        let kinds: Vec<&str> = match kinds {
            Value::String(kind) => vec![kind.as_str()],
            Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).collect(),
            _ => return Err(format!("{at}: a type that is no type, {kinds}")),
        };
        let kind = match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(number) if number.is_f64() => "number",
            Value::Number(_) => "integer",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        };
        let admitted = kinds.contains(&kind) || (kind == "integer" && kinds.contains(&"number"));
        if !admitted {
            return Err(format!("{at}: {value} is not of type {kinds:?}"));
        }
    }
    let one_of = schema["oneOf"].as_array();
    if one_of.is_some_and(|branches| {
        branches
            .iter()
            .filter(|branch| fits(value, branch, root, at).is_ok())
            .count()
            != 1
    }) {
        return Err(format!("{at}: {value} fits not exactly one of {schema}"));
    }
    if schema
        .get("const")
        .is_some_and(|constant| constant != value)
    {
        return Err(format!("{at}: {value} is not {}", schema["const"]));
    }
    let choices = schema["enum"].as_array();
    if choices.is_some_and(|choices| !choices.contains(value)) {
        return Err(format!("{at}: {value} is none of {schema}"));
    }
    if let Some(number) = value.as_f64() {
        let below = schema["minimum"]
            .as_f64()
            .is_some_and(|least| number < least);
        let above = schema["maximum"].as_f64().is_some_and(|most| number > most);
        if below || above {
            return Err(format!("{at}: {value} is out of the bounds of {schema}"));
        }
    }
    if let Value::Object(fields) = value {
        for required in schema["required"].as_array().into_iter().flatten() {
            let name = required.as_str().unwrap_or_default();
            if !fields.contains_key(name) {
                return Err(format!("{at}: {name} is required"));
            }
        }
        for (name, field) in fields {
            let at = format!("{at}.{name}");
            match schema["properties"].get(name) {
                Some(property) => fits(field, property, root, &at)?,
                None if schema["additionalProperties"] == false => {
                    return Err(format!("{at} is not among the properties"));
                }
                None => {
                    if let Some(rest) = schema
                        .get("additionalProperties")
                        .filter(|rest| rest.is_object())
                    {
                        fits(field, rest, root, &at)?;
                    }
                }
            }
        }
    }
    if let Value::Array(elements) = value {
        let count = elements.len() as u64;
        let fewer = schema["minItems"]
            .as_u64()
            .is_some_and(|least| count < least);
        let more = schema["maxItems"].as_u64().is_some_and(|most| count > most);
        if fewer || more {
            return Err(format!(
                "{at}: {value} has {count} items, out of the bounds of {schema}"
            ));
        }
    }
    if let (Value::Array(elements), Some(items)) = (value, schema.get("items")) {
        for (index, element) in elements.iter().enumerate() {
            fits(element, items, root, &format!("{at}[{index}]"))?;
        }
    }
    Ok(())
}

// "Servers MUST implement server/discover." The server's name and version
// are its "serverInfo", which "Servers SHOULD include".
#[test]
fn discovery_names_the_server_its_build_and_the_revisions_it_speaks() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let discovered = session.result("server/discover", json!({}));
    assert_eq!(
        discovered["supportedVersions"],
        json!(["2025-06-18", "2025-11-25", "2026-07-28"])
    );
    let identity = &discovered["_meta"]["io.modelcontextprotocol/serverInfo"];
    assert_eq!(identity["name"], "colophon-mcp");
    assert_eq!(identity["version"], env!("COLOPHON_MCP_BUILD"));
}

// The instructions are "guidance describing the server and its features",
// which server/discover answers (2026-07-28, DiscoverResult), and initialize
// in a revision before it. Claude Code cuts them, and a tool's description
// loaded upfront, past 4096 characters, and its tool search reads no
// further; before v2.1.296 both were 2048
// (https://code.claude.com/docs/en/mcp), so each is held to 2048. A firmware
// entry they name by its address is the one a listing names there.
#[test]
fn the_instructions_and_every_description_reach_a_client_whole() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let discovered = session.result("server/discover", json!({}));
    let instructions = discovered["instructions"].as_str().expect("instructions");
    for revision in LEGACY {
        let (_session, answer) = Session::legacy(&roms, revision);
        assert_eq!(answer["result"]["instructions"], instructions, "{answer}");
    }
    let tools = tools(&mut session);
    let descriptions = tools
        .as_array()
        .expect("a list")
        .iter()
        .map(|tool| tool["description"].as_str().expect("a description"));
    for text in descriptions.chain([instructions]) {
        assert!(text.chars().count() <= 2048, "{text}");
    }
    let handle = session.open("cpc6128");
    let pieces: Vec<&str> = instructions.split(" (&").collect();
    for (before, after) in pieces.iter().zip(&pieces[1..]) {
        let name = before
            .rsplit(|character: char| !character.is_ascii_uppercase() && character != ' ')
            .next()
            .expect("a name")
            .trim();
        let address = u16::from_str_radix(&after[..4], 16).expect("an address");
        let [low, high] = address.to_le_bytes();
        session.poke(&handle, json!("&8000"), &format!("CD{low:02X}{high:02X}"));
        let listed = session.answer(
            "disassemble",
            json!({ "handle": handle, "address": "&8000", "instructions": 1 }),
        );
        assert_eq!(listed["instructions"][0]["firmware"], name, "{listed}");
    }
    assert_eq!(pieces.len(), 8, "{instructions}");
}

// Whether the files were committed is graded in build_name's own tests;
// here, that the commits are the ones the checkouts stand at.
#[test]
fn the_build_is_named_for_the_commits_it_was_compiled_from() {
    let build = env!("COLOPHON_MCP_BUILD");
    let mcp = git_head(env!("CARGO_MANIFEST_DIR"));
    let emulator = git_head(env!("COLOPHON_MCP_EMULATOR_DIR"));
    let pattern = format!("{}+mcp.{mcp}", env!("CARGO_PKG_VERSION"));
    assert!(build.starts_with(&pattern), "{build}");
    assert!(build.contains(&format!(".emulator.{emulator}")), "{build}");
}

// "If the server supports the requested protocol version, it MUST respond
// with the same version." (2025-06-18 and 2025-11-25, lifecycle)
#[test]
fn initialize_is_answered_in_the_revision_asked_for() {
    let roms = Roms::all();
    for revision in LEGACY {
        let (_session, answer) = Session::legacy(&roms, revision);
        let result = &answer["result"];
        assert_eq!(result["protocolVersion"], revision, "{answer}");
        assert_eq!(result["serverInfo"]["name"], "colophon-mcp", "{answer}");
        assert_eq!(
            result["serverInfo"]["version"],
            env!("COLOPHON_MCP_BUILD"),
            "{answer}"
        );
    }
}

// "Otherwise, the server MUST respond with another protocol version it
// supports. This SHOULD be the latest version supported by the server."
// (2025-11-25, lifecycle) 2026-07-28 has no initialize, so the
// latest the server can answer one with is 2025-11-25.
#[test]
fn initialize_in_a_revision_not_spoken_is_answered_in_the_latest_that_is() {
    let roms = Roms::all();
    for revision in ["2024-11-05", MODERN] {
        let (_session, answer) = Session::legacy(&roms, revision);
        assert_eq!(
            answer["result"]["protocolVersion"], "2025-11-25",
            "{answer}"
        );
    }
}

// "A request missing any required field is malformed; the server MUST
// reject it with JSON-RPC error code -32602 (Invalid params)."
#[test]
fn a_request_that_does_not_say_its_revision_is_refused() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    session.revision = None;
    let response = session.request("tools/list", json!({}));
    assert_eq!(response["error"]["code"], -32602, "{response}");
}

// "If the server does not implement the requested version ... it MUST
// respond with an UnsupportedProtocolVersionError listing the versions it
// does support", code -32022.
#[test]
fn a_revision_not_spoken_is_refused_with_those_that_are() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    session.revision = Some("2024-11-05");
    let response = session.request("tools/list", json!({}));
    let error = &response["error"];
    assert_eq!(error["code"], -32022, "{response}");
    assert_eq!(error["data"]["requested"], "2024-11-05", "{response}");
    assert_eq!(
        error["data"]["supported"],
        json!(["2025-06-18", "2025-11-25", "2026-07-28"]),
        "{response}"
    );
}

// Every description in a schema, wherever it stands.
fn descriptions<'a>(value: &'a Value, into: &mut Vec<&'a str>) {
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                match (name.as_str(), field) {
                    ("description", Value::String(text)) => into.push(text),
                    _ => descriptions(field, into),
                }
            }
        }
        Value::Array(values) => {
            for field in values {
                descriptions(field, into);
            }
        }
        _ => {}
    }
}

fn tools(session: &mut Session) -> Value {
    session.result("tools/list", json!({}))["tools"].clone()
}

// The set of tools "MUST NOT vary per-connection or as a side effect of
// other requests on the connection", and "Servers SHOULD return tools in a
// deterministic order".
#[test]
fn the_tools_are_the_same_whatever_has_been_done() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let first = tools(&mut session);
    let names: Vec<&str> = first
        .as_array()
        .expect("a list")
        .iter()
        .map(|tool| tool["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(names, TOOLS);
    let handle = session.open("cpc6128");
    assert_eq!(tools(&mut session), first);
    session.answer("machine_close", json!({ "handle": handle }));
    assert_eq!(tools(&mut session), first);
    assert_eq!(tools(&mut Session::start(&roms)), first);
    // A description breaks its lines only before a list's items, and after
    // the last of them for a blank line, so that the lines of its doc comment
    // never wrap a sentence. rmcp drops blank lines, so a tool's list comes
    // last.
    let listed = |line: &str| line.starts_with("- ");
    let mut texts = Vec::new();
    descriptions(&first, &mut texts);
    for text in texts {
        let lines: Vec<&str> = text.split('\n').collect();
        for (line, before) in lines.iter().skip(1).zip(&lines) {
            let broken = if listed(line) {
                !before.is_empty()
            } else if line.is_empty() {
                listed(before)
            } else {
                before.is_empty()
            };
            assert!(broken, "{text:?}");
        }
        assert!(lines.iter().all(|line| line.trim() == *line), "{text:?}");
    }
}

fn input_schema(tools: &Value, name: &str) -> Value {
    tools
        .as_array()
        .expect("a list")
        .iter()
        .find(|tool| tool["name"] == name)
        .expect("the tool is listed")["inputSchema"]
        .clone()
}

// "For tools with no parameters ... { "type": "object",
// "additionalProperties": false } - Recommended: explicitly accepts only
// empty objects"
#[test]
fn machine_list_takes_no_arguments() {
    let roms = Roms::all();
    let tools = tools(&mut Session::start(&roms));
    assert_eq!(
        input_schema(&tools, "machine_list"),
        json!({ "type": "object", "additionalProperties": false })
    );
}

#[test]
fn machine_open_offers_the_machines_by_their_names() {
    let roms = Roms::all();
    let tools = tools(&mut Session::start(&roms));
    let schema = input_schema(&tools, "machine_open");
    let names: Vec<&str> = MACHINES.iter().map(|machine| machine.name).collect();
    assert_eq!(schema["properties"]["machine"]["enum"], json!(names));
    assert_eq!(schema["required"], json!(["machine"]));
}

// A CPC's 6845 is built as the type machine_open gives it, and as a type 0
// where none is given; the answer and the journal say which either way. A
// Spectrum, which has no 6845, takes no type, and a state file opens with the
// type it was kept with, so it takes none either.
#[test]
fn a_cpc_is_built_with_the_6845_it_is_given_or_a_type_0() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let schema = input_schema(&tools(&mut session), "machine_open");
    let crtc_type = &schema["properties"]["crtc_type"];
    assert_eq!(
        (&crtc_type["minimum"], &crtc_type["maximum"]),
        (&json!(0), &json!(4)),
        "{schema}"
    );
    for (given, built) in [None, Some(0), Some(1), Some(2), Some(3), Some(4)]
        .into_iter()
        .zip([0, 0, 1, 2, 3, 4])
    {
        let mut arguments = json!({ "machine": "cpc464" });
        if let Some(given) = given {
            arguments["crtc_type"] = json!(given);
        }
        let opened = session.answer("machine_open", arguments);
        assert_eq!(opened["crtc_type"], built, "{opened}");
        let handle = opened["handle"].as_str().unwrap().to_owned();
        assert_eq!(session.inspect(&handle, "crtc.type"), built);
        let journal = session.answer("journal", json!({ "handle": handle }));
        assert_eq!(
            journal["entries"][0]["arguments"],
            json!({ "machine": "cpc464", "crtc_type": built })
        );
    }
    let spectrum = session.answer("machine_open", json!({ "machine": "spectrum48" }));
    assert!(spectrum["crtc_type"].is_null(), "{spectrum}");
    assert_eq!(
        session.refusal(
            "machine_open",
            json!({ "machine": "cpc6128", "crtc_type": 5 })
        ),
        "crtc_type is 5, and a CPC's 6845 is of type 0 to 4; give one of those, or leave \
         crtc_type out for type 0"
    );
    assert_eq!(
        session.refusal(
            "machine_open",
            json!({ "machine": "spectrum48", "crtc_type": 0 })
        ),
        "a spectrum48 has no 6845, so it takes no crtc_type; leave crtc_type out, or open a \
         cpc464, a cpc664 or a cpc6128"
    );
    assert_eq!(
        session.refusal(
            "machine_open",
            json!({ "machine": "cpc6128", "crtc_type": 0, "state": roms.0.join("kept.state") })
        ),
        "give crtc_type or state, not both: a state file opens with the 6845 type it was kept \
         with"
    );
}

fn a_machine_stands_from_its_opening_to_its_closing(session: &mut Session) {
    assert!(session.handles().is_empty());
    let handle = session.open("spectrum48");
    let listing = session.answer("machine_list", json!({}));
    assert_eq!(
        listing,
        json!({ "machines": [{ "handle": handle, "machine": "spectrum48" }] })
    );
    let closed = session.answer("machine_close", json!({ "handle": handle }));
    assert_eq!(closed, json!({ "handle": handle }));
    assert!(session.handles().is_empty());
}

#[test]
fn a_machine_stands_from_its_opening_to_its_closing_in_each_revision() {
    let roms = Roms::all();
    a_machine_stands_from_its_opening_to_its_closing(&mut Session::start(&roms));
    for revision in LEGACY {
        let (mut session, _) = Session::legacy(&roms, revision);
        a_machine_stands_from_its_opening_to_its_closing(&mut session);
    }
}

#[test]
fn every_machine_the_command_line_names_opens_and_is_listed_in_order() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handles: Vec<String> = MACHINES
        .iter()
        .map(|machine| session.open(machine.name))
        .collect();
    assert_eq!(session.handles(), handles);
}

#[test]
fn a_handle_is_never_given_twice() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let first = session.open("cpc464");
    session.answer("machine_close", json!({ "handle": first }));
    let second = session.open("cpc464");
    assert_ne!(first, second);
    let refusal = session.refusal("machine_close", json!({ "handle": first }));
    assert!(
        refusal.starts_with(&format!("no machine has the handle {first}")),
        "{refusal}"
    );
}

// Input validation and business-logic errors are "Tool Execution Errors",
// "reported in tool results with isError: true".
#[test]
fn an_unknown_machine_is_refused_with_the_names_there_are() {
    let roms = Roms::all();
    let refusal = Session::start(&roms).refusal("machine_open", json!({ "machine": "zx81" }));
    let names: Vec<&str> = MACHINES.iter().map(|machine| machine.name).collect();
    assert_eq!(
        refusal,
        format!(
            "no machine is named zx81; the machines are {}",
            names.join(", ")
        )
    );
}

#[test]
fn an_unknown_handle_is_refused_with_the_handles_there_are() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    assert_eq!(
        session.refusal("machine_close", json!({ "handle": "cpc6128-9" })),
        "no machine has the handle cpc6128-9; no machine is open, and machine_open opens one"
    );
    let first = session.open("cpc6128");
    let second = session.open("spectrum48");
    assert_eq!(
        session.refusal("machine_close", json!({ "handle": "cpc6128-9" })),
        format!(
            "no machine has the handle cpc6128-9; open handles: \
             {first}, {second}"
        )
    );
}

#[test]
fn missing_firmware_is_refused_as_a_tool_and_opens_nothing() {
    let roms = Roms::new(&[]);
    let mut session = Session::start(&roms);
    let refusal = session.refusal("machine_open", json!({ "machine": "spectrum48" }));
    assert!(refusal.contains("`make roms`"), "{refusal}");
    assert!(session.handles().is_empty());
}

// "For backwards compatibility, a tool that returns structured content
// SHOULD also return the serialized JSON in a TextContent block."
#[test]
fn a_result_carries_its_json_as_text_too() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let result = session.call("machine_open", json!({ "machine": "cpc664" }));
    let content = result["content"].as_array().expect("content");
    assert_eq!(content.len(), 1, "{result}");
    assert_eq!(content[0]["type"], "text", "{result}");
    let text: Value =
        serde_json::from_str(content[0]["text"].as_str().expect("text")).expect("JSON");
    assert_eq!(text, result["structuredContent"]);
}

// "The server MUST NOT write anything to its stdout that is not a valid MCP
// message", and "The server MUST NOT write JSON-RPC requests to stdout."
// (stdio transport)
#[test]
fn nothing_but_answers_reaches_standard_output() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    session.result("server/discover", json!({}));
    tools(&mut session);
    let handle = session.open("cpc6128");
    session.refusal("machine_open", json!({ "machine": "zx81" }));
    session.answer("machine_close", json!({ "handle": handle }));
    session.revision = None;
    session.request("tools/list", json!({}));
    let (_, lines, _) = session.finish();
    assert!(!lines.is_empty());
    for line in lines {
        let message: Value = serde_json::from_str(&line).expect("every line is JSON");
        assert_eq!(message["jsonrpc"], "2.0", "{line}");
        assert!(message["method"].is_null(), "{line}");
        assert!(
            message["result"].is_object() != message["error"].is_object(),
            "{line}"
        );
    }
}

// "Servers SHOULD exit promptly when their standard input is closed or
// reads return end-of-file." (stdio transport)
#[test]
fn the_server_stops_when_its_input_closes() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    session.open("cpc6128");
    session.open("spectrum48");
    let (status, _, errors) = session.finish();
    assert!(status.success(), "{status}: {errors}");
    assert_eq!(errors, "");
}

#[test]
fn a_client_may_ask_who_the_server_is_and_go() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    session.result("server/discover", json!({}));
    let (status, _, errors) = session.finish();
    assert!(status.success(), "{status}: {errors}");
    assert_eq!(errors, "");
}

fn refused_at_the_start(arguments: &[&str]) -> String {
    let output = server().args(arguments).output().expect("the server runs");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    String::from_utf8(output.stderr).expect("text")
}

#[test]
fn the_server_will_not_start_without_a_directory_to_read_firmware_from() {
    assert!(refused_at_the_start(&[]).starts_with("usage: colophon-mcp --roms DIRECTORY"));
    assert!(refused_at_the_start(&["--rom", "roms"]).starts_with("usage:"));
    let missing = Path::new(env!("CARGO_MANIFEST_DIR")).join("no-such-directory");
    assert_eq!(
        refused_at_the_start(&["--roms", missing.to_str().expect("a path")]),
        format!(
            "--roms names {}, which is no directory\n\nusage: colophon-mcp --roms DIRECTORY\n\n  \
             --roms DIRECTORY  the firmware, as the emulator's `make roms` fetches it\n",
            missing.display()
        )
    );
}

// "The result MUST include a resultType field", and "Servers SHOULD include
// the following io.modelcontextprotocol/* field in every result's _meta":
// serverInfo. (2026-07-28, basic) The older revisions ask neither, and the
// server names its build in their results all the same. A ping's result, and
// those rmcp gives empty for what the server does not declare, such as
// resources/list, carry nothing; initialize names it in its serverInfo.
#[test]
fn every_result_is_complete_and_names_the_build() {
    let roms = Roms::all();
    let identity = json!({ "name": "colophon-mcp", "version": env!("COLOPHON_MCP_BUILD") });
    let mut session = Session::start(&roms);
    let results = [
        session.result("server/discover", json!({})),
        session.result("tools/list", json!({})),
        session.call("machine_open", json!({ "machine": "cpc6128" })),
        session.call("machine_close", json!({ "handle": "cpc6128-9" })),
    ];
    for result in results {
        assert_eq!(result["resultType"], "complete", "{result}");
        assert_eq!(
            result["_meta"]["io.modelcontextprotocol/serverInfo"], identity,
            "{result}"
        );
    }
    for revision in LEGACY {
        let (mut session, _) = Session::legacy(&roms, revision);
        let results = [
            session.result("tools/list", json!({})),
            session.call("machine_open", json!({ "machine": "cpc6128" })),
            session.call("machine_close", json!({ "handle": "cpc6128-9" })),
        ];
        for result in results {
            assert_eq!(
                result["_meta"]["io.modelcontextprotocol/serverInfo"], identity,
                "{result}"
            );
        }
    }
}

// "Servers that support tools MUST declare the tools capability" (2025-11-25
// and 2026-07-28, tools).
#[test]
fn the_tools_capability_is_declared_in_each_revision() {
    let roms = Roms::all();
    let discovered = Session::start(&roms).result("server/discover", json!({}));
    assert!(
        discovered["capabilities"]["tools"].is_object(),
        "{discovered}"
    );
    for revision in LEGACY {
        let (_session, answer) = Session::legacy(&roms, revision);
        assert!(
            answer["result"]["capabilities"]["tools"].is_object(),
            "{answer}"
        );
    }
}

// "The receiver MUST respond promptly with an empty response" (2025-11-25
// and 2025-06-18, ping), and a client may ping before it is answered: "The
// client SHOULD NOT send requests other than pings before the server has
// responded to the initialize request" (2025-11-25, lifecycle).
#[test]
fn ping_is_answered_in_the_revisions_that_have_it() {
    let roms = Roms::all();
    for revision in LEGACY {
        let (mut session, _) = Session::legacy(&roms, revision);
        assert_eq!(session.result("ping", json!({})), json!({}));
    }
    // A ping written after initialize and before its answer is read.
    let mut session = Session::start(&roms);
    session.send(json!({
        "jsonrpc": "2.0",
        "id": "initialize",
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": { "name": "colophon-mcp-tests", "version": "0" },
        },
    }));
    session.send(json!({ "jsonrpc": "2.0", "id": "ping", "method": "ping" }));
    let answers = [session.receive(), session.receive()];
    let ping = answers
        .iter()
        .find(|answer| answer["id"] == "ping")
        .expect("the ping is answered");
    assert_eq!(ping["result"], json!({}), "{ping}");
}

// 2026-07-28 removes ping, and "A request carrying modern per-request _meta
// is served statelessly according to this revision" (versioning), so a ping
// that names it is a method the server does not have. rmcp refuses one only
// once a request other than server/discover has opened that revision's
// lifecycle: a ping before then, after a discovery too, it answers as a ping
// before initialize, empty, without the resultType the revision requires. The
// divergence is rmcp's, and is held here so that a release that changes it is
// seen.
#[test]
fn a_ping_in_2026_07_28_is_refused_once_the_revision_has_been_spoken() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    assert_eq!(session.result("ping", json!({})), json!({}));
    session.result("server/discover", json!({}));
    assert_eq!(session.result("ping", json!({})), json!({}));
    tools(&mut session);
    let response = session.request("ping", json!({}));
    assert_eq!(response["error"]["code"], -32601, "{response}");
}

// A request whose _meta lacks a required field is malformed as one without
// _meta is: "A request missing any required field is malformed".
#[test]
fn a_request_that_does_not_say_its_capabilities_is_refused() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    session.revision = None;
    let response = session.request(
        "tools/list",
        json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": MODERN } }),
    );
    assert_eq!(response["error"]["code"], -32602, "{response}");
}

// An unknown tool is a protocol error, whose example code is -32602; input
// that fails validation is a tool execution error, so that the model can
// correct itself. (2026-07-28, tools)
#[test]
fn an_unknown_tool_is_a_protocol_error_and_unfit_arguments_a_tool_error() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let response = session.request(
        "tools/call",
        json!({ "name": "machine_run", "arguments": {} }),
    );
    assert_eq!(response["error"]["code"], -32602, "{response}");
    assert_eq!(
        response["error"]["message"],
        format!(
            "no tool is named machine_run; the tools are {}",
            TOOLS.join(", ")
        ),
        "{response}"
    );
    let refusal = session.refusal("machine_open", json!({}));
    assert!(refusal.contains("`machine`"), "{refusal}");
    let refusal = session.refusal("machine_list", json!({ "machine": "cpc6128" }));
    assert!(refusal.contains("`machine`"), "{refusal}");
}

// Programs the tests write, in the Z80's own bytes.
const ADD_A_B: u8 = 0x80;
const AND_N: u8 = 0xE6;
const BIT_0_AT_HL: [u8; 2] = [0xCB, 0x46];
const CALL: u8 = 0xCD;
const CALL_NZ: u8 = 0xC4;
const CP_E: u8 = 0xBB;
const CP_N: u8 = 0xFE;
const DI: u8 = 0xF3;
const EI: u8 = 0xFB;
const EX_SP_IX: [u8; 2] = [0xDD, 0xE3];
const HALT: u8 = 0x76;
const IM_1: [u8; 2] = [0xED, 0x56];
const IN_A_C: [u8; 2] = [0xED, 0x78];
const IN_A_N: u8 = 0xDB;
const INC_A: u8 = 0x3C;
const DEC_BC: u8 = 0x0B;
const DEC_C: u8 = 0x0D;
const DEC_HL: u8 = 0x2B;
const DJNZ: u8 = 0x10;
const INC_BC: u8 = 0x03;
const INC_HL: u8 = 0x23;
const INC_AT_HL: u8 = 0x34;
const INC_L: u8 = 0x2C;
const JP: u8 = 0xC3;
const JR: u8 = 0x18;
const JR_NZ: u8 = 0x20;
const JR_Z: u8 = 0x28;
const LD_A: u8 = 0x3E;
const LD_A_AT_HL: u8 = 0x7E;
const LD_A_B: u8 = 0x78;
const LD_A_FROM: u8 = 0x3A;
const LD_A_H: u8 = 0x7C;
const LD_AT_HL: u8 = 0x36;
const LD_AT_HL_A: u8 = 0x77;
const LD_BC: u8 = 0x01;
const LD_BC_TO: [u8; 2] = [0xED, 0x43];
const LD_B: u8 = 0x06;
const LD_C: u8 = 0x0E;
const LD_DE: u8 = 0x11;
const LD_E: u8 = 0x1E;
const LD_E_A: u8 = 0x5F;
const LD_HL: u8 = 0x21;
const LD_HL_TO: u8 = 0x22;
const LD_I_A: [u8; 2] = [0xED, 0x47];
const LD_SP: u8 = 0x31;
const LD_TO_A: u8 = 0x32;
const LDIR: [u8; 2] = [0xED, 0xB0];
const NOP: u8 = 0x00;
const OUT_C_A: [u8; 2] = [0xED, 0x79];
const OUT_C_C: [u8; 2] = [0xED, 0x49];
const OR_C: u8 = 0xB1;
const OUT_N_A: u8 = 0xD3;
const OUTI: [u8; 2] = [0xED, 0xA3];
const POP_AF: u8 = 0xF1;
const POP_DE: u8 = 0xD1;
const PREFIX_DD: u8 = 0xDD;
const PUSH_AF: u8 = 0xF5;
const PUSH_HL: u8 = 0xE5;
const RET: u8 = 0xC9;
const RETN: [u8; 2] = [0xED, 0x45];

// A standard frame is 312 lines of 64µs, "exactly 19968 μsec" (ch. 4.1), and
// the Gate Array "clocks the Z80A at 4 MHz" (ch. 4.4.4): "The Amstrad CPC
// CRTC Compendium" v1.11, https://shaker.logonsystem.eu/ACCC1.11-EN.pdf
const CPC_FRAME_TICKS: u64 = 19968 * 4;

// 224 T-states to a line and 312 lines to a frame on a 48K's Ferranti ULA,
// and 228 and 311 on a +2's: libspectrum's timings.c,
// https://sourceforge.net/p/fuse-emulator/libspectrum/ci/master/tree/timings.c
const SPECTRUM_FRAME_TICKS: u64 = 224 * 312;
const PLUS2_FRAME_TICKS: u64 = 228 * 311;

// INC BC with I in contended memory is charged by the ULA wherever the beam
// stands, so how long each pass takes depends on everything the machine has
// done before it ("Contended memory", Sinclair Wiki,
// https://sinclair.wiki.zxnet.co.uk/wiki/Contended_memory).
const CONTENDED_LOOP: [u8; 8] = [DI, LD_A, 0x40, LD_I_A[0], LD_I_A[1], INC_BC, JR, 0xFD];

// From HL on, round again incrementing the byte at HL and HL itself.
const COUNTING_LOOP: [u8; 4] = [INC_AT_HL, INC_HL, JR, 0xFC];

// An address or a port as an answer gives it, in hexadecimal after &.
fn ampersand(address: u16) -> Value {
    json!(format!("&{address:04X}"))
}

// The number an answer gives in hexadecimal after &, in the digits it writes
// for that kind of number: four for an address or a port, two for a byte.
fn after_ampersand(value: &Value, digits: usize) -> u64 {
    let written = value
        .as_str()
        .and_then(|text| text.strip_prefix('&'))
        .filter(|written| {
            written.len() == digits
                && written
                    .chars()
                    .all(|digit| digit.is_ascii_digit() || ('A'..='F').contains(&digit))
        })
        .unwrap_or_else(|| panic!("{value} is no {digits} hexadecimal digits after &"));
    u64::from_str_radix(written, 16).expect("hexadecimal")
}

impl Session {
    fn run(&mut self, handle: &str, arguments: Value) -> Value {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        self.answer("run", arguments)
    }

    fn step(&mut self, handle: &str, instructions: u32) -> Value {
        self.answer(
            "step",
            json!({ "handle": handle, "instructions": instructions }),
        )
    }

    fn inspect(&mut self, handle: &str, path: &str) -> Value {
        self.answer("inspect", json!({ "handle": handle, "path": path }))["value"].clone()
    }

    fn set(&mut self, handle: &str, values: Value) -> Value {
        self.answer("set", json!({ "handle": handle, "values": values }))
    }

    fn peek(&mut self, handle: &str, address: Value, length: u16) -> String {
        let peeked = self.answer(
            "peek",
            json!({ "handle": handle, "address": address, "length": length }),
        );
        peeked["bytes"].as_str().expect("bytes").to_owned()
    }

    fn poke(&mut self, handle: &str, address: Value, bytes: &str) {
        self.answer(
            "poke",
            json!({ "handle": handle, "address": address, "bytes": bytes }),
        );
    }

    fn open_from(&mut self, machine: &str, snapshot: &Path) -> String {
        let opened = self.answer(
            "machine_open",
            json!({ "machine": machine, "snapshot": snapshot }),
        );
        opened["handle"].as_str().expect("a handle").to_owned()
    }

    // Runs a program to the HALT it ends on with interrupts disabled, where
    // its machine waits for good and a run stops, then the frames asked,
    // which run whole from there.
    fn run_past_its_halt(&mut self, handle: &str, frames: u32) -> Value {
        let halting = self.run(handle, json!({ "frames": frames }));
        assert_eq!(halting["stopped"], "halted", "{halting}");
        self.run(handle, json!({ "frames": frames }))
    }

    // Sends a call and answers its id, without waiting for the answer.
    fn send_call(&mut self, tool: &str, arguments: Value) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": tool,
                "arguments": arguments,
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": MODERN,
                    "io.modelcontextprotocol/clientCapabilities": {},
                },
            },
        }));
        id
    }
}

fn listed(tools: &Value, name: &str) -> Value {
    tools
        .as_array()
        .expect("a list")
        .iter()
        .find(|tool| tool["name"] == name)
        .expect("the tool is listed")
        .clone()
}

// "If true, the tool does not modify its environment" (readOnlyHint); "If
// true, the tool may perform destructive updates to its environment. If
// false, the tool performs only additive updates" (destructiveHint); "If true,
// calling the tool repeatedly with the same arguments will have no additional
// effect on its environment" (idempotentHint); "If false, the tool's domain of
// interaction is closed" (openWorldHint), which is true unless said: the
// 2026-07-28 schema's ToolAnnotations. A machine's state overwritten is a
// destructive update, and a machine stood up, a state kept or a file written
// where none was an additive one.
#[test]
fn every_tool_says_what_it_does_to_the_machines_and_that_nothing_else_is_reached() {
    let roms = Roms::all();
    let tools = tools(&mut Session::start(&roms));
    for name in TOOLS {
        let annotations = &listed(&tools, name)["annotations"];
        assert_eq!(annotations["openWorldHint"], false, "{name}: {annotations}");
        let reads = [
            "compare",
            "disassemble",
            "find",
            "inspect",
            "journal",
            "machine_list",
            "monitor",
            "peek",
            "screen",
        ]
        .contains(&name);
        assert_eq!(annotations["readOnlyHint"], reads, "{name}: {annotations}");
        if !reads {
            let destroys = ![
                "disc_save",
                "machine_open",
                "snapshot_save",
                "state_keep",
                "state_save",
            ]
            .contains(&name);
            // A machine stood up again is another machine, and a state kept
            // again another state; every other request that changes a
            // machine, save a restore, is entered in its journal, which a
            // repeat lengthens. A handle put away names nothing again, so
            // putting it away again changes nothing, and so does a state
            // dropped; a state restored again makes the same machine and the
            // same journal; a snapshot, a disc's image or a state file asked
            // for again at its path is refused, since a file is there.
            let repeats = [
                "disc_save",
                "machine_close",
                "snapshot_save",
                "state_restore",
                "state_drop",
                "state_save",
            ]
            .contains(&name);
            assert_eq!(
                annotations["destructiveHint"], destroys,
                "{name}: {annotations}"
            );
            assert_eq!(
                annotations["idempotentHint"], repeats,
                "{name}: {annotations}"
            );
        }
    }
}

#[test]
fn a_run_by_frames_ends_at_a_retrace_and_one_by_ticks_runs_exactly_that_many() {
    let roms = Roms::programmed("spectrumplus2-0.rom", &[DI, HALT]);
    let mut session = Session::start(&roms);
    let plus2 = session.open("spectrumplus2");
    session.step(&plus2, 2);
    session.run(&plus2, json!({ "frames": 2 }));
    let frame = session.run(&plus2, json!({ "frames": 1 }));
    assert_eq!(frame["ticks"], PLUS2_FRAME_TICKS, "{frame}");
    let roms = Roms::programmed("spectrum48.rom", &[DI, HALT]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    // Halted for good, where every run runs as asked.
    let halting = session.step(&handle, 2)["tick"].as_u64().unwrap();
    // The monitor locks on over the first two.
    let first = session.run(&handle, json!({ "frames": 2 }));
    assert_eq!(first["frames"], 2, "{first}");
    assert_eq!(first["settled"], true, "{first}");
    assert_eq!(first["stopped"], "frames", "{first}");
    assert_eq!(
        first["tick"],
        halting + first["ticks"].as_u64().unwrap(),
        "{first}"
    );
    // Halted in the ROM, it fetches where nothing is contended, four T-states
    // at a time, so every count here is a whole number of fetches.
    let second = session.run(&handle, json!({ "frames": 1 }));
    assert_eq!(second["ticks"], SPECTRUM_FRAME_TICKS, "{second}");
    let ticks = 3 * SPECTRUM_FRAME_TICKS + 1000;
    let ticked = session.run(&handle, json!({ "ticks": ticks }));
    assert_eq!(
        (&ticked["ticks"], &ticked["frames"], &ticked["stopped"]),
        (&json!(ticks), &json!(3), &json!("ticks")),
        "{ticked}"
    );
    assert_eq!(
        ticked["tick"].as_u64(),
        Some(first["tick"].as_u64().unwrap() + SPECTRUM_FRAME_TICKS + ticks)
    );
}

// A CPC whose 6845 nobody programs never retraces, and a run by frames is
// held to twice a standard frame's ticks for each frame asked.
#[test]
fn a_run_by_frames_that_never_come_ends_at_its_limit() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    let run = session.run(&handle, json!({ "frames": 3 }));
    assert_eq!(run["stopped"], "limit", "{run}");
    assert_eq!(run["frames"], 0, "{run}");
    let ticks = run["ticks"].as_u64().unwrap();
    assert!(
        (6 * CPC_FRAME_TICKS..6 * CPC_FRAME_TICKS + 32).contains(&ticks),
        "{run}"
    );
}

// The frames end where they end however the run is cut, so three runs of a
// frame stand the machine where one of three does.
#[test]
fn a_run_cut_into_frames_ends_where_the_whole_run_does() {
    let roms = Roms::programmed("spectrum48.rom", &CONTENDED_LOOP);
    let mut session = Session::start(&roms);
    let whole = session.open("spectrum48");
    let cut = session.open("spectrum48");
    session.step(&whole, 3);
    session.step(&cut, 3);
    let once = session.run(&whole, json!({ "frames": 3 }));
    let mut thrice = Value::Null;
    for _ in 0..3 {
        thrice = session.run(&cut, json!({ "frames": 1 }));
    }
    assert_eq!(once["tick"], thrice["tick"]);
    assert_eq!(session.inspect(&whole, "cpu"), session.inspect(&cut, "cpu"));
}

// LD BC,nn takes 10 T-states, EX (SP),IX 23 and NOP 4 (Z80 CPU User Manual,
// Zilog UM0080, https://www.zilog.com/docs/z80/um0080.pdf), from the ROM,
// where nothing is contended.
#[test]
fn a_step_runs_whole_instructions() {
    let program = [LD_BC, 0x34, 0x12, EX_SP_IX[0], EX_SP_IX[1], NOP];
    let roms = Roms::programmed("spectrum48.rom", &program);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let one = session.answer("step", json!({ "handle": handle }));
    assert_eq!(
        (&one["ticks"], &one["pc"], &one["stopped"]),
        (&json!(10), &ampersand(3), &json!("instructions")),
        "{one}"
    );
    let two = session.step(&handle, 2);
    assert_eq!(
        (&two["ticks"], &two["pc"]),
        (&json!(23 + 4), &ampersand(6)),
        "{two}"
    );
    assert_eq!(two["tick"], 10 + 23 + 4, "{two}");
}

#[test]
fn a_run_or_a_step_caught_in_a_chain_of_prefixes_says_so() {
    let roms = Roms::programmed("spectrum48.rom", &[PREFIX_DD; 0x4000]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let step = session.step(&handle, 1);
    assert_eq!(
        (&step["settled"], &step["stopped"]),
        (&json!(false), &json!("unsettled")),
        "{step}"
    );
    let run = session.run(&handle, json!({ "ticks": 100 }));
    assert_eq!(
        (&run["settled"], &run["stopped"]),
        (&json!(false), &json!("unsettled")),
        "{run}"
    );
    // Steps asked of a twin stop at the first that does not end.
    let twin = session.open("spectrum48");
    let three = session.step(&twin, 3);
    assert_eq!(three["ticks"], step["ticks"], "{three}");
}

#[test]
fn what_a_run_or_a_step_may_ask_is_said_when_it_asks_otherwise() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let cpc = session.open("cpc6128");
    let one_of_two = "give frames or ticks, exactly one: {\"frames\": 50} runs to the 50th \
                      retrace, {\"ticks\": 3993600} runs that many ticks";
    assert_eq!(session.refusal("run", json!({ "handle": cpc })), one_of_two);
    assert_eq!(
        session.refusal("run", json!({ "handle": cpc, "frames": 1, "ticks": 1 })),
        one_of_two
    );
    for frames in [-1, 0, 1501] {
        assert_eq!(
            session.refusal("run", json!({ "handle": cpc, "frames": frames })),
            format!("frames is {frames}; give 1 to 1500, and run again to go further")
        );
    }
    assert_eq!(
        session.refusal(
            "run",
            json!({ "handle": cpc, "ticks": 1500 * CPC_FRAME_TICKS + 1 })
        ),
        "ticks is 119808001; a cpc6128 runs from 1 to 119808000 ticks a request, the ticks \
         of 1500 standard frames, so run again to go further"
    );
    for instructions in [-5, 0, 100_001] {
        assert_eq!(
            session.refusal(
                "step",
                json!({ "handle": cpc, "instructions": instructions })
            ),
            format!(
                "instructions is {instructions}; give 1 to 100000, and step again to go further"
            )
        );
    }
    let refusal = session.refusal("run", json!({ "handle": cpc, "frame": 1 }));
    assert!(refusal.contains("`frame`"), "{refusal}");
}

// Each tool given what it takes, and a handle no machine has.
#[test]
fn every_tool_refuses_a_handle_never_given_with_the_handles_there_are() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let cpc = session.open("cpc6128");
    for (tool, arguments) in [
        ("run", json!({ "frames": 1 })),
        ("step", json!({})),
        ("inspect", json!({})),
        ("set", json!({ "values": {} })),
        ("peek", json!({ "address": 0 })),
        ("poke", json!({ "address": 0, "bytes": "00" })),
        ("monitor", json!({})),
        ("screen", json!({})),
        ("disassemble", json!({ "address": 0 })),
        ("find", json!({ "bytes": "00" })),
        ("compare", json!({ "state": "state-1" })),
        ("machine_close", json!({})),
    ] {
        let mut arguments = arguments;
        arguments["handle"] = json!("cpc6128-9");
        assert_eq!(
            session.refusal(tool, arguments),
            format!(
                "no machine has the handle cpc6128-9; open handles: \
                 {cpc}"
            ),
            "{tool}"
        );
    }
}

#[test]
fn machine_open_and_machine_close_refuse_what_they_do_not_take() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let refusal = session.refusal(
        "machine_open",
        json!({ "machine": "cpc464", "snapshots": "game.sna" }),
    );
    assert!(refusal.contains("`snapshots`"), "{refusal}");
    assert!(session.handles().is_empty());
    let handle = session.open("cpc464");
    let refusal = session.refusal("machine_close", json!({ "handle": handle, "force": true }));
    assert!(refusal.contains("`force`"), "{refusal}");
    assert_eq!(session.handles(), [handle]);
}

// What a machine is asked, in order.
fn calls(handle: &str) -> Vec<(&'static str, Value)> {
    vec![
        ("step", json!({ "handle": handle, "instructions": 3 })),
        ("run", json!({ "handle": handle, "frames": 2 })),
        ("step", json!({ "handle": handle, "instructions": 1000 })),
        ("run", json!({ "handle": handle, "ticks": 12345 })),
        ("inspect", json!({ "handle": handle, "path": "cpu" })),
    ]
}

#[test]
fn running_one_machine_never_disturbs_another() {
    let roms = Roms::programmed("spectrum48.rom", &CONTENDED_LOOP);
    let alone: Vec<Value> = {
        let mut session = Session::start(&roms);
        let handle = session.open("spectrum48");
        calls(&handle)
            .into_iter()
            .map(|(tool, arguments)| session.answer(tool, arguments))
            .collect()
    };
    // Call by call with a twin, and with a CPC run between.
    let mut session = Session::start(&roms);
    let cpc = session.open("cpc6128");
    let first = session.open("spectrum48");
    let second = session.open("spectrum48");
    for (index, ((tool, mine), (_, twins))) in
        calls(&first).into_iter().zip(calls(&second)).enumerate()
    {
        let mine = session.answer(tool, mine);
        session.run(&cpc, json!({ "frames": 1 }));
        let twins = session.answer(tool, twins);
        assert_eq!(mine, alone[index], "{tool}");
        assert_eq!(twins, alone[index], "{tool}");
    }
    // Asked at once, so that the two machines run side by side.
    let third = session.open("spectrum48");
    let fourth = session.open("spectrum48");
    for (index, ((tool, theirs), (_, others))) in
        calls(&third).into_iter().zip(calls(&fourth)).enumerate()
    {
        let ids = [
            session.send_call(tool, theirs),
            session.send_call(tool, others),
        ];
        let received = [session.receive(), session.receive()];
        for id in ids {
            let answer = received
                .iter()
                .find(|answer| answer["id"] == id)
                .expect("each call is answered");
            assert_eq!(
                answer["result"]["structuredContent"], alone[index],
                "{answer}"
            );
        }
    }
}

// One state file opened twice in one server stands up two machines as the
// state was, and a run of 1 frame of the second, asked after a run of 150
// frames of the first, is answered first, and both without error: two CPCs
// run at once.
#[test]
fn one_state_file_stands_up_two_machines_that_run_at_once() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let kept = session.open("cpc6128");
    session.run(&kept, json!({ "frames": 10 }));
    let state = keep(&mut session, &kept);
    let path = roms.0.join("trial.state");
    save_state(&mut session, &kept, &state, &path);
    let [first, second] = [(); 2].map(|()| {
        let opened = open_state(&mut session, "cpc6128", &path);
        opened["handle"].as_str().expect("a handle").to_owned()
    });
    let was = everything(&mut session, &kept);
    assert_eq!(everything(&mut session, &first), was);
    assert_eq!(everything(&mut session, &second), was);
    let long = session.send_call("run", json!({ "handle": first, "frames": 150 }));
    let short = session.send_call("run", json!({ "handle": second, "frames": 1 }));
    let answers: Vec<Value> = (0..2).map(|_| session.receive()).collect();
    let ran: Vec<(&Value, &Value)> = answers
        .iter()
        .map(|answer| (&answer["id"], &answer["result"]["isError"]))
        .collect();
    assert_eq!(
        ran,
        [
            (&json!(short), &json!(false)),
            (&json!(long), &json!(false))
        ],
        "{answers:?}"
    );
}

// While a CPC runs, a CPC cannot be built, and the server answers what else
// it is asked meanwhile; a machine built sooner than one opened before it is
// listed after it all the same.
#[test]
fn a_machine_waiting_to_be_built_holds_nothing_else_up() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let running = session.open("cpc6128");
    let ran = session.send_call("run", json!({ "handle": running, "frames": 150 }));
    // Time for the run to begin and take the lock the build will wait on: a
    // pause of the test's own, which moves no machine.
    thread::sleep(Duration::from_millis(100));
    let waiting = session.send_call("machine_open", json!({ "machine": "cpc464" }));
    let built = session.send_call("machine_open", json!({ "machine": "spectrum48" }));
    let listed = session.send_call("machine_list", json!({}));
    let answers: Vec<Value> = (0..4).map(|_| session.receive()).collect();
    let order: Vec<&Value> = answers.iter().map(|answer| &answer["id"]).collect();
    let at = |id: u64| {
        order
            .iter()
            .position(|answered| **answered == id)
            .expect("answered")
    };
    assert!(at(built) < at(waiting) && at(listed) < at(ran), "{order:?}");
    assert_eq!(
        session.handles(),
        [running, "cpc464-2".to_owned(), "spectrum48-3".to_owned()]
    );
}

// Putting a machine away waits for what it was asked before, and holds
// nothing else up meanwhile.
#[test]
fn a_machine_put_away_while_it_runs_holds_nothing_else_up() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let running = session.open("spectrum48");
    let other = session.open("spectrum48");
    let ran = session.send_call("run", json!({ "handle": running, "frames": 200 }));
    let closed = session.send_call("machine_close", json!({ "handle": running }));
    let stepped = session.send_call("step", json!({ "handle": other }));
    let order: Vec<Value> = (0..3).map(|_| session.receive()["id"].clone()).collect();
    assert_eq!(order[0], stepped, "{order:?}");
    let at = |id: u64| {
        order
            .iter()
            .position(|answered| *answered == id)
            .expect("answered")
    };
    assert!(at(ran) < at(closed), "{order:?}");
}

// Putting a machine away while a comparison with it waits behind another
// machine's run holds nothing up, and the comparison then finds it gone.
#[test]
fn a_machine_put_away_while_a_comparison_waits_holds_nothing_up() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let running = session.open("cpc6128");
    let other = session.open("cpc6128");
    let ran = session.send_call("run", json!({ "handle": running, "frames": 300 }));
    // Pauses of the test's own, which move no machine: time for the run to
    // begin, and for the comparison to wait behind it.
    thread::sleep(Duration::from_millis(100));
    let compared = session.send_call("compare", json!({ "handle": running, "other": other }));
    thread::sleep(Duration::from_millis(100));
    let closed = session.send_call("machine_close", json!({ "handle": other }));
    let answers: Vec<Value> = (0..3).map(|_| session.receive()).collect();
    let order: Vec<&Value> = answers.iter().map(|answer| &answer["id"]).collect();
    assert_eq!(order, [&json!(closed), &json!(ran), &json!(compared)]);
    assert_eq!(
        answers[2]["result"]["content"][0]["text"],
        format!("no machine has the handle {other}; open handles: {running}")
    );
}

// Putting a machine away while a disc or a tape for it is read holds nothing
// up, and the request then finds the machine gone: a file as large as a
// medium may be, read whole and hashed, takes long enough for that.
#[test]
fn a_machine_put_away_while_its_medium_is_read_holds_nothing_up() {
    let roms = Roms::all();
    let medium = roms.0.join("medium");
    fs::write(&medium, vec![0; 16 * 1024 * 1024]).expect("the medium is written");
    let mut session = Session::start(&roms);
    for (machine, tool) in [("cpc6128", "disc_insert"), ("spectrum48", "tape_insert")] {
        let handle = session.open(machine);
        let inserted = session.send_call(tool, json!({ "handle": handle, "path": medium }));
        let closed = session.send_call("machine_close", json!({ "handle": handle }));
        let answers: Vec<Value> = (0..2).map(|_| session.receive()).collect();
        let order: Vec<&Value> = answers.iter().map(|answer| &answer["id"]).collect();
        assert_eq!(order, [&json!(closed), &json!(inserted)], "{tool}");
        assert_eq!(
            answers[1]["result"]["content"][0]["text"],
            format!(
                "no machine has the handle {handle}; no machine is open, and machine_open opens \
                 one"
            ),
            "{tool}"
        );
    }
}

// What a machine holds is read by the path a C expression gives it on the
// emulator's struct, in the order of the struct's fields.
#[test]
fn inspect_reads_the_whole_machine_or_the_part_a_path_names() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    session.set(&handle, json!({ "crtc.registers[12]": 0x2C }));
    let whole = session.call("inspect", json!({ "handle": handle }));
    let text = whole["content"][0]["text"].as_str().expect("text");
    // In the order of the header's fields: A, F and B, not alphabetically.
    assert!(
        text.starts_with(r#"{"path":"","value":{"cpu":{"a":255,"f":255,"b":"#),
        "{text}"
    );
    let machine = &whole["structuredContent"]["value"];
    assert_eq!(machine["ram_size"], 0x20000);
    assert_eq!(machine["disc_interface"], true);
    assert_eq!(machine["fdc"]["phase"], "UPD765_PHASE_IDLE");
    assert_eq!(machine["crtc"]["registers"][12], 0x2C);
    assert!(machine.get("ram").is_none(), "pointers are left out");
    assert!(
        machine.get("drives_wired_in").is_none(),
        "and so is an address held as a number"
    );
    assert_eq!(machine["drive_connected"], json!([true, false]));
    assert_eq!(session.inspect(&handle, "crtc.registers[12]"), 0x2C);
    // "AF and SP are always set to FFFFh after a reset": Sean Young, "The
    // Undocumented Z80 Documented", 2.4, http://www.z80.info/zip/z80-documented.pdf
    assert_eq!(session.inspect(&handle, "cpu.sp"), 0xFFFF);
    assert_eq!(
        session
            .inspect(&handle, "gate_array.inks")
            .as_array()
            .map(Vec::len),
        Some(17)
    );
    assert_eq!(
        session.refusal(
            "inspect",
            json!({ "handle": handle, "path": "crtc.registers[18]" })
        ),
        "crtc.registers[18]: [18] is past the end of an array of 18, whose elements are [0] to \
         [17]"
    );
}

// Each path inspect's description names is read on the machines its item
// names.
#[test]
fn every_path_inspects_description_names_is_read() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let description = listed(&tools(&mut session), "inspect")["description"]
        .as_str()
        .expect("a description")
        .to_owned();
    let cpc = session.open("cpc6128");
    let spectrum = session.open("spectrum48");
    let plus2 = session.open("spectrumplus2");
    let items: Vec<&str> = description
        .lines()
        .filter(|line| line.starts_with("- "))
        .collect();
    assert_eq!(items.len(), 3, "{description}");
    for item in items {
        let handles = match item.split(':').next() {
            Some("- Every machine") => vec![&cpc, &spectrum, &plus2],
            Some("- CPC") => vec![&cpc],
            Some("- Spectrum") => vec![&spectrum, &plus2],
            _ => panic!("{item} names no machine"),
        };
        for path in item.split('`').skip(1).step_by(2) {
            for handle in &handles {
                session.inspect(handle, path);
            }
        }
    }
}

// The machine runs on from what set leaves it: at a program counter set, the
// processor fetches there.
#[test]
fn set_writes_what_a_machine_holds_and_it_runs_from_there() {
    let program = [LD_BC, 0x34, 0x12, EX_SP_IX[0], EX_SP_IX[1], NOP];
    let roms = Roms::programmed("spectrum48.rom", &program);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let written = session.set(&handle, json!({ "cpu.pc": "&0003", "cpu.b": 7 }));
    assert_eq!(written, json!({ "values": { "cpu.pc": 3, "cpu.b": 7 } }));
    let step = session.step(&handle, 1);
    assert_eq!(
        (&step["ticks"], &step["pc"]),
        (&json!(23), &ampersand(5)),
        "{step}"
    );
    assert_eq!(session.inspect(&handle, "cpu.b"), 7);
}

// A Spectrum's beam is reckoned from the T-state of its frame, which is what
// is written; it stands where a twin run to that T-state has it.
#[test]
fn a_spectrum_written_a_tick_of_its_frame_stands_its_beam_there() {
    let roms = Roms::programmed("spectrum48.rom", &[DI, HALT]);
    let mut session = Session::start(&roms);
    let run = session.open("spectrum48");
    let written = session.open("spectrum48");
    session.step(&run, 2);
    let ran = session.run(&run, json!({ "ticks": 23456 }));
    assert_eq!(ran["stopped"], "ticks", "{ran}");
    let ula = session.inspect(&run, "ula");
    session.set(&written, json!({ "ula.frame_tick": ula["frame_tick"] }));
    assert_eq!(session.inspect(&written, "ula.line"), ula["line"]);
    assert_eq!(session.inspect(&written, "ula.column"), ula["column"]);
}

#[test]
fn set_writes_a_structure_by_some_of_its_fields_and_an_array_whole() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    let registers: Vec<u8> = (0..18).collect();
    session.set(
        &handle,
        json!({ "cpu": { "b": 1, "c": 2 }, "crtc.registers": registers }),
    );
    assert_eq!(session.inspect(&handle, "cpu.b"), 1);
    assert_eq!(session.inspect(&handle, "cpu.c"), 2);
    assert_eq!(session.inspect(&handle, "crtc.registers"), json!(registers));
}

#[test]
fn set_writes_every_value_or_none() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    let before = session.inspect(&handle, "cpu.a");
    assert_eq!(
        session.refusal(
            "set",
            json!({ "handle": handle, "values": { "cpu.a": 5, "cpu.pc": 65536 } })
        ),
        "cpu.pc: expects an integer from 0 to 65535, or hexadecimal from &0000 to &FFFF, written \
         with &, #, $ or 0x before it, not 65536"
    );
    assert_eq!(session.inspect(&handle, "cpu.a"), before);
}

// The core indexes the seventeen inks by the selected pen without checking
// it, as nothing it does can select an eighteenth (gate_array.c's INKR); a
// pen written from outside is held to the same seventeen.
#[test]
fn set_refuses_what_the_emulator_could_not_run_from() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    assert_eq!(
        session.refusal(
            "set",
            json!({ "handle": handle, "values": { "cpu.pc": 5, "gate_array.pen": 17 } })
        ),
        "gate_array.pen selects one of the 17 inks; write 0 to 16"
    );
    assert_eq!(session.inspect(&handle, "cpu.pc"), 0);
    session.set(&handle, json!({ "gate_array.pen": 16 }));
}

// set gives no 6845 a type but its own: not crtc.type, nor that of a
// line-end room that keeps a line end, whose type the chip takes back with it
// (the emulator's crtc.c). A room that keeps nothing may hold any type.
#[test]
fn set_changes_no_6845_type() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let opened = session.answer(
        "machine_open",
        json!({ "machine": "cpc464", "crtc_type": 3 }),
    );
    let handle = opened["handle"].as_str().unwrap().to_owned();
    let refused = |session: &mut Session, values: Value| {
        session.refusal("set", json!({ "handle": handle, "values": values }))
    };
    assert_eq!(
        refused(&mut session, json!({ "crtc.type": 0 })),
        "crtc.type is the type of 6845 the machine was built with and cannot change; write it as \
         it reads, or open a machine with machine_open's crtc_type"
    );
    let rooms = "a line-end room that keeps a line end has crtc.type as its type: \
                 crtc_line_end_rooms[0].type while crtc.a_line_end_is_kept is true, and \
                 crtc_line_end_rooms[1].type while crtc.the_line_end_before_is_kept is true as \
                 well; write the room's type as crtc.type reads, or write \
                 crtc.a_line_end_is_kept false";
    assert_eq!(session.inspect(&handle, "crtc_line_end_rooms[0].type"), 0);
    assert_eq!(
        refused(&mut session, json!({ "crtc.a_line_end_is_kept": true })),
        rooms
    );
    session.set(
        &handle,
        json!({ "crtc_line_end_rooms[1].type": 4, "crtc.the_line_end_before_is_kept": true }),
    );
    let both_kept = json!({ "crtc_line_end_rooms[0].type": 3, "crtc.a_line_end_is_kept": true });
    assert_eq!(refused(&mut session, both_kept.clone()), rooms);
    session.set(&handle, json!({ "crtc_line_end_rooms[1].type": 3 }));
    session.set(&handle, both_kept);
    assert_eq!(session.inspect(&handle, "crtc.type"), 3);
}

// A Spectrum's model indexes the core's table of models and decides whether
// the machine answers a bank register's port, and the core reads bit 4 of
// the bank register as the ROM chip's A14 whatever the model, past the end
// of a 48K's ROM, and latches the register whenever it is latching one (the
// emulator's spectrum.c, spectrum_clock_hertz, bank_register_answers,
// rom_offset and spectrum_tick). A ULA's frame is its type's, "fixed for the
// life of the chip", and the core divides by its lengths (ula.h; ula.c,
// ula_seek). A +2's sound chip is held to its sixteen registers as a CPC's
// is.
#[test]
fn set_holds_a_spectrum_to_its_model_and_its_ulas_frame() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let forty_eight = session.open("spectrum48");
    let plus2 = session.open("spectrumplus2");
    let refused = |session: &mut Session, handle: &str, values: Value| {
        session.refusal("set", json!({ "handle": handle, "values": values }))
    };
    let model = "model is the model the machine was built as and cannot change; write it as it \
                 reads, or open the other model with machine_open";
    for (handle, other) in [(&forty_eight, "SPECTRUM_PLUS2"), (&plus2, "SPECTRUM_48K")] {
        assert_eq!(
            refused(&mut session, handle, json!({ "model": other })),
            model
        );
        let frame = session.inspect(handle, "ula.frame");
        for (field, value) in frame.as_object().expect("the frame's fields") {
            let path = format!("ula.frame.{field}");
            let other = value.as_u64().expect("a length") + 1;
            assert_eq!(
                refused(&mut session, handle, json!({ path.clone(): other })),
                "ula.frame is the frame of the ULA the machine was built with and cannot change; \
                 write it as it reads",
                "{path}"
            );
        }
    }
    assert_eq!(
        refused(&mut session, &forty_eight, json!({ "bank_register": 0x10 })),
        "bank_register is a +2's, and a 48K has none: write 0"
    );
    assert_eq!(
        refused(
            &mut session,
            &forty_eight,
            json!({ "latching_bank_register": true })
        ),
        "latching_bank_register is a +2's, and a 48K has no bank register to latch: write false"
    );
    assert_eq!(
        refused(&mut session, &plus2, json!({ "psg.selected": 16 })),
        "psg.selected selects one of the 16 registers; write 0 to 15"
    );
    session.set(&plus2, json!({ "bank_register": 0x17, "psg.selected": 15 }));
    assert_eq!(session.inspect(&plus2, "bank_register"), 0x17);
}

// A processor selects a RAM configuration by writing &C0 and its number, and
// "Ram management" (Kevin Thacker's cpctech),
// https://web.archive.org/web/20260511001355/https://cpctech.cpcwiki.de/docs/rampage.html, gives the blocks each puts
// where: configuration 0 the first 64K's 0, 1, 2 and 3; 2 the second 64K's,
// all four; 4 the second's block 0 at &4000, among the first's 0, 2 and 3.
#[test]
fn setting_the_ram_configuration_moves_the_banking() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    session.set(&handle, json!({ "mmr": 0xC4 }));
    session.poke(&handle, json!("&4000"), "A5");
    session.set(&handle, json!({ "mmr": 0xC0 }));
    assert_eq!(session.peek(&handle, json!("&4000"), 1), "00");
    session.set(
        &handle,
        json!({ "mmr": 0xC2, "gate_array.lower_rom_enabled": false }),
    );
    assert_eq!(session.peek(&handle, json!("&0000"), 1), "A5");
    session.set(&handle, json!({ "mmr": 0xC4 }));
    assert_eq!(session.peek(&handle, json!("&4000"), 1), "A5");
}

// When a CPC's upper ROM is enabled "all CPU read operations between #C000 to
// #FFFF will read the ROM" and "all CPU write operations between #C000 to
// #FFFF will affect the 'underlying' RAM", as its lower ROM does at #0000 to
// #3FFF: "The Gate Array" (Grim), Upper ROM and Lower ROM,
// https://web.archive.org/web/20260710174425/https://www.grimware.org/doku.php/documentations/devices/gatearray. A
// Spectrum's ROM takes no write at all.
#[test]
fn memory_is_read_and_written_as_the_processor_would() {
    let roms = Roms::programmed("cpc464.rom", &[0x11, 0x22, 0x33]);
    roms.write_at("cpc464.rom", 0x4000, &[0x44]);
    let mut session = Session::start(&roms);
    let cpc = session.open("cpc464");
    assert_eq!(session.peek(&cpc, json!(0), 3), "112233");
    session.poke(&cpc, json!("#0001"), "AB CD");
    assert_eq!(session.peek(&cpc, json!("$0000"), 3), "112233");
    session.set(&cpc, json!({ "gate_array.lower_rom_enabled": false }));
    assert_eq!(session.peek(&cpc, json!("0x0000"), 3), "00ABCD");
    assert_eq!(session.peek(&cpc, json!("&C000"), 1), "44");
    session.poke(&cpc, json!("&C000"), "EE");
    assert_eq!(session.peek(&cpc, json!("&C000"), 1), "44");
    session.set(&cpc, json!({ "gate_array.upper_rom_enabled": false }));
    assert_eq!(session.peek(&cpc, json!("&C000"), 1), "EE");
    let spectrum = session.open("spectrum48");
    session.poke(&spectrum, json!(0), "FF");
    session.poke(&spectrum, json!(0x8000), "FF");
    assert_eq!(session.peek(&spectrum, json!(0), 1), "00");
    assert_eq!(session.peek(&spectrum, json!("&8000"), 1), "FF");
}

#[test]
fn memory_ends_at_ffff_and_says_so() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    assert_eq!(session.peek(&handle, json!("&FFFF"), 1).len(), 2);
    assert_eq!(
        session.refusal(
            "peek",
            json!({ "handle": handle, "address": "&FFF0", "length": 17 })
        ),
        "17 bytes from &FFF0 run past &FFFF, the end of the processor's memory; give at most 16 \
         from there"
    );
    for length in [-1, 0, 4097] {
        assert_eq!(
            session.refusal(
                "peek",
                json!({ "handle": handle, "address": 0, "length": length })
            ),
            format!("give 1 to 4096 bytes, not {length}")
        );
    }
    for address in [
        json!(65536),
        json!("C000"),
        json!("&10000"),
        json!("&"),
        json!("&+12"),
    ] {
        let refusal = session.refusal("peek", json!({ "handle": handle, "address": address }));
        assert!(
            refusal.ends_with(
                "an address is a number from 0 to 65535, or hexadecimal from &0000 to &FFFF, \
                 written with &, #, $ or 0x before it; \"cpu.sp\" or \"cpu.pc\" stands for the \
                 address the register holds; or a location is a memory's name and an offset in \
                 it, in hexadecimal after &, #, $ or 0x, such as \"ram &1C000\""
            ),
            "{refusal}"
        );
    }
    assert_eq!(
        session.refusal(
            "poke",
            json!({ "handle": handle, "address": "&FFFF", "bytes": "0102" })
        ),
        "2 bytes from &FFFF run past &FFFF, the end of the processor's memory; give at most 1 \
         from there"
    );
    for bytes in ["ABC", "+F", "GG"] {
        assert_eq!(
            session.refusal(
                "poke",
                json!({ "handle": handle, "address": 0, "bytes": bytes })
            ),
            format!(
                "{bytes} is not bytes; write bytes as pairs of hexadecimal digits, such as 3E05C9 \
                 or 3E 05 C9"
            )
        );
    }
}

// A memory read by location, whatever the processor has paged in: a CPC's
// RAM under the lower ROM at &0000, and the second 64K's first bank, which
// RAM configuration 4 pages in at &4000 (cpctech's "Ram management"), at
// &10000; AMSDOS, upper ROM 7, while BASIC is selected; a +2's bank 7 while
// bank 0 stands at &C000, its bank n at n×&4000, and its ROM 1 while ROM 0 is
// paged in; and a 48K's RAM from 0 at &4000.
#[test]
fn peek_reads_a_memory_by_location_whatever_is_paged_in() {
    let roms = Roms::programmed("cpc6128.rom", &[0x11]);
    roms.write_at("amsdos.rom", 0x0006, &[0xAD]);
    roms.write_at("spectrumplus2-1.rom", 0x15F2, &[0xF2]);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    session.poke(&handle, json!(0), "AA");
    session.set(&handle, json!({ "mmr": 0xC4 }));
    session.poke(&handle, json!("&4000"), "BB");
    session.set(&handle, json!({ "mmr": 0xC0 }));
    let peek = |session: &mut Session, handle: &str, arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        session.answer("peek", arguments)
    };
    assert_eq!(
        peek(&mut session, &handle, json!({ "address": 0 })),
        json!({ "address": "&0000", "location": "lower rom &0000", "bytes": "11" })
    );
    for (given, length, location, bytes) in [
        ("ram &0000", 1, "ram &0000", "AA"),
        ("ram &10000", 2, "ram &10000", "BB00"),
        ("ram &1FFFF", 1, "ram &1FFFF", "00"),
        ("RAM #ffff", 1, "ram &FFFF", "00"),
        (" ram\t&0000 ", 1, "ram &0000", "AA"),
        ("upper  rom 7 &0006", 1, "upper rom 7 &0006", "AD"),
        ("upper rom 7 &0006", 1, "upper rom 7 &0006", "AD"),
        ("Lower ROM 0x0", 1, "lower rom &0000", "11"),
    ] {
        assert_eq!(
            peek(
                &mut session,
                &handle,
                json!({ "address": given, "length": length })
            ),
            json!({ "location": location, "bytes": bytes }),
            "{given}"
        );
    }
    let plus2 = session.open("spectrumplus2");
    session.set(&plus2, json!({ "bank_register": 7 }));
    session.poke(&plus2, json!("&C123"), "77");
    session.set(&plus2, json!({ "bank_register": 0 }));
    session.poke(&plus2, json!("&C123"), "00");
    assert_eq!(
        peek(&mut session, &plus2, json!({ "address": "ram &1C123" })),
        json!({ "location": "ram &1C123", "bytes": "77" })
    );
    assert_eq!(
        peek(&mut session, &plus2, json!({ "address": "&C123" })),
        json!({ "address": "&C123", "location": "ram &0123", "bytes": "00" })
    );
    assert_eq!(
        peek(&mut session, &plus2, json!({ "address": "rom 1 &15F2" })),
        json!({ "location": "rom 1 &15F2", "bytes": "F2" })
    );
    assert_eq!(
        peek(&mut session, &plus2, json!({ "address": "&15F2" })),
        json!({ "address": "&15F2", "location": "rom 0 &15F2", "bytes": "00" })
    );
    let spectrum = session.open("spectrum48");
    session.poke(&spectrum, json!("&4000"), "48");
    assert_eq!(
        peek(&mut session, &spectrum, json!({ "address": "ram &0000" })),
        json!({ "location": "ram &0000", "bytes": "48" })
    );
    let refused = |session: &mut Session, handle: &str, arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        session.refusal("peek", arguments)
    };
    assert_eq!(
        refused(
            &mut session,
            &handle,
            json!({ "address": "ram &1FFFF", "length": 2 })
        ),
        "2 bytes from ram &1FFFF run past ram &1FFFF, the end of ram; give at most 1 from there"
    );
    assert_eq!(
        refused(
            &mut session,
            &handle,
            json!({ "address": "upper rom 7 &3FFF", "length": 2 })
        ),
        "2 bytes from upper rom 7 &3FFF run past upper rom 7 &3FFF, the end of upper rom 7; give \
         at most 1 from there"
    );
    assert_eq!(
        refused(
            &mut session,
            &handle,
            json!({ "address": "ram &0000", "length": 4097 })
        ),
        "give 1 to 4096 bytes, not 4097"
    );
    assert_eq!(
        refused(&mut session, &handle, json!({ "address": "ram &20000" })),
        "\"ram &20000\" is past ram &1FFFF, the end of ram; give an offset of &1FFFF or below"
    );
    let cpc464 = session.open("cpc464");
    assert_eq!(
        refused(&mut session, &cpc464, json!({ "address": "ram &10000" })),
        "\"ram &10000\" is past ram &FFFF, the end of ram; give an offset of &FFFF or below"
    );
    assert_eq!(
        refused(
            &mut session,
            &cpc464,
            json!({ "address": "upper rom 7 &0000" })
        ),
        "\"upper rom 7 &0000\" names no memory a cpc464 has; its memories are \"ram\", \
         \"lower rom\", \"upper rom 0\""
    );
    assert_eq!(
        refused(&mut session, &spectrum, json!({ "address": "rom 1 &0000" })),
        "\"rom 1 &0000\" names no memory a spectrum48 has; its memories are \"ram\", \"rom\""
    );
    for given in ["ram 1C000", "ram &", "ram &1234567", "ram &G000"] {
        assert_eq!(
            refused(&mut session, &spectrum, json!({ "address": given })),
            format!(
                "\"{given}\" is not a location; a location is a memory's name and an offset in \
                 it, in hexadecimal after &, #, $ or 0x, such as \"ram &1C000\""
            )
        );
    }
}

// What each machine's locations name, as machine_open lists them: the RAM,
// then the ROMs, each to its last offset.
#[test]
fn machine_open_lists_the_memories_a_location_names() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    for (machine, memories) in [
        (
            "cpc6128",
            json!([
                { "name": "ram", "last": "&1FFFF" },
                { "name": "lower rom", "last": "&3FFF" },
                { "name": "upper rom 0", "last": "&3FFF" },
                { "name": "upper rom 7", "last": "&3FFF" },
            ]),
        ),
        (
            "cpc464",
            json!([
                { "name": "ram", "last": "&FFFF" },
                { "name": "lower rom", "last": "&3FFF" },
                { "name": "upper rom 0", "last": "&3FFF" },
            ]),
        ),
        (
            "spectrum48",
            json!([
                { "name": "ram", "last": "&BFFF" },
                { "name": "rom", "last": "&3FFF" },
            ]),
        ),
        (
            "spectrumplus2",
            json!([
                { "name": "ram", "last": "&1FFFF" },
                { "name": "rom 0", "last": "&3FFF" },
                { "name": "rom 1", "last": "&3FFF" },
            ]),
        ),
    ] {
        let opened = session.answer("machine_open", json!({ "machine": machine }));
        assert_eq!(opened["memories"], memories, "{machine}");
    }
}

// A cpc664 or a cpc6128 has its own one-headed drive on connector A and
// nothing on B, as cpc_connect_drive in colophon-emulator's cpc.h at 70f4f00
// says, and machine_open puts a drive on either connector in place of what
// is there. Its answer, its journal and the machine's own fields agree.
#[test]
fn machine_open_puts_the_drives_given_on_their_connectors() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let one_on_a = json!([{ "name": "A", "heads": 1 }]);
    for (machine, given, drives) in [
        ("cpc6128", None, one_on_a.clone()),
        ("cpc664", None, one_on_a),
        (
            "cpc6128",
            Some(json!({ "B": { "heads": 2 } })),
            json!([{ "name": "A", "heads": 1 }, { "name": "B", "heads": 2 }]),
        ),
        (
            "cpc664",
            Some(json!({ "B": { "heads": 1 }, "A": { "heads": 2 } })),
            json!([{ "name": "A", "heads": 2 }, { "name": "B", "heads": 1 }]),
        ),
        ("cpc464", None, json!([])),
        ("spectrum48", None, json!([])),
        ("spectrumplus2", None, json!([])),
    ] {
        let mut arguments = json!({ "machine": machine });
        if let Some(given) = given {
            arguments["drives"] = given;
        }
        let opened = session.answer("machine_open", arguments);
        assert_eq!(opened["drives"], drives, "{machine}");
        let handle = opened["handle"].as_str().unwrap().to_owned();
        let journal = session.answer("journal", json!({ "handle": handle }));
        let journaled = &journal["entries"][0]["arguments"]["drives"];
        let drives = drives.as_array().unwrap();
        if drives.is_empty() {
            assert!(journaled.is_null(), "{machine}: {journaled}");
            continue;
        }
        let mut connected = [false, false];
        for drive in drives {
            let name = drive["name"].as_str().unwrap();
            assert_eq!(journaled[name]["heads"], drive["heads"], "{machine}");
            let connector = usize::from(name == "B");
            connected[connector] = true;
            assert_eq!(
                session.inspect(&handle, &format!("drives[{connector}].heads")),
                drive["heads"]
            );
        }
        assert_eq!(journaled.as_object().unwrap().len(), drives.len());
        assert_eq!(
            session.inspect(&handle, "drive_connected"),
            json!(connected)
        );
    }
    let refused =
        |session: &mut Session, arguments: Value| session.refusal("machine_open", arguments);
    assert_eq!(
        refused(
            &mut session,
            json!({ "machine": "cpc464", "drives": { "A": { "heads": 1 } } })
        ),
        "a cpc464 is built without a disc interface, as the emulator's command line builds one \
         given no disc or drive; use a cpc664 or a cpc6128 for discs, or tape_insert for its \
         tapes"
    );
    assert_eq!(
        refused(
            &mut session,
            json!({ "machine": "spectrum48", "drives": {} })
        ),
        "a spectrum48 has no disc drive; use a cpc664 or a cpc6128 for discs, and tape_insert for \
         a Spectrum's tapes"
    );
    for heads in [0, 3] {
        assert_eq!(
            refused(
                &mut session,
                json!({ "machine": "cpc6128", "drives": { "B": { "heads": heads } } })
            ),
            format!(
                "drives gives B a drive of {heads} heads, and a CPC's drive has 1 or 2; give one \
                 of those"
            )
        );
    }
    assert_eq!(
        refused(
            &mut session,
            json!({
                "machine": "cpc6128",
                "drives": { "B": { "heads": 2 } },
                "state": roms.0.join("kept.state"),
            })
        ),
        "give drives or state, not both: a state file opens with the drives it was kept with"
    );
    let unknown = refused(
        &mut session,
        json!({ "machine": "cpc6128", "drives": { "C": { "heads": 1 } } }),
    );
    assert!(
        unknown.contains("`A`") && unknown.contains("`B`"),
        "{unknown}"
    );
}

// The RAM written by location, as peek reads it, whatever is paged in: a
// CPC's under the lower ROM at &0000, and across the end of the first 64K
// into the second's first block, which RAM configuration 4 pages in at &4000
// among the first's blocks 0, 2 and 3 (cpctech's "Ram management"); and a
// +2's bank 7, which its bank register pages in at &C000.
#[test]
fn poke_writes_the_ram_by_location_whatever_is_paged_in() {
    let roms = Roms::programmed("cpc6128.rom", &[0x11]);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    let poke = |session: &mut Session, handle: &str, arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        session.answer("poke", arguments)
    };
    assert_eq!(
        poke(
            &mut session,
            &handle,
            json!({ "address": "ram &0000", "bytes": "AA" })
        ),
        json!({ "location": "ram &0000", "length": 1 })
    );
    assert_eq!(
        poke(
            &mut session,
            &handle,
            json!({ "address": "ram #FFFF", "bytes": "BB CC DD" })
        ),
        json!({ "location": "ram &FFFF", "length": 3 })
    );
    assert_eq!(session.peek(&handle, json!(0), 1), "11");
    session.set(
        &handle,
        json!({
            "gate_array.lower_rom_enabled": false,
            "gate_array.upper_rom_enabled": false,
            "mmr": 0xC4
        }),
    );
    assert_eq!(session.peek(&handle, json!(0), 1), "AA");
    assert_eq!(session.peek(&handle, json!("&FFFF"), 1), "BB");
    assert_eq!(session.peek(&handle, json!("&4000"), 2), "CCDD");
    let journal = session.answer("journal", json!({ "handle": handle }));
    assert_eq!(
        (
            &journal["entries"][1]["arguments"],
            &journal["entries"][2]["arguments"]
        ),
        (
            &json!({ "address": "ram &0000", "bytes": "AA" }),
            &json!({ "address": "ram &FFFF", "bytes": "BB CC DD" })
        )
    );
    let refused = |session: &mut Session, handle: &str, arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        session.refusal("poke", arguments)
    };
    assert_eq!(
        refused(
            &mut session,
            &handle,
            json!({ "address": "ram &1FFFF", "bytes": "0102" })
        ),
        "2 bytes from ram &1FFFF run past ram &1FFFF, the end of ram; give at most 1 from there"
    );
    assert_eq!(
        refused(
            &mut session,
            &handle,
            json!({ "address": "ram &0000", "bytes": "00".repeat(4097) })
        ),
        "give 1 to 4096 bytes, not 4097"
    );
    assert_eq!(
        refused(
            &mut session,
            &handle,
            json!({ "address": "upper rom 7 &0000", "bytes": "00" })
        ),
        "upper rom 7 is a ROM, which a write leaves as it was; give a location in ram, or an \
         address, which a CPC writes to the RAM beneath its ROMs"
    );
    for (location, bytes) in [("ram &0000", "AA"), ("ram &1FFFF", "00")] {
        assert_eq!(
            session.answer("peek", json!({ "handle": handle, "address": location }))["bytes"],
            bytes
        );
    }
    let plus2 = session.open("spectrumplus2");
    assert_eq!(
        refused(
            &mut session,
            &plus2,
            json!({ "address": "rom 1 &0000", "bytes": "00" })
        ),
        "rom 1 is a ROM, which a write leaves as it was; give a location in ram"
    );
    poke(
        &mut session,
        &plus2,
        json!({ "address": "ram &1C000", "bytes": "77" }),
    );
    assert_eq!(session.peek(&plus2, json!("&C000"), 1), "00");
    session.set(&plus2, json!({ "bank_register": 7 }));
    assert_eq!(session.peek(&plus2, json!("&C000"), 1), "77");
}

// An answer to an address gives the location its first byte was at, as a
// match gives it, unless the address can reach no other byte. On a 6128 any
// address can: the lower ROM at &0000 while it is enabled; at &C000 the upper
// ROM selected, AMSDOS at 7, or ROM 0 for one not fitted, since "BASIC will
// be selected if an attempt is made to select a rom which is not connected"
// (cpctech's "Expansion ROM Selection",
// https://web.archive.org/web/20190604090025/http://cpctech.cpc-live.com/docs/exprom.html);
// and at &4000 the second 64K's block 3 under RAM configuration 7, and the
// first 64K's block 3 under configuration 3 (cpctech's "Ram management"). A
// 464 pages only its ROMs, which answer reads; a +2 holds banks 5 and 2 at
// &4000 and &8000 whatever it pages; a 48K pages nothing.
#[test]
fn peek_and_poke_at_an_address_give_the_location_where_it_can_change() {
    let roms = Roms::programmed("cpc6128.rom", &[0x11]);
    let mut session = Session::start(&roms);
    let cpc = session.open("cpc6128");
    let at = |session: &mut Session, handle: &str, tool: &str, arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        session.answer(tool, arguments)
    };
    assert_eq!(
        at(&mut session, &cpc, "peek", json!({ "address": 0 })),
        json!({ "address": "&0000", "location": "lower rom &0000", "bytes": "11" })
    );
    assert_eq!(
        at(
            &mut session,
            &cpc,
            "poke",
            json!({ "address": 0, "bytes": "AA" })
        ),
        json!({ "address": "&0000", "location": "ram &0000", "length": 1 })
    );
    for (number, location) in [
        (0, "upper rom 0 &0000"),
        (7, "upper rom 7 &0000"),
        (5, "upper rom 0 &0000"),
    ] {
        session.set(
            &cpc,
            json!({ "gate_array.upper_rom_enabled": true, "upper_rom_number": number }),
        );
        assert_eq!(
            at(&mut session, &cpc, "peek", json!({ "address": "&C000" }))["location"],
            location
        );
    }
    session.set(
        &cpc,
        json!({
            "gate_array.lower_rom_enabled": false,
            "gate_array.upper_rom_enabled": false,
            "mmr": 0xC7
        }),
    );
    assert_eq!(
        at(
            &mut session,
            &cpc,
            "poke",
            json!({ "address": "&421E", "bytes": "5A" })
        ),
        json!({ "address": "&421E", "location": "ram &1C21E", "length": 1 })
    );
    assert_eq!(
        at(&mut session, &cpc, "peek", json!({ "address": "&421E" })),
        json!({ "address": "&421E", "location": "ram &1C21E", "bytes": "5A" })
    );
    session.set(&cpc, json!({ "mmr": 0xC3 }));
    assert_eq!(
        at(&mut session, &cpc, "peek", json!({ "address": "&4000" }))["location"],
        "ram &C000"
    );
    session.set(&cpc, json!({ "mmr": 0xC0 }));
    assert_eq!(
        at(&mut session, &cpc, "peek", json!({ "address": "&421E" })),
        json!({ "address": "&421E", "location": "ram &421E", "bytes": "00" })
    );
    let cpc464 = session.open("cpc464");
    for (tool, arguments, location) in [
        ("peek", json!({ "address": 0 }), json!("lower rom &0000")),
        ("peek", json!({ "address": "&BFFF" }), Value::Null),
        ("peek", json!({ "address": "&4000" }), Value::Null),
        ("poke", json!({ "address": 0, "bytes": "AA" }), Value::Null),
        (
            "poke",
            json!({ "address": "&C000", "bytes": "AA" }),
            Value::Null,
        ),
    ] {
        let answer = at(&mut session, &cpc464, tool, arguments.clone());
        assert_eq!(answer["location"], location, "{tool} {arguments}");
    }
    session.set(&cpc464, json!({ "gate_array.upper_rom_enabled": false }));
    assert_eq!(
        at(&mut session, &cpc464, "peek", json!({ "address": "&C000" }))["location"],
        "ram &C000"
    );
    let plus2 = session.open("spectrumplus2");
    for (tool, arguments, location) in [
        ("peek", json!({ "address": 0 }), json!("rom 0 &0000")),
        (
            "poke",
            json!({ "address": "&3FFF", "bytes": "AA" }),
            json!("rom 0 &3FFF"),
        ),
        ("peek", json!({ "address": "&4000" }), Value::Null),
        (
            "poke",
            json!({ "address": "&BFFF", "bytes": "AA" }),
            Value::Null,
        ),
        ("peek", json!({ "address": "&C000" }), json!("ram &0000")),
    ] {
        let answer = at(&mut session, &plus2, tool, arguments.clone());
        assert_eq!(answer["location"], location, "{tool} {arguments}");
    }
    let spectrum = session.open("spectrum48");
    for address in [0, 0x4000, 0xFFFF] {
        assert_eq!(
            at(
                &mut session,
                &spectrum,
                "peek",
                json!({ "address": address })
            )
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
            ["address", "bytes"]
        );
    }
}

// A read may start at the address SP or PC holds as it is made, and runs on
// past &FFFF to &0000 as the processor's addresses do; spans of one length
// at SP, at PC and at an address are three spans.
#[test]
fn a_read_may_start_where_sp_or_pc_points_and_wraps_past_ffff() {
    let roms = Roms::programmed("spectrum48.rom", &[LD_BC, 0x34, 0x12, NOP]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.poke(&handle, json!("&FFFF"), "AB");
    session.set(&handle, json!({ "cpu.sp": "&FFFF", "cpu.pc": 3 }));
    let peek = |session: &mut Session, address: &str, length: u16| {
        session.answer(
            "peek",
            json!({ "handle": handle, "address": address, "length": length }),
        )
    };
    let at_sp = json!({ "address": "&FFFF", "bytes": "AB0134" });
    let at_pc = json!({ "address": "&0003", "bytes": "00" });
    assert_eq!(peek(&mut session, "cpu.sp", 3), at_sp);
    assert_eq!(peek(&mut session, "cpu.pc", 1), at_pc);
    let listed = session.answer(
        "disassemble",
        json!({ "handle": handle, "address": "cpu.pc", "instructions": 1 }),
    );
    assert_eq!(
        listed["instructions"],
        json!([{ "address": "&0003", "bytes": "00", "text": "NOP" }])
    );
    let span = |address: Value| json!({ "address": address, "length": 3 });
    let capture =
        json!({ "memory": [span(json!("cpu.sp")), span(json!("cpu.pc")), span(json!(0))] });
    let ran = session.run(
        &handle,
        json!({ "ticks": 1, "gather": [{ "execute": 3, "capture": capture }] }),
    );
    assert_eq!(
        ran["gathered"][0]["captured"],
        json!({ "memory": [
            at_sp,
            { "address": "&0003", "bytes": "000000" },
            { "address": "&0000", "bytes": "013412" },
        ] }),
        "{ran}"
    );
}

// CALL, CALL NZ, JP and LD HL each hold an address after the opcode, low
// byte first: "The first n operand after the op code is the low-order byte"
// (UM0080, LD dd, nn), and CALL and JP say the same of theirs. &146F's two
// bytes are found after each, and alone, as a table of addresses holds them.
const REFERRING: [u8; 14] = [
    CALL, 0x6F, 0x14, CALL_NZ, 0x6F, 0x14, JP, 0x6F, 0x14, LD_HL, 0x6F, 0x14, 0x6F, 0x14,
];

#[test]
fn find_lists_where_bytes_and_text_lie_lowest_first() {
    let roms = Roms::programmed("spectrum48.rom", &REFERRING);
    roms.write_at("spectrum48.rom", 0x20, b"READ\xD9READYready");
    roms.write_at("spectrum48.rom", 0x40, &[0xAA; 3]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.poke(&handle, json!("&FFFE"), "ABCD");
    let mut find = |arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        session.answer("find", arguments)
    };
    let referring =
        json!({ "addresses": ["&0001", "&0004", "&0007", "&000A", "&000C"], "count": 5 });
    assert_eq!(find(json!({ "bytes": "6F 14" })), referring);
    assert_eq!(find(json!({ "bytes": "6F14" })), referring);
    assert_eq!(
        find(json!({ "bytes": "CD ?? 14" })),
        json!({ "addresses": ["&0000"], "count": 1 })
    );
    // A match lies wholly within the range: the LD's operand runs past it.
    assert_eq!(
        find(json!({ "bytes": "6F 14", "address": 2, "to": "&000A" })),
        json!({ "addresses": ["&0004", "&0007"], "count": 2 })
    );
    // Bit 7 is ignored, and case is not.
    assert_eq!(
        find(json!({ "text": "READY" })),
        json!({ "addresses": ["&0020", "&0025"], "count": 2 })
    );
    assert_eq!(
        find(json!({ "text": "ready" })),
        json!({ "addresses": ["&002A"], "count": 1 })
    );
    assert_eq!(
        find(json!({ "bytes": "AA AA" })),
        json!({ "addresses": ["&0040", "&0041"], "count": 2 })
    );
    assert_eq!(
        find(json!({ "bytes": "AB CD" })),
        json!({ "addresses": ["&FFFE"], "count": 1 })
    );
}

// The stand-in's 16K are all 0, so 00 is found at each address to &3FFF.
#[test]
fn find_lists_the_first_256_and_says_where_the_rest_begin() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let mut find = |arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        session.answer("find", arguments)
    };
    let addresses = |from: u16| -> Vec<Value> { (from..from + 256).map(ampersand).collect() };
    assert_eq!(
        find(json!({ "bytes": "00", "to": "&3FFF" })),
        json!({ "addresses": addresses(0), "count": 0x4000, "next": "&0100" })
    );
    assert_eq!(
        find(json!({ "bytes": "00", "address": "&0100", "to": "&3FFF" })),
        json!({ "addresses": addresses(0x100), "count": 0x3F00, "next": "&0200" })
    );
    assert_eq!(
        find(json!({ "bytes": "00", "address": "&3F00", "to": "&3FFF" })),
        json!({ "addresses": addresses(0x3F00), "count": 256 })
    );
}

// Memory is searched as peek reads it, through a CPC's ROMs: the lower ROM
// at &0000 while it is enabled, and the RAM beneath it while it is not.
#[test]
fn find_searches_memory_as_the_processor_reads_it() {
    let roms = Roms::programmed("cpc464.rom", &REFERRING[..3]);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    session.poke(&handle, json!("&0010"), "CD6F14");
    let arguments = json!({ "handle": handle, "bytes": "CD 6F 14", "to": "&3FFF" });
    assert_eq!(
        session.answer("find", arguments.clone()),
        json!({ "addresses": ["&0000"], "count": 1 })
    );
    session.set(&handle, json!({ "gate_array.lower_rom_enabled": false }));
    assert_eq!(
        session.answer("find", arguments),
        json!({ "addresses": ["&0010"], "count": 1 })
    );
}

// By location, a 6128's RAM is searched whatever is paged in: beneath the
// enabled lower ROM, and on into the second 64K, whose last byte ends the
// search unless to ends it sooner. Configuration 4 puts that 64K's first
// block at &4000, and 7 its last ("Ram management", cpctech). With the ROMs
// disabled and configuration 0, the base 64K is what the processor reads,
// and a search of either finds the same. A +2's bank 7 is searched while
// bank 0 stands at &C000, and a location as to alone starts the search at
// the first of its memory.
#[test]
fn find_searches_a_memory_by_location_whatever_is_paged_in() {
    let roms = Roms::programmed("cpc6128.rom", &REFERRING[..3]);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    session.poke(&handle, json!("&0010"), "CD6F14");
    session.poke(&handle, json!("&FFFF"), "CD");
    session.set(&handle, json!({ "mmr": 0xC4 }));
    session.poke(&handle, json!("&4000"), "6F14");
    session.set(&handle, json!({ "mmr": 0xC7 }));
    session.poke(&handle, json!("&7FFD"), "CD6F14");
    session.set(&handle, json!({ "mmr": 0xC0 }));
    let find = |session: &mut Session, handle: &str, arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        session.answer("find", arguments)
    };
    assert_eq!(
        find(
            &mut session,
            &handle,
            json!({ "bytes": "CD 6F 14", "to": "&3FFF" })
        ),
        json!({ "addresses": ["&0000"], "count": 1 })
    );
    assert_eq!(
        find(
            &mut session,
            &handle,
            json!({ "bytes": "CD 6F 14", "address": "ram &0000" })
        ),
        json!({
            "locations": ["ram &0010", "ram &FFFF", "ram &1FFFD"],
            "count": 3
        })
    );
    assert_eq!(
        find(
            &mut session,
            &handle,
            json!({ "bytes": "CD 6F 14", "to": "ram &10001" })
        ),
        json!({ "locations": ["ram &0010", "ram &FFFF"], "count": 2 })
    );
    assert_eq!(
        find(
            &mut session,
            &handle,
            json!({ "bytes": "CD 6F 14", "address": "ram &0011", "to": "ram &10000" })
        ),
        json!({ "locations": [], "count": 0 })
    );
    let addresses: Vec<Value> = (0x10002..0x10102)
        .map(|address| json!(format!("ram &{address:05X}")))
        .collect();
    assert_eq!(
        find(
            &mut session,
            &handle,
            json!({ "bytes": "00", "address": "ram &10000" })
        ),
        json!({ "locations": addresses, "count": 0x10000 - 5, "next": "ram &10102" })
    );
    assert_eq!(
        find(
            &mut session,
            &handle,
            json!({ "bytes": "CD 6F 14", "address": "lower rom &0000" })
        ),
        json!({ "locations": ["lower rom &0000"], "count": 1 })
    );
    session.set(
        &handle,
        json!({ "gate_array.lower_rom_enabled": false, "gate_array.upper_rom_enabled": false }),
    );
    let alone = json!({ "addresses": ["&0010"], "count": 1 });
    assert_eq!(
        find(&mut session, &handle, json!({ "bytes": "CD 6F 14" })),
        alone
    );
    assert_eq!(
        find(
            &mut session,
            &handle,
            json!({ "bytes": "CD 6F 14", "address": "ram &0000", "to": "ram &FFFF" })
        ),
        json!({ "locations": ["ram &0010"], "count": 1 })
    );
    let plus2 = session.open("spectrumplus2");
    session.set(&plus2, json!({ "bank_register": 7 }));
    session.poke(&plus2, json!("&D000"), "C9");
    session.set(&plus2, json!({ "bank_register": 0 }));
    assert_eq!(
        find(
            &mut session,
            &plus2,
            json!({ "bytes": "C9", "address": "ram &1C000" })
        ),
        json!({ "locations": ["ram &1D000"], "count": 1 })
    );
    assert_eq!(
        find(
            &mut session,
            &plus2,
            json!({ "bytes": "C9", "address": "&C000" })
        ),
        json!({ "addresses": [], "count": 0 })
    );
}

#[test]
fn find_says_what_would_have_worked() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let mut refused = |arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        session.refusal("find", arguments)
    };
    let one_of_two = "give bytes or text, exactly one: {\"bytes\": \"CD ?? 14\"} finds those \
                      bytes, ?? matching any byte, and {\"text\": \"READY\"} finds that text, \
                      bit 7 ignored";
    assert_eq!(refused(json!({})), one_of_two);
    assert_eq!(refused(json!({ "bytes": "00", "text": "A" })), one_of_two);
    for bytes in ["CD ?", "?0", "XYZ"] {
        assert_eq!(
            refused(json!({ "bytes": bytes })),
            format!(
                "{bytes} is not bytes; write bytes as pairs of hexadecimal digits, with ?? for \
                 any byte, such as CD ?? 14"
            )
        );
    }
    assert_eq!(
        refused(json!({ "bytes": "" })),
        "bytes holds 0 bytes; give 1 to 256"
    );
    assert_eq!(
        refused(json!({ "bytes": "00".repeat(257) })),
        "bytes holds 257 bytes; give 1 to 256"
    );
    assert_eq!(
        refused(json!({ "text": "café" })),
        "text holds é, which is not ASCII; give ASCII characters only"
    );
    assert_eq!(
        refused(json!({ "text": "" })),
        "text holds 0 characters; give 1 to 256"
    );
    assert_eq!(
        refused(json!({ "text": "A".repeat(257) })),
        "text holds 257 characters; give 1 to 256"
    );
    assert_eq!(
        refused(json!({ "bytes": "00", "address": "&8000", "to": "&4000" })),
        "to &4000 is below address &8000; give a to of &8000 or above"
    );
    let either = "an address is a number from 0 to 65535, or hexadecimal from &0000 to &FFFF, \
                  written with &, #, $ or 0x before it; or a location is a memory's name and an \
                  offset in it, in hexadecimal after &, #, $ or 0x, such as \"ram &1C000\"";
    assert_eq!(
        refused(json!({ "bytes": "00", "address": 65536 })),
        format!("address 65536 is past &FFFF; {either}")
    );
    assert_eq!(
        refused(json!({ "bytes": "00", "to": "cpu.sp" })),
        format!("to \"cpu.sp\" is not an address; {either}")
    );
    assert_eq!(
        refused(json!({ "bytes": "00", "to": "&10000" })),
        format!("to \"&10000\" is not an address; {either}")
    );
    assert_eq!(
        refused(json!({ "bytes": "00", "address": 0, "to": "ram &0010" })),
        "address is an address and the other end a location; give address and to alike, both \
         addresses or both locations in one memory"
    );
    assert_eq!(
        refused(json!({ "bytes": "00", "address": "rom &0000", "to": "ram &0010" })),
        "address is in rom and to in ram; give both in one memory"
    );
    assert_eq!(
        refused(json!({ "bytes": "00", "address": "ram &0010", "to": "ram &000F" })),
        "to ram &000F is below address ram &0010; give a to of ram &0010 or above"
    );
    let found = session.answer(
        "find",
        json!({ "handle": handle, "bytes": "?? ".repeat(256), "to": "&00FF" }),
    );
    assert_eq!(found["count"], 1, "{found}");
    let found = session.answer(
        "find",
        json!({ "handle": handle, "text": "\u{0}".repeat(256), "to": "&00FF" }),
    );
    assert_eq!(found["count"], 1, "{found}");
    let cpc464 = session.open("cpc464");
    let mut refused = |arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(cpc464);
        session.refusal("find", arguments)
    };
    assert_eq!(
        refused(json!({ "bytes": "00", "address": "ram &10000" })),
        "address \"ram &10000\" is past ram &FFFF, the end of ram; give an offset of &FFFF or \
         below"
    );
    assert_eq!(
        refused(json!({ "bytes": "00", "address": "ram &0000", "to": "ram &10000" })),
        "to \"ram &10000\" is past ram &FFFF, the end of ram; give an offset of &FFFF or below"
    );
}

fn compare(session: &mut Session, handle: &str, arguments: Value) -> Value {
    let mut arguments = arguments;
    arguments["handle"] = json!(handle);
    session.answer("compare", arguments)
}

fn uncompared(session: &mut Session, handle: &str, arguments: Value) -> String {
    let mut arguments = arguments;
    arguments["handle"] = json!(handle);
    session.refusal("compare", arguments)
}

fn difference(location: &str, bytes: &str, against: &str) -> Value {
    json!({ "location": location, "bytes": bytes, "against": against })
}

// A CPC's RAM compared by location, whatever is paged in: under the lower
// ROM at &0000, and from the end of the base 64K on into the second 64K's
// first block, which RAM configuration 4 pages in at &4000 ("Ram
// management", cpctech).
#[test]
fn compare_lists_where_a_cpcs_ram_differs_from_a_state_kept_from_it() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    let before = keep(&mut session, &handle);
    for (location, bytes) in [("ram &0000", "AA00BBCC"), ("ram &FFFF", "11")] {
        session.answer(
            "poke",
            json!({ "handle": handle, "address": location, "bytes": bytes }),
        );
    }
    session.set(&handle, json!({ "mmr": 0xC4 }));
    session.poke(&handle, json!("&4000"), "22");
    let whole = json!({
        "differences": [
            difference("ram &0000", "AA", "00"),
            difference("ram &0002", "BBCC", "0000"),
            difference("ram &FFFF", "1122", "0000"),
        ],
        "count": 5,
    });
    assert_eq!(
        compare(&mut session, &handle, json!({ "state": before })),
        whole
    );
    session.set(&handle, json!({ "mmr": 0xC0 }));
    assert_eq!(
        compare(&mut session, &handle, json!({ "state": before })),
        whole
    );
    assert_eq!(
        compare(
            &mut session,
            &handle,
            json!({ "state": before, "location": "ram &0003", "to": "ram &FFFF" })
        ),
        json!({
            "differences": [
                difference("ram &0003", "CC", "00"),
                difference("ram &FFFF", "11", "00"),
            ],
            "count": 2,
        })
    );
    assert_eq!(
        compare(
            &mut session,
            &handle,
            json!({ "state": before, "location": "ram &FFFF", "to": "ram &1FFFF" })
        ),
        json!({
            "differences": [difference("ram &FFFF", "1122", "0000")],
            "count": 2,
        })
    );
    assert_eq!(
        compare(
            &mut session,
            &handle,
            json!({ "state": before, "location": "ram &1FFFF" })
        ),
        json!({ "differences": [], "count": 0 })
    );
    assert_eq!(
        compare(
            &mut session,
            &handle,
            json!({ "state": before, "location": "upper rom 7 &0000" })
        ),
        json!({ "differences": [], "count": 0 })
    );
    let after = keep(&mut session, &handle);
    assert_eq!(
        compare(&mut session, &handle, json!({ "state": after })),
        json!({ "differences": [], "count": 0 })
    );
    restore(&mut session, &handle, &before);
    assert_eq!(
        compare(&mut session, &handle, json!({ "state": after })),
        json!({
            "differences": [
                difference("ram &0000", "00", "AA"),
                difference("ram &0002", "0000", "BBCC"),
                difference("ram &FFFF", "0000", "1122"),
            ],
            "count": 5,
        })
    );
}

// A Spectrum's RAM compared from its first byte, a 48K's at &4000 and a
// +2's bank 0, on to its last, a +2's eight banks in order, so that bank 7
// is compared while bank 0 stands at &C000.
#[test]
fn compare_lists_where_a_spectrums_ram_differs_bank_by_bank() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let spectrum = session.open("spectrum48");
    let before = keep(&mut session, &spectrum);
    session.poke(&spectrum, json!("&4000"), "48");
    session.poke(&spectrum, json!("&FFFF"), "FF");
    assert_eq!(
        compare(&mut session, &spectrum, json!({ "state": before })),
        json!({
            "differences": [
                difference("ram &0000", "48", "00"),
                difference("ram &BFFF", "FF", "00"),
            ],
            "count": 2,
        })
    );
    let plus2 = session.open("spectrumplus2");
    let before = keep(&mut session, &plus2);
    session.set(&plus2, json!({ "bank_register": 7 }));
    session.poke(&plus2, json!("&C123"), "77");
    session.set(&plus2, json!({ "bank_register": 0 }));
    session.poke(&plus2, json!("&8000"), "22");
    assert_eq!(
        compare(&mut session, &plus2, json!({ "state": before })),
        json!({
            "differences": [
                difference("ram &8000", "22", "00"),
                difference("ram &1C123", "77", "00"),
            ],
            "count": 2,
        })
    );
}

#[test]
fn compare_lists_the_first_256_runs_and_2048_bytes_and_says_where_the_rest_begin() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    let before = keep(&mut session, &handle);
    session.poke(&handle, json!("&4000"), &"FF00".repeat(300));
    session.poke(&handle, json!("&8000"), &"FF".repeat(3000));
    session.poke(&handle, json!("&9000"), &"FF".repeat(2048));
    session.poke(&handle, json!("&9801"), "FF");
    let at = |offset: u16| format!("ram &{offset:04X}");
    let runs = |from: u16, runs: u16| -> Vec<Value> {
        (0..runs)
            .map(|run| difference(&at(from + 2 * run), "FF", "00"))
            .collect()
    };
    let filled = |location: &str, bytes: usize| {
        difference(location, &"FF".repeat(bytes), &"00".repeat(bytes))
    };
    let mut compare = |arguments: Value| {
        let mut arguments = arguments;
        arguments["state"] = json!(before);
        compare(&mut session, &handle, arguments)
    };
    assert_eq!(
        compare(json!({})),
        json!({ "differences": runs(0x4000, 256), "count": 300 + 3000 + 2048 + 1, "next": "ram &4200" })
    );
    assert_eq!(
        compare(json!({ "location": "ram &4200", "to": "ram &7FFF" })),
        json!({ "differences": runs(0x4200, 44), "count": 44 })
    );
    assert_eq!(
        compare(json!({ "location": "ram &8000", "to": "ram &8FFF" })),
        json!({ "differences": [filled("ram &8000", 2048)], "count": 3000, "next": "ram &8800" })
    );
    assert_eq!(
        compare(json!({ "location": "ram &8800", "to": "ram &8FFF" })),
        json!({ "differences": [filled("ram &8800", 952)], "count": 952 })
    );
    assert_eq!(
        compare(json!({ "location": "ram &4256", "to": "ram &8FFF" })),
        json!({
            "differences": [
                difference("ram &4256", "FF", "00"),
                filled("ram &8000", 2047),
            ],
            "count": 3001,
            "next": "ram &87FF",
        })
    );
    assert_eq!(
        compare(json!({ "location": "ram &9000" })),
        json!({ "differences": [filled("ram &9000", 2048)], "count": 2049, "next": "ram &9801" })
    );
    assert_eq!(
        compare(json!({ "location": "ram &9801", "to": "ram &FFFF" })),
        json!({ "differences": [difference("ram &9801", "FF", "00")], "count": 1 })
    );
}

// Each machine's memory is read by location, whatever it has paged in, and
// another machine is compared by the memory of the same name, as far as the
// smaller reaches; but only a machine that lays its memory out alike, so
// that a location names the same byte in both: a 48K's ram &0000 is its
// &4000, and a +2's its bank 0.
#[test]
fn compare_lists_where_two_machines_memories_differ_as_they_stand() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let first = session.open("cpc6128");
    let second = session.open("cpc6128");
    let cpc464 = session.open("cpc464");
    for (handle, location, bytes) in [(&first, "ram &FFFF", "1122"), (&second, "ram &4100", "33")] {
        session.answer(
            "poke",
            json!({ "handle": handle, "address": location, "bytes": bytes }),
        );
    }
    session.set(&second, json!({ "mmr": 0xC4 }));
    assert_eq!(
        compare(&mut session, &first, json!({ "other": second })),
        json!({
            "differences": [
                difference("ram &4100", "00", "33"),
                difference("ram &FFFF", "1122", "0000"),
            ],
            "count": 3,
        })
    );
    assert_eq!(
        compare(&mut session, &second, json!({ "other": first })),
        json!({
            "differences": [
                difference("ram &4100", "33", "00"),
                difference("ram &FFFF", "0000", "1122"),
            ],
            "count": 3,
        })
    );
    assert_eq!(
        compare(&mut session, &first, json!({ "other": first })),
        json!({ "differences": [], "count": 0 })
    );
    assert_eq!(
        compare(&mut session, &first, json!({ "other": cpc464 })),
        json!({ "differences": [difference("ram &FFFF", "11", "00")], "count": 1 })
    );
    assert_eq!(
        compare(&mut session, &cpc464, json!({ "other": first })),
        json!({ "differences": [difference("ram &FFFF", "00", "11")], "count": 1 })
    );
    assert_eq!(
        uncompared(
            &mut session,
            &first,
            json!({ "other": cpc464, "to": "ram &10000" })
        ),
        "to ram &10000 is past ram &FFFF, the end of the smaller ram; give a to of ram &FFFF or \
         below"
    );
    assert_eq!(
        uncompared(
            &mut session,
            &first,
            json!({ "other": cpc464, "location": "upper rom 7 &0000" })
        ),
        format!(
            "other {cpc464} is a cpc464, which has no upper rom 7; give other a machine that has \
             it"
        )
    );
    let forty_eight = session.open("spectrum48");
    let plus2 = session.open("spectrumplus2");
    for (handle, other, machine) in [
        (&forty_eight, &plus2, "spectrumplus2"),
        (&plus2, &forty_eight, "spectrum48"),
        (&first, &forty_eight, "spectrum48"),
        (&forty_eight, &cpc464, "cpc464"),
    ] {
        let this = handle.rsplit_once('-').unwrap().0;
        assert_eq!(
            uncompared(&mut session, handle, json!({ "other": other })),
            format!(
                "other {other} is a {machine}, whose memory a location reaches otherwise than a \
                 {this}'s; give other a CPC to compare a CPC with, or a Spectrum of the same model"
            )
        );
    }
    let other_plus2 = session.open("spectrumplus2");
    session.set(&plus2, json!({ "bank_register": 3 }));
    session.poke(&plus2, json!("&FFFF"), "33");
    assert_eq!(
        compare(&mut session, &other_plus2, json!({ "other": plus2 })),
        json!({ "differences": [difference("ram &FFFF", "00", "33")], "count": 1 })
    );
    assert_eq!(
        uncompared(&mut session, &first, json!({ "other": "cpc6128-9" })),
        format!(
            "no machine has the handle cpc6128-9; open handles: {first}, {second}, {cpc464}, \
             {forty_eight}, {plus2}, {other_plus2}"
        )
    );
}

#[test]
fn compare_says_what_would_have_worked() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    let other = session.open("cpc6128");
    let either = "give state or other, exactly one: {\"state\": \"state-1\"} compares with a \
                  state kept from this machine, and {\"other\": \"cpc6128-2\"} with another \
                  machine as it stands";
    assert_eq!(uncompared(&mut session, &handle, json!({})), either);
    assert_eq!(
        uncompared(
            &mut session,
            &handle,
            json!({ "state": "state-1", "other": other })
        ),
        either
    );
    assert_eq!(
        uncompared(&mut session, &handle, json!({ "state": "state-1" })),
        format!(
            "no state is named state-1; there are no states kept from {handle}; state_keep keeps \
             one"
        )
    );
    let others = keep(&mut session, &other);
    assert_eq!(
        uncompared(&mut session, &handle, json!({ "state": others })),
        format!(
            "{others} was kept from {other}; restore, save, drop or compare with it through \
             that machine's handle"
        )
    );
    let state = keep(&mut session, &handle);
    assert_eq!(
        uncompared(
            &mut session,
            &handle,
            json!({ "state": state, "location": "ram &1000", "to": "ram &0FFF" })
        ),
        "to ram &0FFF is below location ram &1000; give a to of ram &1000 or above"
    );
    assert_eq!(
        uncompared(
            &mut session,
            &handle,
            json!({ "state": state, "location": "ram &1000", "to": "lower rom &3FFF" })
        ),
        "location is in ram and to in lower rom; give both in one memory"
    );
    assert_eq!(
        uncompared(
            &mut session,
            &handle,
            json!({ "state": state, "location": "ram &20000" })
        ),
        "location \"ram &20000\" is past ram &1FFFF, the end of ram; give an offset of &1FFFF or \
         below"
    );
    for (named, given) in [("location", "&1000"), ("to", "cpu.pc")] {
        assert_eq!(
            uncompared(
                &mut session,
                &handle,
                json!({ "state": state, named: given })
            ),
            format!(
                "{named} \"{given}\" is not a location; a location is a memory's name and an \
                 offset in it, in hexadecimal after &, #, $ or 0x, such as \"ram &1C000\""
            )
        );
    }
}

// A snapshot of version 1, laid out by "Snapshot (.SNA) file format" (Kevin
// Thacker's cpctech), https://web.archive.org/web/20260721051400/https://cpctech.cpcwiki.de/docs/snapshot.html, each
// register a value of its own: the processor's from &11, "IFF0" and "IFF1" —
// the flip-flops the Z80's own manual calls IFF1 and IFF2 — at &1B and &1C,
// the Gate Array's pen and palette from &2E, its multi configuration at &40,
// the RAM configuration at &41, the 6845's from &42, the ROM selection at
// &55, the PPI's from &56, the PSG's from &5A, the size of the RAM dump in
// kilobytes at &6B, and the dump from &100. IFF0 clear and IFF1 set is a
// machine caught in its NMI handler.
fn cpc_snapshot(kilobytes: u16, version: u8) -> Vec<u8> {
    let mut snapshot = vec![0; 0x100 + usize::from(kilobytes) * 1024];
    snapshot[..8].copy_from_slice(b"MV - SNA");
    snapshot[0x10] = version;
    snapshot[0x11..0x1B]
        .copy_from_slice(&[0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0xD5, 0x3F]);
    snapshot[0x1B] = 0;
    snapshot[0x1C] = 1;
    snapshot[0x1D..0x25].copy_from_slice(&[0x12, 0x22, 0x42, 0x44, 0x00, 0xC0, 0x34, 0x12]);
    snapshot[0x25] = 1;
    snapshot[0x26..0x2E].copy_from_slice(&[0x92, 0x91, 0x94, 0x93, 0x96, 0x95, 0x98, 0x97]);
    snapshot[0x2E] = 5;
    for pen in 0..17 {
        snapshot[0x2F + pen] = 0x40 + u8::try_from(pen).unwrap();
    }
    // Mode 1 in its lowest two bits, and the lower and upper ROMs paged off by
    // bits 2 and 3, as "The Gate Array" (Grim), RMR, gives them; bit 7 set,
    // as cpctech's page asks, "for CPCEMU compatibility".
    snapshot[0x40] = 0x8D;
    snapshot[0x42] = 12;
    snapshot[0x43..0x55].copy_from_slice(&[
        63, 40, 46, 0x8E, 38, 0, 25, 30, 0, 7, 0, 0, 0x30, 0, 0, 0, 0, 0,
    ]);
    snapshot[0x55] = 7;
    snapshot[0x56..0x5A].copy_from_slice(&[0xA6, 0xB7, 0xC8, 0x82]);
    snapshot[0x5A] = 9;
    for register in 0..16 {
        snapshot[0x5B + register] = u8::try_from(register).unwrap();
    }
    snapshot[0x6B..0x6D].copy_from_slice(&kilobytes.to_le_bytes());
    snapshot[0x100 + 0x1234] = 0xC9;
    if kilobytes == 128 {
        snapshot[0x100 + 0x10000 + 0x0123] = 0xB4;
    }
    snapshot
}

// A CPC's snapshot is read for the fields of version 1, and the counters a
// version 3 carries are not, among them the 6845's character, row and line
// counters at &A9, &AB and &AC, and the Gate Array's interrupt counter at &B3
// ("Snapshot (.SNA) file format", cpctech). The machine starts its frame from
// the top, those counters and the monitor's beam at 0. The snapshot programs
// the firmware's screen: lines of 64 characters (R0 63), 64µs, 256 ticks at
// the Gate Array's 4MHz (Compendium ch. 4.1 and 4.4.4), rows of eight lines
// (R9 7), and the 6845's vertical sync at row 30 (R7), line 240. The Gate
// Array's frame sync begins a pixel after the end of the second of the
// 6845's line syncs within it, character 60 of line 241 (R2 46 and R3's
// width 14, ch. 16.2.2 and 16.2.3), and the monitor retraces once it has held
// a sync for 12µs (ch. 16.2.4, CPC_FRAME_SYNC_SAMPLES in the emulator's
// src/cpc.h), at character 8 of line 242, where the first run by frames ends
// with the NOP it stands in; the next takes a standard frame. The emulator's
// 6845 comes out of power-on having drawn nothing, so its first clock draws
// character 0 of line 0 rather than moving past it (has_drawn_a_character in
// its src/crtc.h), and character 8 of line 242 is drawn on clock 242 * 64 + 9.
// The beam's line is 0 from the retrace until the monitor sees a line's sync
// begin again, at character 52 of line 242, where the line pulse the frame sync
// inverts ends (ch. 16.2.2), and from line 246 at character 48, two after the
// 6845's; so it counts 312 - 242 + 1 = 71 lines past the 6845's line once a
// line's sync has begun, and 70 before it. Before the retrace it counts one
// past for the line's sync, and one more for a line sync the Gate Array raises
// two characters after the load, its own counter H06 counting from 0 as it
// stands at power-on (the emulator's src/gate_array.c).
#[test]
fn a_cpc_opened_from_its_snapshot_starts_its_frame_from_the_top() {
    let roms = Roms::all();
    let mut snapshot = cpc_snapshot(64, 3);
    for (offset, counter) in [(0xA9, 20), (0xAB, 10), (0xAC, 3), (0xB3, 30)] {
        snapshot[offset] = counter;
    }
    let path = roms.write("program.sna", &snapshot);
    let mut session = Session::start(&roms);
    let handle = session.open_from("cpc464", &path);
    let counters = ["crtc.c0", "crtc.c4", "crtc.c9", "gate_array.r52"];
    for path in counters.iter().chain(&["monitor.beam_x", "monitor.beam_y"]) {
        assert_eq!(session.inspect(&handle, path), 0, "{path}");
    }
    let beam_past_the_6845 = |session: &mut Session| {
        let line = session.inspect(&handle, "crtc.c4").as_u64().unwrap() * 8
            + session.inspect(&handle, "crtc.c9").as_u64().unwrap();
        (session.inspect(&handle, "monitor.beam_y").as_u64().unwrap() + 312 - line) % 312
    };
    for _ in 0..5 {
        session.run(&handle, json!({ "ticks": 11111 }));
        assert!((1..=2).contains(&beam_past_the_6845(&mut session)));
    }
    let first = session.run(&handle, json!({ "frames": 1 }));
    assert_eq!(first["frames"], 1, "{first}");
    let retrace = 242 * 256 + 9 * 4;
    assert!(
        (retrace..retrace + 5).contains(&first["tick"].as_u64().unwrap()),
        "{first}"
    );
    for _ in 0..5 {
        session.run(&handle, json!({ "ticks": 11111 }));
        assert!((70..=71).contains(&beam_past_the_6845(&mut session)));
    }
    session.run(&handle, json!({ "frames": 1 }));
    let standard = session.run(&handle, json!({ "frames": 1 }));
    assert!(
        (CPC_FRAME_TICKS..CPC_FRAME_TICKS + 4).contains(&standard["ticks"].as_u64().unwrap()),
        "{standard}"
    );
}

// A version 3 snapshot keeps the CRTC type at &A4, numbered as the
// Compendium numbers the five ("Snapshot (.SNA) file format", cpctech), and
// machine_open does not read it: the 6845 is of the type crtc_type gives, or
// type 0.
#[test]
fn a_cpc_opened_from_its_snapshot_has_the_6845_it_is_given() {
    let roms = Roms::all();
    let mut snapshot = cpc_snapshot(64, 3);
    snapshot[0xA4] = 1;
    let path = roms.write("type 1.sna", &snapshot);
    let mut session = Session::start(&roms);
    for (given, built) in [(None, 0), (Some(2), 2)] {
        let mut arguments = json!({ "machine": "cpc464", "snapshot": path });
        if let Some(given) = given {
            arguments["crtc_type"] = json!(given);
        }
        let opened = session.answer("machine_open", arguments);
        assert_eq!(opened["crtc_type"], built, "{opened}");
        let handle = opened["handle"].as_str().unwrap().to_owned();
        assert_eq!(session.inspect(&handle, "crtc.type"), built);
    }
}

// The 48K format of "Emulator file formats" (World of Spectrum FAQ),
// https://worldofspectrum.org/faq/reference/formats.htm: I, then HL', DE',
// BC' and AF', then HL, DE, BC, IY and IX, the interrupt byte, "bit 2 contains
// IFF2", R, AF and SP, the interrupt mode and the border, in 27 bytes, and
// the RAM from 16384. The program counter is on the stack, for "a RETN
// command is required to start the program".
fn spectrum_snapshot() -> Vec<u8> {
    let mut snapshot = vec![0; 27 + 49152];
    snapshot[0] = 0x3F;
    for (at, word) in [
        (1, 0x1A1Bu16),
        (3, 0x2A2B),
        (5, 0x3A3B),
        (7, 0x4A4B),
        (9, 0x5C5D),
        (11, 0x6A6B),
        (13, 0x7A7B),
        (15, 0x8A8B),
        (17, 0x9A9B),
        (21, 0x0123),
        (23, 0xFF00),
    ] {
        snapshot[at..at + 2].copy_from_slice(&u16::to_le_bytes(word));
    }
    // IFF2 in bit 2, and in bit 0 as well, where MAME reads IFF1 and the
    // emulator writes the flag again, so that a saved copy is this one.
    snapshot[19] = 0b101;
    // R with bit 7 set, which no instruction counts, and bit 2 clear, unlike
    // the IFF2 beside it.
    snapshot[20] = 0xC9;
    snapshot[25] = 2;
    snapshot[26] = 5;
    snapshot[27 + 0xFF00 - 0x4000..27 + 0xFF02 - 0x4000].copy_from_slice(&0x8000u16.to_le_bytes());
    snapshot[27 + 0x8000 - 0x4000] = 0xC9;
    snapshot
}

fn a_cpc_opens_from_its_snapshot_of(version: u8) {
    let roms = Roms::all();
    let mut snapshot = cpc_snapshot(128, version);
    // RAM configuration 4: the second 64K's block 0 at &4000.
    snapshot[0x41] = 4;
    if version == 3 {
        // A 6128, at &6D, and a chunk of eight bytes under a name no reader
        // knows.
        snapshot[0x6D] = 2;
        snapshot.extend(b"MCPT");
        snapshot.extend(8u32.to_le_bytes());
        snapshot.extend([0; 8]);
    }
    let path = roms.write("program.sna", &snapshot);
    let mut session = Session::start(&roms);
    let opened = session.answer(
        "machine_open",
        json!({ "machine": "cpc6128", "snapshot": path }),
    );
    let handle = opened["handle"].as_str().expect("a handle").to_owned();
    let files: Vec<&str> = opened["files"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|file| file["path"].as_str().expect("a path"))
        .collect();
    assert_eq!(
        files,
        [
            roms.0.join("cpc6128.rom").to_str().unwrap(),
            roms.0.join("amsdos.rom").to_str().unwrap(),
            path.to_str().unwrap(),
        ]
    );
    let cpu = session.inspect(&handle, "cpu");
    let registers =
        ["f", "a", "c", "b", "e", "d", "l", "h", "r", "i"].map(|name| cpu[name].clone());
    assert_eq!(
        registers,
        [0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0xD5, 0x3F].map(|value| json!(value))
    );
    let pairs = ["ixl", "ixh", "iyl", "iyh", "sp", "pc", "im"].map(|name| cpu[name].clone());
    assert_eq!(
        pairs,
        [
            json!(0x12),
            json!(0x22),
            json!(0x42),
            json!(0x44),
            json!(0xC000),
            json!(0x1234),
            json!(1)
        ]
    );
    let alternates = ["af_", "bc_", "de_", "hl_"].map(|name| cpu[name].clone());
    assert_eq!(
        alternates,
        [0x9192, 0x9394, 0x9596, 0x9798].map(|value| json!(value))
    );
    assert_eq!((&cpu["iff1"], &cpu["iff2"]), (&json!(false), &json!(true)));
    let gate_array = session.inspect(&handle, "gate_array");
    assert_eq!(gate_array["pen"], 5);
    let inks: Vec<u8> = (0x40..0x51).map(|ink| ink & 0x1F).collect();
    assert_eq!(gate_array["inks"], json!(inks));
    assert_eq!(gate_array["mode"], 1);
    assert_eq!(
        (
            &gate_array["lower_rom_enabled"],
            &gate_array["upper_rom_enabled"]
        ),
        (&json!(false), &json!(false))
    );
    assert_eq!(session.inspect(&handle, "crtc.address_register"), 12);
    assert_eq!(
        session.inspect(&handle, "crtc.registers"),
        json!([
            63, 40, 46, 0x8E, 38, 0, 25, 30, 0, 7, 0, 0, 0x30, 0, 0, 0, 0, 0
        ])
    );
    assert_eq!(session.inspect(&handle, "upper_rom_number"), 7);
    assert_eq!(session.inspect(&handle, "psg.selected"), 9);
    assert_eq!(session.inspect(&handle, "psg.chip_selected"), true);
    let registers: Vec<u8> = (0..16).collect();
    assert_eq!(session.inspect(&handle, "psg.registers"), json!(registers));
    // "This byte represents the inputs to PPI port A", and to B, and "the
    // outputs from port C", "regardless of the input/output setting".
    let ppi = session.inspect(&handle, "ppi");
    assert_eq!(
        (&ppi["input"][0], &ppi["input"][1], &ppi["output"][2]),
        (&json!(0xA6), &json!(0xB7), &json!(0xC8))
    );
    assert_eq!(ppi["control"], 0x82);
    assert_eq!(session.inspect(&handle, "mmr"), 0xC4);
    assert_eq!(session.peek(&handle, json!("&1234"), 1), "C9");
    assert_eq!(session.peek(&handle, json!("&4123"), 1), "B4");
    let step = session.step(&handle, 1);
    // The RET there returns to the word on the stack at &C000, which is 0.
    assert_eq!(
        (&step["pc"], &step["tick"]),
        (&ampersand(0), &step["ticks"]),
        "{step}"
    );
}

#[test]
fn a_cpc_opens_from_its_snapshot() {
    a_cpc_opens_from_its_snapshot_of(1);
}

// "Version 3 is the most recent", and adds fields of its own past those the
// three versions share, which are read as version 1's. "Immediatly following
// the memory dump there is optional data which is seperated into chunks", and
// "If a emulator finds a chunk which it does not support then it should skip
// the chunk" ("Snapshot (.SNA) file format").
#[test]
fn a_cpc_snapshot_of_version_3_opens_for_the_fields_of_version_1() {
    a_cpc_opens_from_its_snapshot_of(3);
}

#[test]
fn a_spectrum_opens_from_its_snapshot() {
    let roms = Roms::all();
    let path = roms.write("program.sna", &spectrum_snapshot());
    let mut session = Session::start(&roms);
    let handle = session.open_from("spectrum48", &path);
    let cpu = session.inspect(&handle, "cpu");
    let pairs = ["hl_", "de_", "bc_", "af_"].map(|name| cpu[name].clone());
    assert_eq!(
        pairs,
        [0x1A1B, 0x2A2B, 0x3A3B, 0x4A4B].map(|value| json!(value))
    );
    let registers = [
        "l", "h", "e", "d", "c", "b", "iyl", "iyh", "ixl", "ixh", "f", "a", "i", "r", "im",
    ]
    .map(|name| cpu[name].clone());
    assert_eq!(
        registers,
        [
            0x5D, 0x5C, 0x6B, 0x6A, 0x7B, 0x7A, 0x8B, 0x8A, 0x9B, 0x9A, 0x23, 0x01, 0x3F, 0xC9, 2
        ]
        .map(|value| json!(value))
    );
    assert_eq!(
        (&cpu["pc"], &cpu["sp"]),
        (&json!(0x8000), &json!(0xFF02)),
        "{cpu}"
    );
    assert_eq!((&cpu["iff1"], &cpu["iff2"]), (&json!(true), &json!(true)));
    assert_eq!(session.inspect(&handle, "ula.border"), 5);
    assert_eq!(session.peek(&handle, json!("&8000"), 1), "C9");
}

// A Spectrum's snapshot is read by its name's extension, as the emulator's
// command line reads one, whatever the name's case: "World of Spectrum's
// archive names most of its snapshots GAME.Z80 and some game.z80" (its
// cli/main.c, has_extension). Each reader says what is wrong in words of its
// own (spectrum_snapshot.c), so a file too short for any of them shows which
// one read it.
#[test]
fn a_spectrum_reads_a_snapshot_by_its_names_extension() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let z80 = "is shorter than the format's thirty-byte header";
    for (name, said) in [
        (
            "short.sna",
            "is not 49179 bytes, which is the only length a 48K snapshot has",
        ),
        ("short.z80", z80),
        ("upper.Z80", z80),
        (
            "short.szx",
            "is shorter than the format's eight-byte header",
        ),
    ] {
        let path = roms.write(name, b"short");
        let refused = session.refusal(
            "machine_open",
            json!({ "machine": "spectrum48", "snapshot": path }),
        );
        assert!(
            refused.starts_with(&format!("{} {said}; ", path.display())),
            "{refused}"
        );
    }
    let forty_eight = roms.write("48.sna", &spectrum_snapshot());
    let refused = session.refusal(
        "machine_open",
        json!({ "machine": "spectrumplus2", "snapshot": forty_eight }),
    );
    assert_eq!(
        refused,
        format!(
            "{} is a 48K snapshot, and this machine is a +2; a spectrumplus2 opens a 128K .sna \
             snapshot of 131103 or 147487 bytes, a .z80 or a .szx, told apart by the file name's \
             extension",
            forty_eight.display()
        )
    );
}

// A Spectrum's snapshot is written as an SNA, so a name the reader would take
// for another format is refused before anything is written, as the
// emulator's command line refuses it: "--save writes an SNA, and %s would
// read %s back as another format" (its cli/main.c). A CPC reads every
// snapshot as an SNA, whatever its name.
#[test]
fn a_spectrum_saves_no_snapshot_under_another_formats_name() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    for machine in ["spectrum48", "spectrumplus2"] {
        let handle = session.open(machine);
        for (name, format) in [("saved.z80", "z80"), ("saved.SZX", "szx")] {
            let path = roms.0.join(name);
            assert_eq!(
                session.refusal("snapshot_save", json!({ "handle": handle, "path": path })),
                format!(
                    "snapshot_save writes a .sna, and machine_open would read {} back as a \
                     .{format}; give a path ending .sna",
                    path.display()
                )
            );
            assert!(!path.exists(), "{name}");
        }
    }
    let cpc = session.open("cpc464");
    let path = roms.0.join("cpc.z80");
    session.answer("snapshot_save", json!({ "handle": cpc, "path": path }));
    session.open_from("cpc464", &path);
}

// A 128K snapshot is a 48K one's header and three banks, 5, 2 and the one
// paged at &C000, then "PC", "port 0x7ffd setting" and "TR-DOS rom paged (1)
// or not (0)", then "remaining RAM banks in ascending order", 131103 bytes,
// or 147487 where the bank paged is 5 or 2, when "the bank is actually
// included twice" ("Emulator file formats", World of Spectrum FAQ,
// https://worldofspectrum.org/faq/reference/formats.htm).
#[test]
fn a_plus2_saves_its_banks_where_the_128k_format_lays_them_and_opens_them_again() {
    let roms = Roms::programmed("spectrumplus2-0.rom", &[DI, HALT]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrumplus2");
    session.step(&handle, 1);
    for bank in 0..8u8 {
        session.set(&handle, json!({ "bank_register": bank }));
        session.poke(&handle, json!("&C000"), &digit_pairs(&[0xB0 + bank]));
    }
    session.set(&handle, json!({ "bank_register": 0x13 }));
    let path = roms.0.join("plus2.sna");
    session.answer("snapshot_save", json!({ "handle": handle, "path": path }));
    let saved = fs::read(&path).expect("the snapshot");
    assert_eq!(saved.len(), 131103);
    let first = |bank: usize| saved[27 + bank * 0x4000];
    assert_eq!([first(0), first(1), first(2)], [0xB5, 0xB2, 0xB3]);
    let after = 27 + 3 * 0x4000;
    assert_eq!(saved[after..after + 4], [0x01, 0x00, 0x13, 0x00]);
    let rest: Vec<u8> = (0..5)
        .map(|bank| saved[after + 4 + bank * 0x4000])
        .collect();
    assert_eq!(rest, [0xB0, 0xB1, 0xB4, 0xB6, 0xB7]);
    let opened = session.open_from("spectrumplus2", &path);
    assert_eq!(session.inspect(&opened, "bank_register"), 0x13);
    assert_eq!(session.inspect(&opened, "cpu.pc"), 1);
    for bank in 0..8u8 {
        session.set(&opened, json!({ "bank_register": bank }));
        let peeked = session.peek(&opened, json!("&C000"), 1);
        assert_eq!(peeked, digit_pairs(&[0xB0 + bank]), "bank {bank}");
    }
    session.set(&handle, json!({ "bank_register": 0x15 }));
    let twice = roms.0.join("twice.sna");
    session.answer("snapshot_save", json!({ "handle": handle, "path": twice }));
    assert_eq!(fs::read(&twice).expect("the snapshot").len(), 147487);
}

// No snapshot keeps whether the processor is halted, and the emulator writes
// a halted one's program counter at its HALT, so that "the HALT runs again on
// restore and halts the processor where it was" (its z80.h,
// z80_resume_address).
#[test]
fn a_machine_saved_halted_halts_again_when_read() {
    for (file, name) in [
        ("cpc6128.rom", "cpc6128"),
        ("spectrum48.rom", "spectrum48"),
        ("spectrumplus2-0.rom", "spectrumplus2"),
    ] {
        let roms = Roms::programmed(file, &[DI, HALT]);
        let mut session = Session::start(&roms);
        let handle = session.open(name);
        session.step(&handle, 2);
        assert_eq!(session.inspect(&handle, "cpu.halted"), true, "{name}");
        if name == "spectrum48" {
            session.set(&handle, json!({ "cpu.sp": 0x8000 }));
        }
        let path = roms.0.join("halted.sna");
        session.answer("snapshot_save", json!({ "handle": handle, "path": path }));
        let opened = session.open_from(name, &path);
        assert_eq!(
            (
                session.inspect(&opened, "cpu.pc"),
                session.inspect(&opened, "cpu.halted")
            ),
            (json!(1), json!(false)),
            "{name}"
        );
        session.step(&opened, 1);
        assert_eq!(
            (
                session.inspect(&opened, "cpu.pc"),
                session.inspect(&opened, "cpu.halted")
            ),
            (json!(2), json!(true)),
            "{name}"
        );
    }
}

#[test]
fn a_snapshot_the_machine_cannot_take_is_refused_with_what_it_can() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let cpc_takes = "a CPC opens an SNA snapshot of version 1, 2 or 3 whose memory dump, after its \
                     header, holds no more RAM than the machine has: 128K on a cpc6128, 64K on \
                     a cpc664 or a cpc464, which have no PAL and take only RAM configuration 0";
    let not_a_snapshot = roms.write("notes.sna", b"nothing to see");
    assert_eq!(
        session.refusal(
            "machine_open",
            json!({ "machine": "cpc6128", "snapshot": not_a_snapshot })
        ),
        format!(
            "{} too short to hold a snapshot header; {cpc_takes}",
            not_a_snapshot.display()
        )
    );
    let six_one_two_eight = roms.write("6128.sna", &cpc_snapshot(128, 1));
    let refusal = session.refusal(
        "machine_open",
        json!({ "machine": "cpc464", "snapshot": six_one_two_eight }),
    );
    assert_eq!(
        refusal,
        format!(
            "{} holds more RAM than this machine has; {cpc_takes}",
            six_one_two_eight.display()
        )
    );
    assert_eq!(
        session.refusal(
            "machine_open",
            json!({ "machine": "spectrum48", "snapshot": six_one_two_eight })
        ),
        format!(
            "{} is not 49179 bytes, which is the only length a 48K snapshot has; a spectrum48 \
             opens a 48K .sna snapshot of 49179 bytes, a .z80 or a .szx, told apart by the file \
             name's extension",
            six_one_two_eight.display()
        )
    );
    assert_eq!(
        session.refusal(
            "machine_open",
            json!({ "machine": "cpc6128", "snapshot": roms.0 })
        ),
        format!(
            "{} is not a file of at most 8388608 bytes; {cpc_takes}",
            roms.0.display()
        )
    );
    // RAM configuration 4 is the second 64K's ("Ram management"), which a
    // 64K machine has not got.
    let mut configured = cpc_snapshot(64, 1);
    configured[0x41] = 4;
    let configured = roms.write("configured.sna", &configured);
    assert_eq!(
        session.refusal(
            "machine_open",
            json!({ "machine": "cpc464", "snapshot": configured })
        ),
        format!(
            "{} needs a PAL this machine does not have; {cpc_takes}",
            configured.display()
        )
    );
    let missing = roms.0.join("missing.sna");
    let refusal = session.refusal(
        "machine_open",
        json!({ "machine": "cpc6128", "snapshot": missing }),
    );
    assert!(
        refusal.starts_with(&format!("cannot read {}", missing.display())),
        "{refusal}"
    );
    assert!(session.handles().is_empty());
}

// Each match or place listed, without the tick it came at or the beam.
fn timeless(list: &Value) -> Vec<Value> {
    list.as_array()
        .expect("a list")
        .iter()
        .map(|seen| {
            let mut seen = seen.clone();
            for key in ["tick", "beam_x", "beam_y"] {
                seen.as_object_mut().expect("an object").remove(key);
            }
            seen
        })
        .collect()
}

// What a run or a call answered it matched, gathered or counted, each as its
// kind, its address or port, its byte and where the instruction that made it
// begins.
fn seen(list: &Value) -> Vec<(&'static str, u64, Option<u64>, Option<u64>)> {
    list.as_array()
        .expect("a list")
        .iter()
        .map(|seen| {
            let kind = ["execute", "read", "write", "in", "out"]
                .into_iter()
                .find(|kind| seen.get(*kind).is_some())
                .expect("a kind");
            (
                kind,
                after_ampersand(&seen[kind], 4),
                seen.get("value").map(|value| after_ampersand(value, 2)),
                seen.get("pc").map(|pc| after_ampersand(pc, 4)),
            )
        })
        .collect()
}

// Writes from &0000 on, whose places the expected matches name: LD (HL),n at
// &0007, PUSH HL at &0009, high byte first, and LD (nn),HL at &000A, low byte
// first (Z80 CPU User Manual, UM0080).
const WRITING: [u8; 14] = [
    DI, LD_SP, 0x00, 0x80, LD_HL, 0x00, 0x90, LD_AT_HL, 0xAA, PUSH_HL, LD_HL_TO, 0x10, 0x90, HALT,
];

#[test]
fn a_write_names_the_instruction_that_made_it() {
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = Roms::programmed(file, &WRITING);
        let mut session = Session::start(&roms);
        let handle = session.open(machine);
        let gathering = json!([
            { "write": "&7FFE", "to": "&7FFF" },
            { "write": "&9000", "to": "&90FF" },
        ]);
        let ran = session.run(&handle, json!({ "ticks": 200, "gather": gathering }));
        assert_eq!(ran["stopped"], "halted", "{ran}");
        assert_eq!(
            seen(&ran["gathered"]),
            [
                ("write", 0x9000, Some(0xAA), Some(0x0007)),
                ("write", 0x7FFF, Some(0x90), Some(0x0009)),
                ("write", 0x7FFE, Some(0x00), Some(0x0009)),
                ("write", 0x9010, Some(0x00), Some(0x000A)),
                ("write", 0x9011, Some(0x90), Some(0x000A)),
            ],
            "{machine}: {ran}"
        );
        let ticks: Vec<u64> = ran["gathered"]
            .as_array()
            .unwrap()
            .iter()
            .map(|seen| seen["tick"].as_u64().unwrap())
            .collect();
        assert!(
            ticks.is_sorted() && ticks[4] <= ran["tick"].as_u64().unwrap(),
            "{ran}"
        );
        for seen in ran["gathered"].as_array().unwrap() {
            assert!(seen["beam_x"].is_u64() && seen["beam_y"].is_u64(), "{seen}");
        }
        // Stopped by a write, the machine stands at the end of the
        // instruction that made it; what it gathered on the way is listed
        // apart from what stopped it.
        let twin = session.open(machine);
        let until = json!([{ "write": "&9010" }]);
        let gathering = json!([{ "write": "&9000" }]);
        let stopped = session.run(
            &twin,
            json!({ "ticks": 200, "until": until, "gather": gathering }),
        );
        assert_eq!(
            (&stopped["stopped"], &stopped["pc"]),
            (&json!("matched"), &ampersand(0x000D)),
            "{machine}: {stopped}"
        );
        assert_eq!(
            seen(&stopped["matched"]),
            [("write", 0x9010, Some(0x00), Some(0x000A))],
            "{machine}: {stopped}"
        );
        assert_eq!(
            seen(&stopped["gathered"]),
            [("write", 0x9000, Some(0xAA), Some(0x0007))],
            "{machine}: {stopped}"
        );
    }
}

// A stop before an instruction leaves the instruction to the next run, and
// with it the instruction's match in a gathering and a count; a stop after a
// write ends the run that made the write, which gathers and counts it. Each
// match is listed once, by the run that makes it and by no other, at the
// tick `matched` gave.
#[test]
fn a_match_that_stops_a_run_is_listed_by_the_run_that_makes_it() {
    let listed = |list: &Value| list.as_array().expect("a list").len();
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = Roms::programmed(file, &WRITING);
        let mut session = Session::start(&roms);
        for (condition, stopping_lists) in [
            (json!({ "execute": "&0009" }), false),
            (json!({ "write": "&9000" }), true),
        ] {
            let handle = session.open(machine);
            let watching = json!([condition]);
            let stopped = session.run(
                &handle,
                json!({ "ticks": 200, "until": watching, "gather": watching, "count": watching }),
            );
            let ran_on = session.run(
                &handle,
                json!({ "ticks": 200, "gather": watching, "count": watching }),
            );
            let (lister, other) = if stopping_lists {
                (&stopped, &ran_on)
            } else {
                (&ran_on, &stopped)
            };
            let tick = &stopped["matched"][0]["tick"];
            for list in ["gathered", "counted"] {
                assert_eq!(listed(&lister[list]), 1, "{machine}: {lister}");
                assert_eq!(&lister[list][0]["tick"], tick, "{machine}: {lister}");
                assert_eq!(listed(&other[list]), 0, "{machine}: {other}");
            }
        }
    }
}

// LD A,n's n and LD A,(nn)'s nn are the instruction's own bytes; LD A,(nn) at
// &0002 reads the first byte of its own nn, &0003, as data, and the byte it
// gives is that one, 3, and not the 0 fetched just before it.
#[test]
fn an_instructions_own_bytes_are_not_read_as_data() {
    let program = [LD_A, 0x05, LD_A_FROM, 0x03, 0x00, HALT];
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = Roms::programmed(file, &program);
        let mut session = Session::start(&roms);
        let handle = session.open(machine);
        let gathering = json!([{ "read": 0, "to": 255 }]);
        let ran = session.run(&handle, json!({ "ticks": 100, "gather": gathering }));
        assert_eq!(
            seen(&ran["gathered"]),
            [("read", 0x0003, Some(0x03), Some(0x0002))],
            "{machine}: {ran}"
        );
    }
}

// From &9000 on, round again incrementing the byte at HL and HL itself; the
// loop begins at &0004.
const COUNTING_FROM_9000: [u8; 8] = [DI, LD_HL, 0x00, 0x90, INC_AT_HL, INC_HL, JR, 0xFC];

// A run that begins where it was stopped makes one pass of the loop, INC
// (HL), INC HL and JR, before it stops again: 11, 6 and 12 T-states from a
// Spectrum's ROM, where nothing is contended (UM0080). A CPC's board holds
// its instructions to whole microseconds, and where on its four-tick grid
// one ends moves with the instruction stopped after, so its pass is told by
// the byte it counts.
#[test]
fn a_run_stopped_before_an_instruction_runs_it_first_when_it_runs_on() {
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = Roms::programmed(file, &COUNTING_FROM_9000);
        let mut session = Session::start(&roms);
        let handle = session.open(machine);
        let until = json!([{ "execute": "&0004" }]);
        let first = session.run(&handle, json!({ "ticks": 10000, "until": until }));
        assert_eq!(
            (&first["stopped"], &first["pc"]),
            (&json!("matched"), &ampersand(4)),
            "{machine}: {first}"
        );
        assert_eq!(
            seen(&first["matched"]),
            [("execute", 4, None, None)],
            "{machine}: {first}"
        );
        assert_eq!(
            first["matched"][0]["tick"], first["tick"],
            "{machine}: {first}"
        );
        assert_eq!(session.peek(&handle, json!("&9000"), 1), "00", "{machine}");
        let second = session.run(&handle, json!({ "ticks": 10000, "until": until }));
        assert_eq!(second["stopped"], "matched", "{machine}: {second}");
        if machine == "spectrum48" {
            assert_eq!(second["ticks"], 11 + 6 + 12, "{second}");
        }
        assert_eq!(
            seen(&second["matched"]),
            [("execute", 4, None, None)],
            "{machine}: {second}"
        );
        assert_eq!(
            session.peek(&handle, json!("&9000"), 2),
            "0100",
            "{machine}"
        );
    }
}

// "If BC is not 0, the program counter is decremented by two and the
// instruction is repeated" (UM0080, LDIR), so LDIR at &000A with BC 5 begins
// there five times, and matches each time.
#[test]
fn a_repeating_instruction_matches_each_time_it_repeats() {
    let program = [
        DI, LD_HL, 0x00, 0x80, LD_DE, 0x00, 0x90, LD_BC, 5, 0, LDIR[0], LDIR[1], HALT,
    ];
    let roms = Roms::programmed("spectrum48.rom", &program);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let at = json!([{ "execute": "&000A" }]);
    let ran = session.run(&handle, json!({ "frames": 1, "gather": at, "count": at }));
    assert_eq!(ran["stopped"], "halted", "{ran}");
    assert_eq!(
        seen(&ran["gathered"]),
        [("execute", 10, None, None); 5],
        "{ran}"
    );
    assert_eq!(ran["counted"][0]["count"], 5, "{ran}");
}

// Each pass reads a byte as data and writes it back one more, sends it to a
// port, and pushes and pops HL, through a stack at &8000; the pass begins at
// &000A, and the instruction at &000D sends the byte.
fn passing(port: u16) -> Vec<u8> {
    let [low, high] = port.to_le_bytes();
    vec![
        DI, LD_SP, 0x00, 0x80, LD_HL, 0x00, 0x90, LD_BC, low, high, LD_A_AT_HL, INC_A, LD_AT_HL_A,
        OUT_C_A[0], OUT_C_A[1], INC_L, PUSH_HL, POP_DE, JR, 0xF6,
    ]
}

// A run stopped at each match in turn, and its twin gathering over the same
// ticks, see the same matches. The instruction the last stop stands before
// has not begun, so the gathering, which ends there too, has not seen it.
#[test]
fn gathering_a_stretch_is_stopping_at_every_match_across_it() {
    for (file, machine, port) in [
        (
            "cpc6128.rom",
            "cpc6128",
            json!({ "out": "&7F00", "mask": "&C000" }),
        ),
        (
            "spectrum48.rom",
            "spectrum48",
            json!({ "out": "&FE", "mask": "&01" }),
        ),
    ] {
        let port_address = if machine == "cpc6128" { 0x7F00 } else { 0x00FE };
        let roms = Roms::programmed(file, &passing(port_address));
        let mut session = Session::start(&roms);
        let conditions = json!([
            { "execute": "&000D" },
            { "read": "&9000", "to": "&90FF" },
            { "write": "&9000", "to": "&90FF" },
            { "write": "&7FFE", "to": "&7FFF" },
            port,
        ]);
        let stopping = session.open(machine);
        let mut stops = Vec::new();
        let mut ticks = 0;
        for _ in 0..40 {
            let stopped = session.run(&stopping, json!({ "ticks": 10000, "until": conditions }));
            assert_eq!(stopped["stopped"], "matched", "{machine}: {stopped}");
            ticks = stopped["tick"].as_u64().unwrap();
            stops.extend(stopped["matched"].as_array().unwrap().iter().cloned());
        }
        let last = stops
            .iter()
            .rposition(|seen| seen.get("execute").is_none() || seen["tick"] != ticks)
            .unwrap();
        stops.truncate(last + 1);
        let gathering = session.open(machine);
        let gathered = session.run(&gathering, json!({ "ticks": ticks, "gather": conditions }));
        assert_eq!(gathered["tick"], ticks, "{machine}: {gathered}");
        assert_eq!(gathered["gathered"], json!(stops), "{machine}");
        assert!(
            seen(&gathered["gathered"])
                .iter()
                .any(|(kind, _, _, _)| *kind == "out"),
            "{machine}: {gathered}"
        );
    }
}

// What a stop leaves to be read back as a capture names it: each value by
// inspect and each span by peek.
fn read_back(session: &mut Session, handle: &str, capture: &Value) -> Value {
    let mut values = serde_json::Map::new();
    for path in capture["values"].as_array().unwrap() {
        let path = path.as_str().unwrap();
        values.insert(path.to_owned(), session.inspect(handle, path));
    }
    let mut memory = Vec::new();
    for span in capture["memory"].as_array().unwrap() {
        let mut span = span.clone();
        span["handle"] = json!(handle);
        // A captured span is its address and its bytes, without the memory a
        // CPC's peek names.
        let peeked = session.answer("peek", span);
        memory.push(json!({ "address": peeked["address"], "bytes": peeked["bytes"] }));
    }
    json!({ "values": values, "memory": memory })
}

// A run stopped at each match of passing in turn, every condition capturing A,
// HL, DE and SP, the bytes the pass counts, the top of its stack, and the
// bytes where SP and PC point, finds the machine where each stop leaves it as
// each match there captured it, a stop on an access standing at the end of
// the instruction that made it; interrupts are disabled, so no response comes
// between. Its twin, gathering over the same ticks, captures the same.
#[test]
fn a_capture_is_what_a_stop_at_its_match_reads_back() {
    let capture = json!({
        "values": ["cpu.a", "cpu.h", "cpu.l", "cpu.d", "cpu.e", "cpu.sp"],
        "memory": [
            { "address": "&9000", "length": 4 },
            { "address": "&7FFE", "length": 2 },
            { "address": "cpu.sp", "length": 2 },
            { "address": "cpu.pc", "length": 3 },
        ],
    });
    for (file, machine, port, port_address) in [
        (
            "cpc6128.rom",
            "cpc6128",
            json!({ "out": "&7F00", "mask": "&C000" }),
            0x7F00,
        ),
        (
            "spectrum48.rom",
            "spectrum48",
            json!({ "out": "&FE", "mask": "&01" }),
            0x00FE,
        ),
    ] {
        let roms = Roms::programmed(file, &passing(port_address));
        let mut session = Session::start(&roms);
        let conditions: Vec<Value> = [
            json!({ "execute": "&000D" }),
            json!({ "read": "&9000", "to": "&90FF" }),
            json!({ "write": "&9000", "to": "&90FF" }),
            json!({ "write": "&7FFE", "to": "&7FFF" }),
            port,
        ]
        .into_iter()
        .map(|mut condition| {
            condition["capture"] = capture.clone();
            condition
        })
        .collect();
        let stopping = session.open(machine);
        let mut stops = Vec::new();
        let mut ticks = 0;
        for _ in 0..20 {
            let stopped = session.run(&stopping, json!({ "ticks": 10000, "until": conditions }));
            assert_eq!(stopped["stopped"], "matched", "{machine}: {stopped}");
            ticks = stopped["tick"].as_u64().unwrap();
            let read = read_back(&mut session, &stopping, &capture);
            for seen in stopped["matched"].as_array().unwrap() {
                assert_eq!(seen["captured"], read, "{machine}: {stopped}");
            }
            stops.extend(stopped["matched"].as_array().unwrap().iter().cloned());
        }
        let last = stops
            .iter()
            .rposition(|seen| seen.get("execute").is_none() || seen["tick"] != ticks)
            .unwrap();
        stops.truncate(last + 1);
        let gathering = session.open(machine);
        let gathered = session.run(&gathering, json!({ "ticks": ticks, "gather": conditions }));
        assert_eq!(gathered["tick"], ticks, "{machine}: {gathered}");
        assert_eq!(gathered["gathered"], json!(stops), "{machine}");
    }
}

// WRITING's PUSH HL, at &0009, "first decrements SP and loads the
// high-order byte of register pair qq to the memory address specified by the
// SP. The SP is decremented again and loads the low-order byte of qq"
// (UM0080, PUSH qq). Matched as it is about to begin, it captures the
// machine it finds, as a run stopped before it does, and each of its two
// writes the machine it leaves: both bytes written, SP two lower, so that the
// bytes where it points are the two pushed, and PC past it, the first write
// as much as the second.
#[test]
fn an_access_captures_the_machine_its_instruction_leaves() {
    let capture = json!({
        "values": ["cpu.sp", "cpu.pc"],
        "memory": [{ "address": "&7FFE", "length": 2 }, { "address": "cpu.sp", "length": 2 }],
    });
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = Roms::programmed(file, &WRITING);
        let mut session = Session::start(&roms);
        let handle = session.open(machine);
        let gathering = json!([
            { "execute": "&0009", "capture": capture },
            { "write": "&7FFE", "to": "&7FFF", "capture": capture },
        ]);
        let ran = session.run(&handle, json!({ "ticks": 200, "gather": gathering }));
        let found = json!({
            "values": { "cpu.sp": 0x8000, "cpu.pc": 0x0009 },
            "memory": [
                { "address": "&7FFE", "bytes": "0000" },
                { "address": "&8000", "bytes": "0000" },
            ],
        });
        let left = json!({
            "values": { "cpu.sp": 0x7FFE, "cpu.pc": 0x000A },
            "memory": [
                { "address": "&7FFE", "bytes": "0090" },
                { "address": "&7FFE", "bytes": "0090" },
            ],
        });
        let captured: Vec<&Value> = ran["gathered"]
            .as_array()
            .unwrap()
            .iter()
            .map(|seen| &seen["captured"])
            .collect();
        assert_eq!(captured, [&found, &left, &left], "{machine}: {ran}");
        let stopping = session.open(machine);
        let until = json!([{ "execute": "&0009", "capture": capture }]);
        let stopped = session.run(&stopping, json!({ "ticks": 200, "until": until }));
        assert_eq!(
            stopped["matched"][0]["captured"], found,
            "{machine}: {stopped}"
        );
        // The run that begins on the PUSH gathers it, as its first
        // instruction, by a condition that captures nothing, and until's
        // capture, which does not stop it there, is not its own.
        let gathered = session.run(
            &stopping,
            json!({ "ticks": 4, "until": until, "gather": [{ "execute": "&0009" }] }),
        );
        let first = &gathered["gathered"][0];
        assert!(
            first["execute"] == "&0009" && first.get("captured").is_none(),
            "{machine}: {gathered}"
        );
    }
}

// From &0100 on every instruction is LD (HL),A, and the ULA's interrupt,
// taken in mode 1 at the end of one of them, pushes the program counter and
// restarts at &0038 (UM0080, Interrupt Response). until stops on the push
// at the end of the response, the processor at &0038; the write before it
// captured the machine at the end of its instruction, before the response:
// PC just past it and SP where it was, but IFF1 clear, since "when the CPU
// accepts a maskable interrupt, both IFF1 and IFF2 are automatically reset"
// (UM0080, Interrupt Enable/Disable), where every write before it found them
// set.
#[test]
fn an_access_captures_before_the_response_to_an_interrupt_taken_at_its_end() {
    let mut program = vec![
        LD_SP, 0x00, 0x80, LD_HL, 0x00, 0x90, IM_1[0], IM_1[1], EI, JP, 0x00, 0x01,
    ];
    program.resize(0x38, NOP);
    program.extend([EI, RET]);
    program.resize(0x100, NOP);
    program.resize(0x4000, LD_AT_HL_A);
    let roms = Roms::programmed("spectrum48.rom", &program);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let capture = json!({ "values": ["cpu.pc", "cpu.sp", "cpu.iff1", "cpu.iff2"] });
    let ran = session.run(
        &handle,
        json!({
            "ticks": 2 * SPECTRUM_FRAME_TICKS,
            "until": [{ "write": "&7FFE", "to": "&7FFF", "capture": capture }],
            "gather": [{ "write": "&9000", "capture": capture }],
            "gather_last": true,
        }),
    );
    assert_eq!(
        (&ran["stopped"], &ran["pc"]),
        (&json!("matched"), &ampersand(0x0038)),
        "{ran}"
    );
    let pushed = json!({
        "values": { "cpu.pc": 0x0038, "cpu.sp": 0x7FFE, "cpu.iff1": false, "cpu.iff2": false },
    });
    for seen in ran["matched"].as_array().unwrap() {
        assert_eq!(seen["captured"], pushed, "{ran}");
    }
    let gathered = ran["gathered"].as_array().unwrap();
    assert_eq!(gathered.len(), 32, "{ran}");
    for (index, seen) in gathered.iter().enumerate() {
        let interrupted = index == gathered.len() - 1;
        let past = after_ampersand(&seen["pc"], 4) + 1;
        let enabled = !interrupted;
        assert_eq!(
            seen["captured"],
            json!({
                "values": { "cpu.pc": past, "cpu.sp": 0x8000, "cpu.iff1": enabled, "cpu.iff2": enabled },
            }),
            "{ran}"
        );
    }
}

// A match carries what the conditions it matched name, each once, and no
// other condition's: WRITING's PUSH HL writes &7FFF, which two conditions
// capture, and then &7FFE, which one does; its LD (HL),n and LD (nn),HL write
// where nothing captures.
#[test]
fn a_match_captures_what_the_conditions_it_matched_name() {
    let roms = Roms::programmed("spectrum48.rom", &WRITING);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let stack = json!({ "address": "&7FFE", "length": 2 });
    let gathering = json!([
        { "execute": "&0009", "capture": { "values": ["cpu.sp"] } },
        { "write": "&7FFE", "to": "&7FFF", "capture": { "values": ["cpu.pc"], "memory": [stack] } },
        { "write": "&7FFF", "capture": { "values": ["cpu.h"], "memory": [stack] } },
        { "write": "&9000", "to": "&90FF" },
    ]);
    let ran = session.run(&handle, json!({ "ticks": 200, "gather": gathering }));
    let captured: Vec<Option<Value>> = ran["gathered"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seen| seen.get("captured").cloned())
        .collect();
    let pushed = json!([{ "address": "&7FFE", "bytes": "0090" }]);
    let expected = [
        None,
        Some(json!({ "values": { "cpu.sp": 0x8000 } })),
        Some(json!({ "values": { "cpu.pc": 0x000A, "cpu.h": 0x90 }, "memory": pushed })),
        Some(json!({ "values": { "cpu.pc": 0x000A }, "memory": pushed })),
        None,
        None,
    ];
    assert_eq!(captured, expected, "{ran}");
}

// set can stand the processor at the first tick of a write, MEM_WRITE_T1,
// step 7 in z80.c's own numbering, from M1_T1 as 0, with a DD prefix pending,
// which no instruction that writes leaves behind it: the write is the
// instruction's, and the chain of prefixes after it keeps the instruction
// from ending within the run, so the run ends inside it, unsettled, and the
// write answers no capture, the prefix still pending.
#[test]
fn a_run_ended_inside_an_instruction_set_wrote_answers_its_write_without_capture() {
    let roms = Roms::programmed("spectrum48.rom", &[PREFIX_DD; 0x1000]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.set(
        &handle,
        json!({ "cpu.step": 7, "cpu.prefix": PREFIX_DD, "cpu.operand_address": "&C000" }),
    );
    let gathering = json!([{ "write": "&C000", "capture": { "values": ["cpu.a"] } }]);
    let ran = session.run(&handle, json!({ "ticks": 1, "gather": gathering }));
    assert_eq!(ran["stopped"], "unsettled", "{ran}");
    let gathered = ran["gathered"].as_array().unwrap();
    assert!(
        gathered.len() == 1 && gathered[0].get("captured").is_none(),
        "{ran}"
    );
    assert_eq!(session.inspect(&handle, "cpu.prefix"), PREFIX_DD);
}

// An NMI written in with set is taken at the end of LD (HL),A, and "when a
// nonmaskable interrupt is accepted, IFF1 resets", while "the previous state
// of IFF1 is saved" in IFF2 (UM0080, Interrupt Enable/Disable): the write
// captures the machine at the end of its instruction, IFF1 clear and IFF2
// kept, before the response, whose pushes capture it at &0066.
#[test]
fn an_access_captures_before_the_response_to_an_nmi_taken_at_its_end() {
    let capture = json!({ "values": ["cpu.pc", "cpu.sp", "cpu.iff1", "cpu.iff2"] });
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = Roms::programmed(file, &[LD_AT_HL_A, JR, 0xFE]);
        roms.write_at(file, 0x66, &RETN);
        let mut session = Session::start(&roms);
        let handle = session.open(machine);
        session.set(
            &handle,
            json!({
                "cpu.sp": "&8000",
                "cpu.h": "&90",
                "cpu.iff1": true,
                "cpu.iff2": true,
                "cpu.nmi_pending": true,
            }),
        );
        let ran = session.run(
            &handle,
            json!({
                "ticks": 100,
                "gather": [
                    { "write": "&9000", "capture": capture },
                    { "write": "&7FFE", "to": "&7FFF", "capture": capture },
                ],
            }),
        );
        let captured: Vec<&Value> = ran["gathered"]
            .as_array()
            .unwrap()
            .iter()
            .map(|seen| &seen["captured"]["values"])
            .collect();
        let written = json!({ "cpu.pc": 1, "cpu.sp": 0x8000, "cpu.iff1": false, "cpu.iff2": true });
        let pushed =
            json!({ "cpu.pc": 0x66, "cpu.sp": 0x7FFE, "cpu.iff1": false, "cpu.iff2": true });
        assert_eq!(captured, [&written, &pushed, &pushed], "{machine}: {ran}");
    }
}

// A gathering any of whose conditions captures fills at its 32nd match, and
// one of the last keeps 32, while one written to a file runs past 128;
// a capture in until leaves gather's 128 as they are. COUNTING_FROM_9000's
// INC (HL) writes at HL and leaves it, so each write captures L as the low
// byte of its own address.
#[test]
fn a_gathering_that_captures_fills_at_its_32nd_match() {
    let roms = Roms::programmed("spectrum48.rom", &COUNTING_FROM_9000);
    let mut session = Session::start(&roms);
    let capturing =
        json!([{ "write": "&9000", "to": "&FFFF", "capture": { "values": ["cpu.l"] } }]);
    let filled = session.open("spectrum48");
    let ran = session.run(&filled, json!({ "ticks": 5000, "gather": capturing }));
    assert_eq!(ran["stopped"], "full", "{ran}");
    let gathered = ran["gathered"].as_array().unwrap();
    assert_eq!(gathered.len(), 32, "{ran}");
    for seen in gathered {
        assert_eq!(
            seen["captured"]["values"]["cpu.l"],
            after_ampersand(&seen["write"], 4) & 0xFF,
            "{seen}"
        );
    }
    let last = session.open("spectrum48");
    let ran = session.run(
        &last,
        json!({ "ticks": 5000, "gather": capturing, "gather_last": true }),
    );
    assert_eq!(ran["gathered"].as_array().unwrap().len(), 32, "{ran}");
    let filing = session.open("spectrum48");
    let path = roms.0.join("captured.jsonl");
    let ran = session.run(
        &filing,
        json!({ "ticks": 5000, "gather": capturing, "path": path }),
    );
    assert_eq!(ran["stopped"], "ticks", "{ran}");
    assert!(ran["written"]["gathered"].as_u64().unwrap() > 128, "{ran}");
    let stopping = session.open("spectrum48");
    let ran = session.run(
        &stopping,
        json!({
            "ticks": 5000,
            "until": [{ "execute": "&3FFF", "capture": { "values": ["cpu.l"] } }],
            "gather": [{ "write": "&9000", "to": "&FFFF" }],
        }),
    );
    assert_eq!(
        (&ran["stopped"], ran["gathered"].as_array().unwrap().len()),
        (&json!("full"), 128),
        "{ran}"
    );
}

#[test]
fn what_capture_takes_is_said_when_it_is_given_otherwise() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let refused = |session: &mut Session, capture: Value| {
        session.refusal(
            "run",
            json!({ "handle": handle, "frames": 1, "until": [{ "execute": 1, "capture": capture }] }),
        )
    };
    let forms = CONDITION_FORMS;
    let capture_forms = "capture is {\"values\": paths, \"memory\": spans}, with at least one \
                         of the two: a path names one of the processor's values under cpu, such \
                         as \"cpu.a\", \"cpu.h\" or \"cpu.ixh\", and a span is {\"address\": \
                         address, \"length\": bytes}, 1 to 64 bytes, 1 if length is not given, \
                         none past &FFFF; the address may be a location, the span then ending \
                         with its memory, or \"cpu.sp\" or \"cpu.pc\", where the register points \
                         at the capture, the span then wrapping past &FFFF to &0000";
    let said = |problem: &str| format!("until[0]: capture: {problem}; {capture_forms}; {forms}");
    for (capture, problem) in [
        (
            json!({}),
            "{} captures nothing; give values or memory".to_owned(),
        ),
        (
            json!({ "values": [], "memory": [] }),
            "{\"values\":[],\"memory\":[]} captures nothing; give values or memory".to_owned(),
        ),
        (json!(["cpu.a"]), "[\"cpu.a\"] is not an object".to_owned()),
        (
            json!({ "registers": ["hl"] }),
            "{\"registers\":[\"hl\"]} has registers; capture takes only values and \
             memory"
                .to_owned(),
        ),
        (
            json!({ "values": "cpu.a" }),
            "values \"cpu.a\" is not a list".to_owned(),
        ),
        (
            json!({ "values": [7] }),
            "values holds 7, which is not a path".to_owned(),
        ),
        (
            json!({ "values": vec!["cpu.a"; 17] }),
            "values names 17 things to capture; give at most 16".to_owned(),
        ),
        (
            json!({ "values": ["crtc.registers[12]"] }),
            "crtc.registers[12] is not under cpu".to_owned(),
        ),
        (
            json!({ "values": ["cpu"] }),
            "cpu holds more than one value; capture each with a path of its own".to_owned(),
        ),
        (
            json!({ "values": ["cpu.program"] }),
            "cpu.program holds more than one value; capture each with a path of its own".to_owned(),
        ),
        (
            json!({ "memory": [{ "address": "&FFFF", "length": 2 }] }),
            "2 bytes from &FFFF run past &FFFF, the end of the processor's memory; give at most \
             1 from there"
                .to_owned(),
        ),
        (
            json!({ "memory": [{ "address": 0, "length": 65 }] }),
            "{\"address\":0,\"length\":65} has a length that is not an integer from 1 to \
             64"
            .to_owned(),
        ),
        (
            json!({ "memory": [{ "address": 0, "length": 0 }] }),
            "{\"address\":0,\"length\":0} has a length that is not an integer from 1 to \
             64"
            .to_owned(),
        ),
        (
            json!({ "memory": [{ "length": 1 }] }),
            "{\"length\":1} has no address".to_owned(),
        ),
        (
            json!({ "memory": [{ "address": 0, "bytes": 1 }] }),
            "{\"address\":0,\"bytes\":1} has bytes; a span takes only address and \
             length"
                .to_owned(),
        ),
        (
            json!({ "memory": [{ "address": 70000 }] }),
            "address 70000 is past &FFFF; an address is a number from 0 to 65535, or hexadecimal \
             from &0000 to &FFFF, written with &, #, $ or 0x before it; \"cpu.sp\" or \"cpu.pc\" \
             stands for the address the register holds; or a location is a memory's name and an \
             offset in it, in hexadecimal after &, #, $ or 0x, such as \"ram &1C000\""
                .to_owned(),
        ),
        (
            json!({ "memory": [{ "address": "cpu.hl" }] }),
            "address \"cpu.hl\" is not an address; an address is a number from 0 to 65535, or \
             hexadecimal from &0000 to &FFFF, written with &, #, $ or 0x before it; \"cpu.sp\" or \
             \"cpu.pc\" stands for the address the register holds; or a location is a memory's \
             name and an offset in it, in hexadecimal after &, #, $ or 0x, such as \"ram &1C000\""
                .to_owned(),
        ),
        (
            json!({ "memory": [{ "address": "rom &3FFF", "length": 2 }] }),
            "2 bytes from rom &3FFF run past rom &3FFF, the end of rom; give at most 1 from there"
                .to_owned(),
        ),
        (
            json!({ "memory": [{ "address": "cpu.sp", "length": 65 }] }),
            "{\"address\":\"cpu.sp\",\"length\":65} has a length that is not an integer from 1 \
             to 64"
                .to_owned(),
        ),
    ] {
        assert_eq!(refused(&mut session, capture), said(&problem));
    }
    let no_pair = refused(&mut session, json!({ "values": ["cpu.hl"] }));
    assert!(
        no_pair.starts_with("until[0]: capture: cpu.hl: z80_t has no field hl; its fields are a, f, b, c, d, e, h, l,"),
        "{no_pair}"
    );
    assert_eq!(
        session.refusal(
            "run",
            json!({ "handle": handle, "frames": 1, "count": [{ "execute": 1, "capture": { "values": ["cpu.a"] } }] })
        ),
        format!(
            "count[0]: count conditions take no capture; capture in until or gather; {forms}"
        )
    );
    let paths = [
        "a", "f", "b", "c", "d", "e", "h", "l", "i", "r", "sp", "pc", "ixh", "ixl", "iyh",
    ]
    .map(|register| format!("cpu.{register}"));
    assert_eq!(
        session.refusal(
            "call",
            json!({
                "handle": handle,
                "address": 0,
                "until": [{ "execute": 1, "capture": { "values": paths[..8] } }],
                "gather": [
                    { "write": 1, "capture": { "values": paths[4..], "memory": [{ "address": 0 }] } },
                    { "write": 2, "capture": { "memory": [{ "address": 1 }] } },
                ],
            })
        ),
        "the captures of until and gather name 17 distinct values and spans; give at most 16 \
         together"
    );
    let span = |address: u16, length: u16| json!({ "address": address, "length": length });
    assert_eq!(
        session.refusal(
            "run",
            json!({
                "handle": handle,
                "ticks": 10,
                "gather": [
                    { "write": 1, "capture": { "memory": [span(0, 64)] } },
                    { "write": 2, "capture": { "memory": [span(0, 64), span(64, 1)] } },
                ],
            })
        ),
        "the captures of until and gather read 65 bytes, each distinct span counted once; give at \
         most 64 together"
    );
    let ran = session.run(
        &handle,
        json!({
            "ticks": 10,
            "gather": [
                { "write": 1, "capture": { "memory": [span(0, 64)] } },
                { "write": 2, "capture": { "values": ["cpu.a"], "memory": [span(0, 64)] } },
            ],
        }),
    );
    assert_eq!(ran["stopped"], "ticks", "{ran}");
}

#[test]
fn a_gathering_that_fills_stops_and_the_next_run_gathers_on() {
    let roms = Roms::programmed("cpc6128.rom", &COUNTING_FROM_9000);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    let gathering = json!([{ "write": "&9000", "to": "&FFFF" }]);
    let mut next = 0x9000;
    for last in [json!(null), json!(false), json!(null)] {
        let mut arguments = json!({ "frames": 1, "gather": gathering });
        if !last.is_null() {
            arguments["gather_last"] = last;
        }
        let ran = session.run(&handle, arguments);
        assert_eq!(ran["stopped"], "full", "{ran}");
        let writes = seen(&ran["gathered"]);
        assert_eq!(writes.len(), 128, "{ran}");
        for (kind, address, value, pc) in writes {
            assert_eq!(
                (kind, address, value, pc),
                ("write", next, Some(1), Some(4))
            );
            next += 1;
        }
    }
}

// One byte written by LD (nn),A, and then PUSH HL over and over: the 128th
// write is the first of a PUSH's two, and the second is kept with it.
#[test]
fn a_gathering_fills_at_the_end_of_the_instruction_that_filled_it() {
    let program = [
        DI, LD_SP, 0x00, 0x90, LD_TO_A, 0x00, 0x80, PUSH_HL, JR, 0xFD,
    ];
    let roms = Roms::programmed("spectrum48.rom", &program);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let gathering = json!([{ "write": "&4000", "to": "&FFFF" }]);
    let ran = session.run(&handle, json!({ "ticks": 10000, "gather": gathering }));
    let writes = seen(&ran["gathered"]);
    assert_eq!(
        (&ran["stopped"], writes.len()),
        (&json!("full"), 129),
        "{ran}"
    );
    assert_eq!(writes[127].3, writes[128].3, "{ran}");
    assert_eq!(ran["pc"], ampersand(8), "{ran}");
}

// The same program counted: LD (&8000),A writes the first place and each
// PUSH two more, the high byte first (UM0080), from a stack at &9000, so
// the 256th is the first byte of the 128th PUSH, &8F01, and its second,
// &8F00, is counted with it.
#[test]
fn a_count_fills_at_the_end_of_the_instruction_that_filled_it() {
    let program = [
        DI, LD_SP, 0x00, 0x90, LD_TO_A, 0x00, 0x80, PUSH_HL, JR, 0xFD,
    ];
    let roms = Roms::programmed("spectrum48.rom", &program);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let counting = json!([{ "write": "&4000", "to": "&FFFF" }]);
    let ran = session.run(&handle, json!({ "ticks": 10000, "count": counting }));
    let mut counted = told(&ran["counted"]);
    assert_eq!(
        (&ran["stopped"], counted.len()),
        (&json!("full"), 257),
        "{ran}"
    );
    counted.sort_by_key(|told| told.tick);
    let pushed: Vec<_> = counted[255..]
        .iter()
        .map(|told| (told.address, told.pc))
        .collect();
    assert_eq!(pushed, [(0x8F01, Some(7)), (0x8F00, Some(7))], "{ran}");
    assert_eq!(ran["pc"], ampersand(8), "{ran}");
}

// Fewer matches than a gathering holds are the same list, gathered first or
// last.
#[test]
fn a_gathering_of_the_last_that_never_fills_lists_every_match() {
    let roms = Roms::programmed("cpc6128.rom", &COUNTING_FROM_9000);
    let mut session = Session::start(&roms);
    let gathering = json!([{ "write": "&9000", "to": "&FFFF" }]);
    let mut gathered = |last: bool| {
        let handle = session.open("cpc6128");
        let ran = session.run(
            &handle,
            json!({ "ticks": 1000, "gather": gathering, "gather_last": last }),
        );
        assert_eq!(ran["stopped"], "ticks", "{ran}");
        ran["gathered"].clone()
    };
    let first = gathered(false);
    let count = first.as_array().unwrap().len();
    assert!((10..128).contains(&count), "{first}");
    assert_eq!(gathered(true), first);
}

// A run gathering the last matches, stopped where the program's 256th pass
// writes &90FF, lists the last 128 of what its twin gathers over the same
// stretch in runs that fill and gather on, the last of them the write that
// stopped it, made by LD (HL),A at &000C.
#[test]
fn gathering_the_last_is_the_tail_of_gathering_it_all() {
    for (file, machine, port, port_address) in [
        (
            "cpc6128.rom",
            "cpc6128",
            json!({ "out": "&7F00", "mask": "&C000" }),
            0x7F00,
        ),
        (
            "spectrum48.rom",
            "spectrum48",
            json!({ "out": "&FE", "mask": "&01" }),
            0x00FE,
        ),
    ] {
        let roms = Roms::programmed(file, &passing(port_address));
        let mut session = Session::start(&roms);
        let conditions = json!([
            { "execute": 0, "to": "&3FFF" },
            { "read": "&9000", "to": "&90FF" },
            { "write": "&7F00", "to": "&90FF" },
            port,
        ]);
        let until = json!([{ "write": "&90FF" }]);
        let handle = session.open(machine);
        let mut all = Vec::new();
        let ended = loop {
            let ran = session.run(
                &handle,
                json!({ "frames": 50, "until": until, "gather": conditions }),
            );
            all.extend(ran["gathered"].as_array().unwrap().iter().cloned());
            if ran["stopped"] != "full" {
                break ran;
            }
        };
        let twin = session.open(machine);
        let last = session.run(
            &twin,
            json!({ "frames": 50, "until": until, "gather": conditions, "gather_last": true }),
        );
        assert_eq!(
            (&last["stopped"], &last["tick"], &last["matched"]),
            (&json!("matched"), &ended["tick"], &ended["matched"]),
            "{machine}: {last}"
        );
        assert!(all.len() > 1000, "{machine}: {} gathered", all.len());
        assert_eq!(last["gathered"], json!(all[all.len() - 128..]), "{machine}");
        let (kind, address, _, pc) = *seen(&last["gathered"]).last().unwrap();
        assert_eq!((kind, address, pc), ("write", 0x90FF, Some(0x000C)));
    }
}

// A CPC's Gate Array answers &7Fxx, A15 low and A14 high ("The Gate Array",
// Grim, https://web.archive.org/web/20260710174425/https://www.grimware.org/doku.php/documentations/devices/gatearray),
// and "Every even I/O address will address the ULA" of a Spectrum (comp.sys.sinclair
// FAQ, 16K/48K reference, https://worldofspectrum.org/faq/reference/48kreference.htm).
#[test]
fn a_port_matches_on_the_bits_its_device_decodes() {
    let cpc_program = [
        DI, LD_BC, 0x10, 0x7F, OUT_C_C[0], OUT_C_C[1], LD_BC, 0x54, 0x7E, OUT_C_C[0], OUT_C_C[1],
        LD_BC, 0x01, 0xBC, OUT_C_C[0], OUT_C_C[1], HALT,
    ];
    let roms = Roms::programmed("cpc6128.rom", &cpc_program);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    let gathering = json!([{ "out": "&7F00", "mask": "&C000" }]);
    let ran = session.run(&handle, json!({ "ticks": 200, "gather": gathering }));
    assert_eq!(
        seen(&ran["gathered"]),
        [
            ("out", 0x7F10, Some(0x10), Some(0x0004)),
            ("out", 0x7E54, Some(0x54), Some(0x0009)),
        ],
        "{ran}"
    );
    let spectrum_program = [
        DI, LD_A, 0x07, OUT_N_A, 0xFE, OUT_N_A, 0xFF, IN_A_N, 0xFE, HALT,
    ];
    let roms = Roms::programmed("spectrum48.rom", &spectrum_program);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let gathering = json!([
        { "out": "&FE", "mask": "&01" },
        { "in": "&FE", "mask": "&01" },
    ]);
    let ran = session.run(&handle, json!({ "ticks": 200, "gather": gathering }));
    let ports: Vec<_> = seen(&ran["gathered"])
        .into_iter()
        .map(|(kind, port, _, pc)| (kind, port, pc))
        .collect();
    assert_eq!(
        ports,
        [("out", 0x07FE, Some(0x0003)), ("in", 0x07FE, Some(0x0007))],
        "{ran}"
    );
    // The byte read is the one IN A,(n) left in A.
    let read = &ran["gathered"][1]["value"];
    assert_eq!(
        json!(after_ampersand(read, 2)),
        session.inspect(&handle, "cpu.a"),
        "{ran}"
    );
}

// "A port nothing answers reads the floating bus", and "the read finds
// whatever the ULA has on its half at that moment — a byte of the screen it
// is fetching, or the board's 0xFF when it fetches nothing", which changes
// from one T-state to the next while the picture is drawn, from the first
// T-state the ULA contends, 14336 after the interrupt on a 48K; "The
// processor takes the byte on the read's last T-state, so that is where a
// port is answered" (the emulator's spectrum.h and ula.h, at e2c7278). So the
// byte a read reports is the one IN A,(n) leaves in A, wherever it lands.
#[test]
fn a_port_read_reports_the_byte_the_processor_takes() {
    let roms = Roms::programmed("spectrum48.rom", &[DI, IN_A_N, 0xFF, JR, 0xFC]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.poke(&handle, json!("&4000"), &digit_pairs(&[0x55; 0x1000]));
    session.poke(&handle, json!("&5000"), &digit_pairs(&[0x55; 0x800]));
    session.poke(&handle, json!("&5800"), &digit_pairs(&[0x38; 0x300]));
    session.run(&handle, json!({ "ticks": 14336 }));
    let reading = json!([{ "in": "&FF", "mask": "&FF", "capture": { "values": ["cpu.a"] } }]);
    let ran = session.run(&handle, json!({ "ticks": 2000, "gather": reading }));
    let read: Vec<(u64, u64)> = ran["gathered"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|seen| {
            (
                after_ampersand(&seen["value"], 2),
                seen["captured"]["values"]["cpu.a"].as_u64().expect("A"),
            )
        })
        .collect();
    assert!(read.iter().all(|(value, a)| value == a), "{read:02X?}");
    for byte in [0x55, 0x38, 0xFF] {
        assert!(read.iter().any(|(value, _)| *value == byte), "{read:02X?}");
    }
}

// While bits 7 and 6 of the PPI's port C are 1 and 0, "the PSG will take the
// data at PPI Port A and write it into the selected PSG register" ("AY-3-8912
// PSG", Kevin Thacker's cpctech,
// https://web.archive.org/web/20220626135348/https://cpctech.cpcwiki.de/docs/psg.html).
// The routine at &0100 is that page's .write_to_psg, the register in C and
// the byte in A, and the program first writes the page's %10000010, "Port A
// output, Port B input, Port C output". The emulator runs the PSG at each
// access to the PPI, by port C as the access leaves it (its cpc.c, run_psg),
// so an OUT to port C, an IN from port B and the control word &0F write
// again: D7 0 makes it "the control word for bit set/reset", D3 to D1 name
// PC7, and D0 is "1 = Set". The mode word %10010010 makes port A an input,
// after which "the internal latch is cleared in All Ports" (OKI's MSM82C55A-2
// datasheet,
// https://web.archive.org/web/20240918052821/https://cpctech.cpcwiki.de/docs/datasheet/msm82c55a.pdf),
// so PC7 set once more gives the PSG an input's &FF (the emulator's ppi.h).
// The Gate Array, &7Fxx, has A11 high, and the PPI answers A11 low.
const WRITING_THROUGH_THE_PPI: [u8; 58] = [
    DI, LD_SP, 0x00, 0xC0, LD_BC, 0x82, 0xF7, OUT_C_C[0], OUT_C_C[1], LD_C, 1, LD_A, 0xFF, CALL,
    0x00, 0x01, LD_C, 7, LD_A, 0x3E, CALL, 0x00, 0x01, LD_BC, 0x80, 0xF6, OUT_C_C[0], OUT_C_C[1],
    LD_BC, 0x10, 0x7F, OUT_C_C[0], OUT_C_C[1], LD_B, 0xF5, IN_A_C[0], IN_A_C[1], LD_BC, 0x00, 0xF6,
    OUT_C_C[0], OUT_C_C[1], LD_BC, 0x0F, 0xF7, OUT_C_C[0], OUT_C_C[1], LD_BC, 0x92, 0xF7,
    OUT_C_C[0], OUT_C_C[1], LD_BC, 0x0F, 0xF7, OUT_C_C[0], OUT_C_C[1], HALT,
];
const WRITE_TO_PSG: [u8; 29] = [
    LD_B, 0xF4, OUT_C_C[0], OUT_C_C[1], LD_BC, 0xC0, 0xF6, OUT_C_C[0], OUT_C_C[1], LD_BC, 0x00,
    0xF6, OUT_C_C[0], OUT_C_C[1], LD_B, 0xF4, OUT_C_A[0], OUT_C_A[1], LD_BC, 0x80, 0xF6,
    OUT_C_C[0], OUT_C_C[1], LD_BC, 0x00, 0xF6, OUT_C_C[0], OUT_C_C[1], RET,
];

// Each match as its register, its byte and where the instruction that made it
// begins.
fn psg_writes(list: &Value) -> Vec<(u64, u64, u64)> {
    list.as_array()
        .expect("a list")
        .iter()
        .map(|seen| {
            (
                seen["psg"].as_u64().expect("a register"),
                after_ampersand(&seen["value"], 2),
                after_ampersand(&seen["pc"], 4),
            )
        })
        .collect()
}

#[test]
fn a_psg_write_is_matched_at_each_access_to_the_ppi_that_leaves_it_writing() {
    let roms = Roms::programmed("cpc6128.rom", &WRITING_THROUGH_THE_PPI);
    roms.write_at("cpc6128.rom", 0x100, &WRITE_TO_PSG);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    let registers = json!([{ "psg": 0, "to": 15 }]);
    let ran = session.run(&handle, json!({ "frames": 1, "gather": registers }));
    assert_eq!(ran["stopped"], "halted", "{ran}");
    assert_eq!(
        psg_writes(&ran["gathered"]),
        [
            (1, 0xFF, 0x0115),
            (7, 0x3E, 0x0115),
            (7, 0x3E, 0x001A),
            (7, 0x3E, 0x0023),
            (7, 0x3E, 0x002D),
            (7, 0xFF, 0x0037),
        ],
        "{ran}"
    );
    // R1 "stores the most significant 4 bits of the period" (SOFT 968,
    // Appendix IX), so it keeps &0F of &FF.
    assert_eq!(session.inspect(&handle, "psg.registers[1]"), 0x0F);
    assert_eq!(session.inspect(&handle, "psg.registers[7]"), 0xFF);
    let journal = session.answer("journal", json!({ "handle": handle }));
    assert_eq!(
        journal["entries"][1]["arguments"]["gather"],
        json!([{ "psg": 0, "to": 15 }])
    );

    let handle = session.open("cpc6128");
    let ran = session.run(
        &handle,
        json!({ "frames": 1, "until": [{ "psg": 7, "to": 7 }] }),
    );
    assert_eq!(
        (&ran["stopped"], &ran["pc"]),
        (&json!("matched"), &json!("&0117"))
    );
    assert_eq!(psg_writes(&ran["matched"]), [(7, 0x3E, 0x0115)]);
    let journal = session.answer("journal", json!({ "handle": handle }));
    assert_eq!(
        journal["entries"][1]["arguments"]["until"],
        json!([{ "psg": 7 }])
    );
    let handle = session.open("cpc6128");
    let ran = session.run(
        &handle,
        json!({ "frames": 1, "until": [{ "psg": 1 }, { "out": "&F680", "mask": "&FFFF" }] }),
    );
    let kinds: Vec<_> = ran["matched"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|seen| {
            if seen.get("out").is_some() {
                "out"
            } else {
                "psg"
            }
        })
        .collect();
    assert_eq!(kinds, ["out", "psg"], "{ran}");

    let counted = |session: &mut Session, count_by: &str| {
        let handle = session.open("cpc6128");
        let ran = session.run(
            &handle,
            json!({ "frames": 1, "count": registers, "count_by": count_by }),
        );
        ran["counted"]
            .as_array()
            .expect("a count")
            .iter()
            .map(|place| {
                (
                    place["psg"].as_u64().expect("a register"),
                    after_ampersand(&place["pc"], 4),
                    place["count"].as_u64().expect("a count"),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        counted(&mut session, "address"),
        [(1, 0x0115, 1), (7, 0x0115, 5)]
    );
    assert_eq!(
        counted(&mut session, "pc"),
        [
            (7, 0x001A, 1),
            (7, 0x0023, 1),
            (7, 0x002D, 1),
            (7, 0x0037, 1),
            (1, 0x0115, 2),
        ]
    );
}

// The six high order address bits of the PSG "function as "chip selects"", of
// which DA7 to DA4 are "programmed to recognize only a 0000 code", and "A
// valid high order address latches the register address" (General
// Instrument's AY-3-8910/8912 data manual, February 1979, §2.1.1,
// https://raw.githubusercontent.com/floooh/emu-info/93d132fc30509f4ff4c147d53b8f92b81999dcc5/gi/GI_AY-3-8910_Feb-1979.pdf).
// An address that fails the match leaves the chip unselected, as reset does,
// taking no write until an address passes (deathsoft and lvd's model of the
// die, PSG_SEL,
// https://github.com/lvd2/ay-3-8910_reverse_engineered/blob/cf8d14db0aec5ae86ed4f4e6e67bf14c40a42d77/rtl/ay_model.v),
// and the emulator resets the chip at power-on (its cpc.c, cpc_init, and
// ay38910.c, ay38910_init, at 2898ddd). The program leaves port C giving
// WRITE from before the first address, so that a chip selected at power-on
// would be written at &000C and by the routine's first OUT, at &0102; then,
// through the routine at &0100, it writes &0A to register 1, &A5 after giving
// 16 as the address, and, from &001C, &55 to register 0.
const WRITING_PAST_REGISTER_15: [u8; 36] = [
    DI, LD_SP, 0x00, 0xC0, LD_BC, 0x82, 0xF7, OUT_C_C[0], OUT_C_C[1], LD_BC, 0x80, 0xF6,
    OUT_C_C[0], OUT_C_C[1], LD_C, 1, LD_A, 0x0A, CALL, 0x00, 0x01, LD_C, 16, LD_A, 0xA5, CALL,
    0x00, 0x01, LD_C, 0, LD_A, 0x55, CALL, 0x00, 0x01, HALT,
];

#[test]
fn a_psg_write_after_an_address_above_15_is_no_match() {
    let roms = Roms::programmed("cpc6128.rom", &WRITING_PAST_REGISTER_15);
    roms.write_at("cpc6128.rom", 0x100, &WRITE_TO_PSG);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    assert_eq!(session.inspect(&handle, "psg.chip_selected"), false);
    assert_eq!(session.inspect(&handle, "psg.selected"), 0);
    let gather = json!([{ "psg": 0, "to": 15 }]);
    let ran = session.run(
        &handle,
        json!({ "frames": 1, "until": [{ "execute": "&001C" }], "gather": gather }),
    );
    assert_eq!(ran["stopped"], "matched", "{ran}");
    assert_eq!(psg_writes(&ran["gathered"]), [(1, 0x0A, 0x0115)], "{ran}");
    assert_eq!(session.inspect(&handle, "psg.chip_selected"), false);
    assert_eq!(session.inspect(&handle, "psg.selected"), 1);
    assert_eq!(session.inspect(&handle, "psg.registers[0]"), 0);
    assert_eq!(session.inspect(&handle, "psg.registers[1]"), 0x0A);
    let ran = session.run(&handle, json!({ "frames": 1, "gather": gather }));
    assert_eq!(ran["stopped"], "halted", "{ran}");
    assert_eq!(psg_writes(&ran["gathered"]), [(0, 0x55, 0x0115)], "{ran}");
    assert_eq!(session.inspect(&handle, "psg.chip_selected"), true);
}

// "For CPCEMU compatibility, this byte should be in the range 0-15", note 17
// says of the index of the selected PSG register, at &5A ("Snapshot (.SNA)
// file format", Kevin
// Thacker's cpctech,
// https://web.archive.org/web/20260721051400/https://cpctech.cpcwiki.de/docs/snapshot.html),
// and the emulator writes a PSG left unselected as its register plus 16, and
// reads any byte above 15 there as one, selecting the low four bits first
// (its cpc_snapshot.h, and cpc_snapshot_load and cpc_snapshot_save in
// cpc_snapshot.c, at 2898ddd).
#[test]
fn a_psg_left_unselected_is_saved_and_opened_past_15() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    session.set(&handle, json!({ "psg.selected": 5 }));
    let saved = roms.0.join("unselected.sna");
    session.answer("snapshot_save", json!({ "handle": handle, "path": saved }));
    assert_eq!(fs::read(&saved).unwrap()[0x5A], 0x15);
    let reopened = session.open_from("cpc464", &saved);
    assert_eq!(session.inspect(&reopened, "psg.chip_selected"), false);
    assert_eq!(session.inspect(&reopened, "psg.selected"), 5);
    let mut snapshot = cpc_snapshot(64, 1);
    snapshot[0x5A] = 0x13;
    let opened = session.open_from("cpc464", &roms.write("past-15.sna", &snapshot));
    assert_eq!(session.inspect(&opened, "psg.chip_selected"), false);
    assert_eq!(session.inspect(&opened, "psg.selected"), 3);
}

// "The 6845 is selected when bit 14 of the I/O port address is set to '0'",
// and its ports are "&BCxx Select 6845 register", "&BDxx Write 6845 register
// data" and "&BFxx (note 1) Read only" ("CRTC", Kevin Thacker's cpctech,
// https://web.archive.org/web/20220626145908id_/https://cpctech.cpcwiki.de/docs/crtcnew.html).
// "the CRTCs are not connected to the Z80A's RD and WR pins", so "with the IN
// A,(n) instruction, it is possible to send the contents of A to the An
// port", as LD A,%00011001 then IN A,(#FF) "Sends the value of A (#19) to the
// last selected CRTC register" (Longshot's Amstrad CPC CRTC Compendium,
// v1.11, ch. 4.4.2, https://shaker.logonsystem.eu/ACCC1.11-EN.pdf), and "if
// a read instruction is used on a write register of the CRTC, then a data is
// sent to the CRTC" (the same), so that IN A,(&00) with A at &0C selects R12.
// IN A,(&FF) with A at &01 reaches &01FF, the PPI's port B as well as the
// 6845's write port, since "It is entirely possible to select multiple devices
// and access these simultaneously" ("I/O port allocation", cpctech,
// https://web.archive.org/web/20220626023021id_/https://cpctech.cpcwiki.de/docs/iopord.html),
// where the Compendium's example, at a port the PPI does not answer, does not
// say what the 6845 is given; the emulator gives it A, &01, all the same. The
// address register "is a 5-bit register used to select 18 internal control
// registers (R0--R17) [...] Programming the data from 18 to 31 produces no
// results", R16 and R17 are "read only", and R4's "data is within 7-bit"
// (Hitachi's HD6845S datasheet, as cpctech transcribes it,
// https://web.archive.org/web/20220626023757id_/https://cpctech.cpcwiki.de/docs/hd6845s/hd6845sp.htm).
const WRITING_THE_6845: [u8; 65] = [
    DI, LD_BC, 0x04, 0xBC, OUT_C_C[0], OUT_C_C[1], LD_BC, 0xFF, 0xBD, OUT_C_C[0], OUT_C_C[1],
    OUT_C_C[0], OUT_C_C[1], LD_BC, 0x0C, 0xBC, OUT_C_C[0], OUT_C_C[1], LD_A, 0x19, IN_A_N, 0xFF,
    LD_BC, 0x14, 0xBC, OUT_C_C[0], OUT_C_C[1], LD_BC, 0x55, 0xBD, OUT_C_C[0], OUT_C_C[1], LD_BC,
    0x10, 0xBC, OUT_C_C[0], OUT_C_C[1], LD_BC, 0xAA, 0xBD, OUT_C_C[0], OUT_C_C[1], LD_B, 0xBF,
    IN_A_C[0], IN_A_C[1], LD_A, 0x0C, IN_A_N, 0x00, LD_BC, 0x20, 0xBD, OUT_C_C[0], OUT_C_C[1],
    LD_BC, 0x0D, 0xBC, OUT_C_C[0], OUT_C_C[1], LD_A, 0x01, IN_A_N, 0xFF, HALT,
];

// Each match as its register, its byte and where the instruction that made it
// begins.
fn crtc_writes(list: &Value) -> Vec<(u64, u64, u64)> {
    list.as_array()
        .expect("a list")
        .iter()
        .map(|seen| {
            (
                seen["crtc"].as_u64().expect("a register"),
                after_ampersand(&seen["value"], 2),
                after_ampersand(&seen["pc"], 4),
            )
        })
        .collect()
}

#[test]
fn a_6845_register_is_matched_where_its_write_port_is_reached_an_in_among_them() {
    let roms = Roms::programmed("cpc6128.rom", &WRITING_THE_6845);
    let mut session = Session::start(&roms);
    let gathered = |session: &mut Session, condition: Value| {
        let handle = session.open("cpc6128");
        let ran = session.run(&handle, json!({ "frames": 1, "gather": [condition] }));
        assert_eq!(ran["stopped"], "halted", "{ran}");
        let journal = session.answer("journal", json!({ "handle": handle }));
        (
            crtc_writes(&ran["gathered"]),
            journal["entries"][1]["arguments"]["gather"][0].clone(),
            handle,
        )
    };
    let (written, journaled, handle) = gathered(&mut session, json!({ "crtc": 0, "to": 31 }));
    assert_eq!(
        written,
        [
            (4, 0xFF, 0x0009),
            (4, 0xFF, 0x000B),
            (12, 0x19, 0x0014),
            (20, 0x55, 0x001E),
            (16, 0xAA, 0x0028),
            (12, 0x20, 0x0035),
            (13, 0x01, 0x003E),
        ]
    );
    assert_eq!(journaled, json!({ "crtc": 0, "to": 31 }));
    assert_eq!(session.inspect(&handle, "crtc.registers[4]"), 0x7F);
    assert_eq!(session.inspect(&handle, "crtc.registers[12]"), 0x20);
    assert_eq!(session.inspect(&handle, "crtc.registers[13]"), 0x01);
    assert_eq!(session.inspect(&handle, "crtc.registers[16]"), 0);
    let handle = session.open("cpc6128");
    let ran = session.run(
        &handle,
        json!({ "frames": 1, "gather": [{ "in": "&BC00", "mask": "&4300" }] }),
    );
    let selected: Vec<(&str, u64, Option<u64>)> = seen(&ran["gathered"])
        .into_iter()
        .map(|(kind, port, _, pc)| (kind, port, pc))
        .collect();
    assert_eq!(selected, [("in", 0x0C00, Some(0x0030))]);
    let (written, journaled, _) = gathered(
        &mut session,
        json!({ "crtc": 0, "to": 31, "changes": true }),
    );
    assert_eq!(
        written,
        [
            (4, 0xFF, 0x0009),
            (12, 0x19, 0x0014),
            (12, 0x20, 0x0035),
            (13, 0x01, 0x003E),
        ]
    );
    assert_eq!(journaled, json!({ "crtc": 0, "to": 31, "changes": true }));
    let (written, journaled, _) = gathered(
        &mut session,
        json!({ "crtc": 4, "to": 20, "value": "&10", "value_to": "&60" }),
    );
    assert_eq!(
        written,
        [(12, 0x19, 0x0014), (20, 0x55, 0x001E), (12, 0x20, 0x0035)]
    );
    assert_eq!(
        journaled,
        json!({ "crtc": 4, "to": 20, "value": "&10", "value_to": "&60" })
    );

    let handle = session.open("cpc6128");
    let ran = session.run(&handle, json!({ "frames": 1, "until": [{ "crtc": 12 }] }));
    assert_eq!(
        (&ran["stopped"], &ran["pc"]),
        (&json!("matched"), &json!("&0016"))
    );
    assert_eq!(crtc_writes(&ran["matched"]), [(12, 0x19, 0x0014)]);

    let handle = session.open("cpc6128");
    let ran = session.run(
        &handle,
        json!({ "frames": 1, "count": [{ "crtc": 0, "to": 31 }] }),
    );
    let counted: Vec<(u64, u64)> = ran["counted"]
        .as_array()
        .expect("a count")
        .iter()
        .map(|place| {
            (
                place["crtc"].as_u64().expect("a register"),
                place["count"].as_u64().expect("a count"),
            )
        })
        .collect();
    assert_eq!(counted, [(4, 2), (12, 2), (13, 1), (16, 1), (20, 1)]);
}

// R12 selected, then written by an OUT (C),r at &0009, an OUT (n),A at &000D,
// whose A is both the port's top half and the byte, and an OUTI at &0015,
// which takes B down to &BD before it sends the byte at HL (Zilog's Z80 CPU
// User Manual); then R3 written by an OUT (C),r at &001F.
const WRITING_THE_6845_EACH_WAY: [u8; 35] = [
    DI, LD_BC, 0x0C, 0xBC, OUT_C_C[0], OUT_C_C[1], LD_BC, 0x20, 0xBD, OUT_C_C[0], OUT_C_C[1], LD_A,
    0xBD, OUT_N_A, 0x00, LD_HL, 0x22, 0x00, LD_BC, 0x00, 0xBE, OUTI[0], OUTI[1], LD_BC, 0x03, 0xBC,
    OUT_C_C[0], OUT_C_C[1], LD_BC, 0x05, 0xBD, OUT_C_C[0], OUT_C_C[1], HALT, 0x15,
];

// "OUT (C),r8 4 µsec 3rd µsec 4th µsec", "OUT (n),A 3 µsec 3rd µsec 3rd µsec"
// and "OUTI 5 µsec 5th µsec 5th µsec": the microsecond each writes a 6845
// register in, on types 0, 1 and 2, then on 3 and 4 (the Compendium, ch.
// 4.4.3). A write is matched where the chip takes it, and changes compares the
// register across that tick. The board hands an R3 to a type 3 or 4 ahead of
// the clock's tick (hand_over_a_held_write in the emulator's src/cpc.c).
#[test]
fn a_6845_register_is_matched_where_the_6845_takes_the_write_on_every_type() {
    let roms = Roms::programmed("cpc6128.rom", &WRITING_THE_6845_EACH_WAY);
    let mut session = Session::start(&roms);
    for crtc_type in 0..=4 {
        let late = if crtc_type < 3 { 3 } else { 4 };
        for condition in [
            json!({ "crtc": 0, "to": 31 }),
            json!({ "crtc": 0, "to": 31, "changes": true }),
        ] {
            let opened = session.answer(
                "machine_open",
                json!({ "machine": "cpc6128", "crtc_type": crtc_type }),
            );
            let handle = opened["handle"].as_str().unwrap().to_owned();
            let ran = session.run(
                &handle,
                json!({
                    "frames": 1,
                    "gather": [{ "execute": "&0000", "to": "&0040" }, condition],
                }),
            );
            assert_eq!(ran["stopped"], "halted", "{ran}");
            let mut begun = BTreeMap::new();
            let mut written = Vec::new();
            for seen in ran["gathered"].as_array().expect("a list") {
                let tick = seen["tick"].as_u64().expect("a tick");
                if !seen["execute"].is_null() {
                    begun.insert(after_ampersand(&seen["execute"], 4), tick);
                    continue;
                }
                let pc = after_ampersand(&seen["pc"], 4);
                written.push((
                    seen["crtc"].as_u64().expect("a register"),
                    after_ampersand(&seen["value"], 2),
                    pc,
                    (tick - begun[&pc]).div_ceil(4),
                ));
            }
            assert_eq!(
                written,
                [
                    (12, 0x20, 0x0009, late),
                    (12, 0xBD, 0x000D, 3),
                    (12, 0x15, 0x0015, 5),
                    (3, 0x05, 0x001F, late),
                ],
                "type {crtc_type}, {condition}"
            );
        }
    }
}

// Writes from &0000 on: LD (HL),n at &0004 and again at &0006 writes 5 to
// &8000, LD A,(HL) at &0008 reads it back, LD (HL),n at &0009 writes 6 there,
// and LD (nn),A at &000D writes &AA to &0001, in "the 16K ROM which occupies
// the lowest part of the address space" ("16K/48K reference",
// https://worldofspectrum.org/faq/reference/48kreference.htm).
const WRITING_THE_SAME_AND_OTHERWISE: [u8; 17] = [
    DI, LD_HL, 0x00, 0x80, LD_AT_HL, 5, LD_AT_HL, 5, LD_A_AT_HL, LD_AT_HL, 6, LD_A, 0xAA, LD_TO_A,
    0x01, 0x00, HALT,
];

#[test]
fn a_value_and_changes_match_only_the_bytes_they_name() {
    let roms = Roms::programmed("spectrum48.rom", &WRITING_THE_SAME_AND_OTHERWISE);
    let mut session = Session::start(&roms);
    let mut gathered = |condition: Value| {
        let handle = session.open("spectrum48");
        let ran = session.run(&handle, json!({ "ticks": 1000, "gather": [condition] }));
        assert_eq!(ran["stopped"], "halted", "{ran}");
        let journal = session.answer("journal", json!({ "handle": handle }));
        (
            seen(&ran["gathered"]),
            journal["entries"][1]["arguments"]["gather"][0].clone(),
        )
    };
    let write = |address, value, pc| ("write", address, Some(value), Some(pc));
    assert_eq!(
        gathered(json!({ "write": 0, "to": "&FFFF" })).0,
        [
            write(0x8000, 5, 0x0004),
            write(0x8000, 5, 0x0006),
            write(0x8000, 6, 0x0009),
            write(0x0001, 0xAA, 0x000D),
        ]
    );
    assert_eq!(
        gathered(json!({ "write": 0, "to": "&FFFF", "changes": true })).0,
        [write(0x8000, 5, 0x0004), write(0x8000, 6, 0x0009)]
    );
    assert_eq!(
        gathered(json!({ "write": "&8000", "value": 5 })),
        (
            vec![write(0x8000, 5, 0x0004), write(0x8000, 5, 0x0006)],
            json!({ "write": "&8000", "value": "&05" })
        )
    );
    assert_eq!(
        gathered(json!({ "write": "&8000", "value": "#05", "changes": true })),
        (
            vec![write(0x8000, 5, 0x0004)],
            json!({ "write": "&8000", "value": "&05", "changes": true })
        )
    );
    assert_eq!(
        gathered(json!({ "write": 0, "to": "&FFFF", "value": 6, "value_to": 255 })),
        (
            vec![write(0x8000, 6, 0x0009), write(0x0001, 0xAA, 0x000D)],
            json!({ "write": "&0000", "to": "&FFFF", "value": "&06", "value_to": "&FF" })
        )
    );
    assert_eq!(
        gathered(json!({ "write": "&8000", "value": 0, "value_to": "&FF", "changes": false })),
        (
            vec![
                write(0x8000, 5, 0x0004),
                write(0x8000, 5, 0x0006),
                write(0x8000, 6, 0x0009),
            ],
            json!({ "write": "&8000" })
        )
    );
    assert_eq!(
        gathered(json!({ "read": "&8000", "value": 5 })).0,
        [("read", 0x8000, Some(5), Some(0x0008))]
    );
    assert_eq!(gathered(json!({ "read": "&8000", "value": 6 })).0, []);

    let handle = session.open("spectrum48");
    let ran = session.run(
        &handle,
        json!({ "ticks": 1000, "until": [{ "write": "&8000", "value": 6, "changes": true }] }),
    );
    assert_eq!(
        (&ran["stopped"], &ran["pc"]),
        (&json!("matched"), &json!("&000B"))
    );
    let handle = session.open("spectrum48");
    let ran = session.run(
        &handle,
        json!({ "ticks": 1000, "count": [{ "write": "&8000", "value": 5 }] }),
    );
    assert_eq!(ran["counted"][0]["count"], 2, "{ran}");
    assert_eq!(ran["counted"].as_array().map(Vec::len), Some(1), "{ran}");
}

// Counts HL from 1 to &0300 at &0004, writes each count to &8000 with LD
// (nn),HL at &0005, L to nn and H to nn+1 (Z80 CPU User Manual, UM0080), nn's
// cycle before nn+1's (comp.sys.sinclair FAQ, 16K/48K reference,
// https://worldofspectrum.org/faq/reference/48kreference.htm), and reads &9000
// at &0008 after each write.
const COUNTING: [u8; 17] = [
    DI, LD_HL, 0x00, 0x00, INC_HL, LD_HL_TO, 0x00, 0x80, LD_A_FROM, 0x00, 0x90, LD_A_H, CP_N, 3,
    JR_NZ, 0xF4, HALT,
];

fn reading_when(address: Value, bytes: &str) -> Value {
    json!({ "read": "&9000", "when": { "address": address, "bytes": bytes } })
}

fn run_afresh(session: &mut Session, machine: &str, arguments: Value) -> (String, Value) {
    let handle = session.open(machine);
    let ran = session.run(&handle, arguments);
    (handle, ran)
}

// A client without when stops at every read and peeks, until the count it
// wants is there.
#[test]
fn when_stops_where_a_stop_and_a_peek_would_find_its_bytes() {
    let roms = Roms::programmed("spectrum48.rom", &COUNTING);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let found = loop {
        let ran = session.run(
            &handle,
            json!({ "ticks": 100_000, "until": [{ "read": "&9000" }] }),
        );
        assert_eq!(ran["stopped"], "matched", "{ran}");
        if session.peek(&handle, json!("&8000"), 2) == "3B01" {
            break ran;
        }
    };
    let (_, ran) = run_afresh(
        &mut session,
        "spectrum48",
        json!({ "ticks": 100_000, "until": [reading_when(json!("&8000"), "3B 01")] }),
    );
    assert_eq!(
        (&ran["stopped"], &ran["tick"], &ran["pc"], &ran["matched"]),
        (
            &found["stopped"],
            &found["tick"],
            &found["pc"],
            &found["matched"]
        )
    );

    for (address, bytes, peeked, journaled) in [
        (json!(32768), "3b01", "3B01", "3B 01"),
        (json!("&8000"), "3B ??", "3B00", "3B ??"),
        (json!("#8000"), "??01", "0001", "?? 01"),
    ] {
        let (handle, ran) = run_afresh(
            &mut session,
            "spectrum48",
            json!({ "ticks": 100_000, "until": [reading_when(address, bytes)] }),
        );
        assert_eq!(ran["stopped"], "matched", "{ran}");
        assert_eq!(session.peek(&handle, json!("&8000"), 2), peeked);
        let journal = session.answer("journal", json!({ "handle": handle }));
        assert_eq!(
            journal["entries"][1]["arguments"]["until"][0]["when"],
            json!({ "address": "&8000", "bytes": journaled })
        );
    }

    let any_page = reading_when(json!("&8000"), "3B ??");
    let (_, gathered) = run_afresh(
        &mut session,
        "spectrum48",
        json!({ "ticks": 100_000, "gather": [any_page] }),
    );
    assert_eq!(gathered["stopped"], "halted", "{gathered}");
    let handle = session.open("spectrum48");
    let mut stops = Vec::new();
    loop {
        let ran = session.run(&handle, json!({ "ticks": 100_000, "until": [any_page] }));
        if ran["stopped"] == "halted" {
            break;
        }
        assert_eq!(ran["stopped"], "matched", "{ran}");
        stops.extend(ran["matched"].as_array().expect("matches").iter().cloned());
    }
    assert_eq!(stops.len(), 3);
    assert_eq!(gathered["gathered"], json!(stops));
    let (_, counted) = run_afresh(
        &mut session,
        "spectrum48",
        json!({ "ticks": 100_000, "count": [any_page] }),
    );
    assert_eq!(
        (
            &counted["counted"][0]["count"],
            counted["counted"].as_array().map(Vec::len)
        ),
        (&json!(3), Some(1)),
        "{counted}"
    );
}

#[test]
fn when_reads_memory_as_the_match_is_made() {
    let roms = Roms::programmed("spectrum48.rom", &COUNTING);
    let mut session = Session::start(&roms);
    let until = |condition: Value| json!({ "ticks": 100_000, "until": [condition] });
    let when = |bytes: &str| json!({ "address": "&8000", "bytes": bytes });

    let (handle, ran) = run_afresh(
        &mut session,
        "spectrum48",
        until(json!({ "execute": "&0005", "when": when("3B 01") })),
    );
    assert_eq!(
        (&ran["stopped"], &ran["pc"]),
        (&json!("matched"), &json!("&0005"))
    );
    assert_eq!(
        (
            session.inspect(&handle, "cpu.h"),
            session.inspect(&handle, "cpu.l")
        ),
        (json!(0x01), json!(0x3C))
    );

    let write = |address, value| vec![("write", address, Some(value), Some(0x0005))];
    for (condition, matched, peeked) in [
        (
            json!({ "write": "&8000", "when": when("3B 01") }),
            write(0x8000, 0x3B),
            "3B01",
        ),
        (
            json!({ "write": "&8000", "when": when("00 02") }),
            write(0x8000, 0x00),
            "0003",
        ),
    ] {
        let (handle, ran) = run_afresh(&mut session, "spectrum48", until(condition));
        assert_eq!(ran["stopped"], "matched", "{ran}");
        assert_eq!(seen(&ran["matched"]), matched);
        assert_eq!(session.peek(&handle, json!("&8000"), 2), peeked);
    }
    for (condition, gathered) in [
        (
            json!({ "write": "&8001", "when": when("00 02") }),
            write(0x8001, 0x02),
        ),
        (
            json!({ "write": "&8000", "to": "&8001", "when": when("00 02") }),
            [write(0x8001, 0x02), write(0x8000, 0x00)].concat(),
        ),
        (
            json!({ "write": "&8000", "to": "&8001", "when": when("3B 02") }),
            [write(0x8000, 0x3B), write(0x8001, 0x02)].concat(),
        ),
    ] {
        let (_, ran) = run_afresh(
            &mut session,
            "spectrum48",
            json!({ "ticks": 100_000, "gather": [condition] }),
        );
        assert_eq!(ran["stopped"], "halted", "{ran}");
        assert_eq!(seen(&ran["gathered"]), gathered);
    }

    let roms = Roms::programmed("cpc6128.rom", &COUNTING);
    let mut session = Session::start(&roms);
    let (handle, ran) = run_afresh(
        &mut session,
        "cpc6128",
        until(reading_when(json!("&0000"), "F3")),
    );
    assert_eq!(ran["stopped"], "matched", "{ran}");
    assert_eq!(session.peek(&handle, json!("&8000"), 2), "0100");
    let (_, ran) = run_afresh(
        &mut session,
        "cpc6128",
        until(reading_when(json!("&0000"), "00")),
    );
    assert_eq!(ran["stopped"], "halted", "{ran}");
}

#[test]
fn what_when_takes_is_said_when_it_is_given_otherwise() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let guard_forms = "when is {\"address\": address, \"bytes\": bytes}: the bytes memory must \
                       hold from that address or location, as pairs of hexadecimal digits with \
                       ?? for any byte, such as \"3B 02\", 1 to 8 bytes, none past &FFFF or past \
                       the location's memory";
    for (when, problem) in [
        (json!("&8000"), "\"&8000\" is not an object"),
        (
            json!({ "bytes": "00" }),
            "{\"bytes\":\"00\"} has no address",
        ),
        (
            json!({ "address": "&8000" }),
            "{\"address\":\"&8000\"} has no bytes",
        ),
        (
            json!({ "address": "&8000", "bytes": "00", "mask": "FF" }),
            "{\"address\":\"&8000\",\"bytes\":\"00\",\"mask\":\"FF\"} has mask; when takes only \
             address and bytes",
        ),
        (
            json!({ "address": "&8000", "bytes": 0 }),
            "bytes is 0, which is not a string",
        ),
        (
            json!({ "address": "&8000", "bytes": "" }),
            "bytes holds 0 bytes; give 1 to 8",
        ),
        (
            json!({ "address": "&8000", "bytes": "00 01 02 03 04 05 06 07 08" }),
            "bytes holds 9 bytes; give 1 to 8",
        ),
        (
            json!({ "address": "&8000", "bytes": "3B0" }),
            "3B0 is not bytes; write bytes as pairs of hexadecimal digits, with ?? for any byte, \
             such as CD ?? 14",
        ),
        (
            json!({ "address": 65536, "bytes": "00" }),
            "address 65536 is past &FFFF; an address is a number from 0 to 65535, or hexadecimal \
             from &0000 to &FFFF, written with &, #, $ or 0x before it; or a location is a \
             memory's name and an offset in it, in hexadecimal after &, #, $ or 0x, such as \
             \"ram &1C000\"",
        ),
        (
            json!({ "address": "&FFFF", "bytes": "00 00" }),
            "2 bytes from &FFFF run past &FFFF, the end of the processor's memory; give at most 1 \
             from there",
        ),
        (
            json!({ "address": "rom &3FFF", "bytes": "00 00" }),
            "2 bytes from rom &3FFF run past rom &3FFF, the end of rom; give at most 1 from there",
        ),
        (
            json!({ "address": "rom 1 &0000", "bytes": "00" }),
            "address \"rom 1 &0000\" names no memory a spectrum48 has; its memories are \
             \"ram\", \"rom\"",
        ),
    ] {
        assert_eq!(
            session.refusal(
                "run",
                json!({ "handle": handle, "frames": 1, "until": [{ "execute": 1, "when": when }] }),
            ),
            format!("until[0]: when: {problem}; {guard_forms}; {CONDITION_FORMS}")
        );
    }
}

// The Gate Array's "registers are selected with bit7 to 5 of the 8bit
// command-code", and "On a real Gate Array (CPC 464,664 and 6128), bit5 of
// the command have absolutly no effect", so its top two bits name the command:
// 00 "Select a color register", 01 "Change the value of the currently
// selected color register", 10 "Control Interrupt counter, ROM mapping and
// video mode", and 11 the PAL's "Memory mapping" ("The Gate Array", Grim,
// https://web.archive.org/web/20260710174425/https://www.grimware.org/doku.php/documentations/devices/gatearray).
// A write to &0010 under the lower ROM reaches the RAM beneath it, which the
// emulator powers on holding 0, so 0 written there changes nothing and 7
// does.
const TELLING_THE_GATE_ARRAY: [u8; 32] = [
    DI, LD_BC, 0x00, 0x7F, OUT_C_C[0], OUT_C_C[1], LD_BC, 0x54, 0x7F, OUT_C_C[0], OUT_C_C[1],
    LD_BC, 0x89, 0x7F, OUT_C_C[0], OUT_C_C[1], LD_BC, 0xC0, 0x7F, OUT_C_C[0], OUT_C_C[1], LD_A, 0,
    LD_TO_A, 0x10, 0x00, LD_A, 7, LD_TO_A, 0x10, 0x00, HALT,
];

#[test]
fn a_value_tells_the_gate_arrays_functions_apart_and_changes_reads_beneath_a_rom() {
    let roms = Roms::programmed("cpc6128.rom", &TELLING_THE_GATE_ARRAY);
    let mut session = Session::start(&roms);
    let mut gathered = |condition: Value| {
        let handle = session.open("cpc6128");
        let ran = session.run(&handle, json!({ "frames": 1, "gather": [condition] }));
        assert_eq!(ran["stopped"], "halted", "{ran}");
        seen(&ran["gathered"])
    };
    let gate_array = |first: &str, last: &str| {
        let mut condition = json!({ "out": "&7F00", "mask": "&C000" });
        condition["value"] = json!(first);
        condition["value_to"] = json!(last);
        condition
    };
    let out = |value, pc| ("out", 0x7F00 | value, Some(value), Some(pc));
    assert_eq!(gathered(gate_array("&00", "&3F")), [out(0x00, 0x0004)]);
    assert_eq!(gathered(gate_array("&40", "&7F")), [out(0x54, 0x0009)]);
    assert_eq!(gathered(gate_array("&80", "&BF")), [out(0x89, 0x000E)]);
    assert_eq!(gathered(gate_array("&C0", "&FF")), [out(0xC0, 0x0013)]);
    let write = |value, pc| ("write", 0x0010, Some(value), Some(pc));
    assert_eq!(
        gathered(json!({ "write": "&0010" })),
        [write(0, 0x0017), write(7, 0x001C)]
    );
    assert_eq!(
        gathered(json!({ "write": "&0010", "changes": true })),
        [write(7, 0x001C)]
    );
}

// "The period of the noise generator is set by bits 0..4 of the noise period
// register", R6 (SOFT 968, Appendix IX), and those five bits are all the
// emulator keeps of it (its ay38910.c at 2898ddd), so &FF written after &1F
// leaves it holding what it held. The routine at &0100 is cpctech's
// .write_to_psg, as above.
const WRITING_R6_TWICE: [u8; 24] = [
    DI, LD_SP, 0x00, 0xC0, LD_BC, 0x82, 0xF7, OUT_C_C[0], OUT_C_C[1], LD_C, 6, LD_A, 0x1F, CALL,
    0x00, 0x01, LD_C, 6, LD_A, 0xFF, CALL, 0x00, 0x01, HALT,
];

#[test]
fn a_psg_write_changes_by_the_bits_its_register_keeps() {
    let roms = Roms::programmed("cpc6128.rom", &WRITING_R6_TWICE);
    roms.write_at("cpc6128.rom", 0x100, &WRITE_TO_PSG);
    let mut session = Session::start(&roms);
    let mut gathered = |condition: Value| {
        let handle = session.open("cpc6128");
        let ran = session.run(&handle, json!({ "frames": 1, "gather": [condition] }));
        assert_eq!(ran["stopped"], "halted", "{ran}");
        psg_writes(&ran["gathered"])
    };
    assert_eq!(
        gathered(json!({ "psg": 0, "to": 15 })),
        [(6, 0x1F, 0x0115), (6, 0xFF, 0x0115)]
    );
    assert_eq!(
        gathered(json!({ "psg": 0, "to": 15, "changes": true })),
        [(6, 0x1F, 0x0115)]
    );
    assert_eq!(
        gathered(json!({ "psg": 6, "value": "&FF" })),
        [(6, 0xFF, 0x0115)]
    );
}

// A +2's PSG is the same chip, and "on a write, 0xFFFD selects a register and
// 0xBFFD writes it" (the emulator's spectrum.h, at e2c7278): R6 written &1F
// and then &FF, of which the chip keeps the same five bits (its ay38910.c),
// so the second write changes nothing. The select writes no register.
#[test]
fn a_plus2s_psg_write_is_matched_as_a_cpcs_is() {
    let program = [
        DI, LD_BC, 0xFD, 0xFF, LD_A, 6, OUT_C_A[0], OUT_C_A[1], LD_B, 0xBF, LD_A, 0x1F, OUT_C_A[0],
        OUT_C_A[1], LD_A, 0xFF, OUT_C_A[0], OUT_C_A[1], HALT,
    ];
    let roms = Roms::programmed("spectrumplus2-0.rom", &program);
    let mut session = Session::start(&roms);
    let mut gathered = |condition: Value| {
        let handle = session.open("spectrumplus2");
        let ran = session.run(&handle, json!({ "frames": 1, "gather": [condition] }));
        assert_eq!(ran["stopped"], "halted", "{ran}");
        psg_writes(&ran["gathered"])
    };
    assert_eq!(
        gathered(json!({ "psg": 0, "to": 15 })),
        [(6, 0x1F, 0x000C), (6, 0xFF, 0x0010)]
    );
    assert_eq!(
        gathered(json!({ "psg": 0, "to": 15, "changes": true })),
        [(6, 0x1F, 0x000C)]
    );
}

// The same envelope shape written to R13 twice. The second write changes
// nothing, so changes leaves it out, though on the chip it restarts the
// envelope: MAME's ay8910.cpp (b2a182f) sets the shape anew at every write to
// R13, and floooh's chips ay38910.h (9e88298) calls
// _ay38910_restart_env_shape at every write to it.
const WRITING_R13_TWICE: [u8; 24] = [
    DI, LD_SP, 0x00, 0xC0, LD_BC, 0x82, 0xF7, OUT_C_C[0], OUT_C_C[1], LD_C, 13, LD_A, 0x0E, CALL,
    0x00, 0x01, LD_C, 13, LD_A, 0x0E, CALL, 0x00, 0x01, HALT,
];

#[test]
fn an_envelope_shape_written_again_is_no_change() {
    let roms = Roms::programmed("cpc6128.rom", &WRITING_R13_TWICE);
    roms.write_at("cpc6128.rom", 0x100, &WRITE_TO_PSG);
    let mut session = Session::start(&roms);
    let mut gathered = |condition: Value| {
        let handle = session.open("cpc6128");
        let ran = session.run(&handle, json!({ "frames": 1, "gather": [condition] }));
        assert_eq!(ran["stopped"], "halted", "{ran}");
        psg_writes(&ran["gathered"])
    };
    assert_eq!(
        gathered(json!({ "psg": 13 })),
        [(13, 0x0E, 0x0115), (13, 0x0E, 0x0115)]
    );
    assert_eq!(
        gathered(json!({ "psg": 13, "changes": true })),
        [(13, 0x0E, 0x0115)]
    );
}

// Interrupt mode 1 pushes the program counter and runs from &0038 (UM0080),
// where the handler writes a byte with LD (HL),n, takes interrupts again and
// returns.
fn answering_interrupts() -> Vec<u8> {
    let mut program = vec![
        LD_SP, 0x00, 0x80, LD_HL, 0x00, 0x90, IM_1[0], IM_1[1], EI, HALT, JR,
    ];
    program.push(0xFD);
    program.resize(0x38, NOP);
    program.extend([LD_AT_HL, 0x55, EI, RET]);
    program
}

#[test]
fn what_the_response_to_an_interrupt_writes_names_no_instruction() {
    let roms = Roms::programmed("spectrum48.rom", &answering_interrupts());
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let gathering = json!([{ "write": "&7FFE", "to": "&7FFF" }, { "write": "&9000" }]);
    let ran = session.run(&handle, json!({ "frames": 2, "gather": gathering }));
    let writes = seen(&ran["gathered"]);
    assert!(writes.len() >= 3 && writes.len().is_multiple_of(3), "{ran}");
    for answered in writes.chunks(3) {
        assert_eq!(
            answered,
            [
                ("write", 0x7FFF, Some(0x00), None),
                ("write", 0x7FFE, Some(0x0A), None),
                ("write", 0x9000, Some(0x55), Some(0x0038)),
            ],
            "{ran}"
        );
    }
}

// The same program and its handler, counted by address and by pc on twins:
// the two pushes of the response are counted by their addresses, and name no
// instruction, and by pc they are not counted at all, since no instruction
// made them; the handler's write is counted alike either way.
#[test]
fn a_count_by_pc_leaves_out_what_the_response_to_an_interrupt_writes() {
    let roms = Roms::programmed("spectrum48.rom", &answering_interrupts());
    let mut session = Session::start(&roms);
    let mut counted = |count_by: &str| {
        let handle = session.open("spectrum48");
        let ran = session.run(
            &handle,
            json!({
                "frames": 3,
                "count": [{ "write": "&7FFE", "to": "&7FFF" }, { "write": "&9000" }],
                "count_by": count_by,
            }),
        );
        ran["counted"].clone()
    };
    let by_address = counted("address");
    let by_pc = counted("pc");
    let handled = &by_address[2];
    assert_eq!(
        seen(&by_address),
        [
            ("write", 0x7FFE, None, None),
            ("write", 0x7FFF, None, None),
            ("write", 0x9000, None, Some(0x0038)),
        ],
        "{by_address}"
    );
    assert!(handled["count"].as_u64().unwrap() >= 2, "{by_address}");
    for pushed in [&by_address[0], &by_address[1]] {
        assert_eq!(pushed["count"], handled["count"], "{by_address}");
    }
    assert_eq!(by_pc, json!([handled]));
}

// An NMI written in with set is taken at the end of the instruction under
// way, whether INC A or HALT, and answered from &0066, where RETN returns
// (UM0080, Nonmaskable Interrupt Response). When an NMI "is accepted, the
// CPU ignores the next instruction that it fetches and instead performs a
// restart at address 0066h" (UM0080, CPU Response), so that fetch is no
// byte of the instruction before it, and the pushes are the response's:
// they name no instruction, and a count by pc leaves them out. A run that
// begins at the acknowledge, as set leaves the processor by writing
// cpu.accepting 1, which the emulator's z80.c gives an NMI, is answered
// alike.
#[test]
fn the_response_to_an_nmi_names_no_instruction_and_fetches_none() {
    let program = [INC_A, LD_B, 0x55, JR, 0xFE, HALT];
    let stack = json!([{ "write": "&7FFE", "to": "&7FFF" }]);
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = Roms::programmed(file, &program);
        roms.write_at(file, 0x66, &RETN);
        let mut session = Session::start(&roms);
        for (taken, value, instruction, bytes) in [
            ("cpu.nmi_pending", json!(true), 0, "3C"),
            ("cpu.nmi_pending", json!(true), 5, "76"),
            ("cpu.accepting", json!(1), 0, "3C"),
        ] {
            let handle = session.open(machine);
            session.set(
                &handle,
                json!({ "cpu.pc": instruction, "cpu.sp": "&8000", taken: value }),
            );
            let ran = session.run(
                &handle,
                json!({
                    "ticks": 100,
                    "count": [{ "execute": 0, "to": "&FFFF" }, { "write": "&7FFE", "to": "&7FFF" }],
                    "count_by": "pc",
                    "gather": stack,
                }),
            );
            let pushed: Vec<_> = seen(&ran["gathered"])
                .into_iter()
                .map(|(kind, address, _, pc)| (kind, address, pc))
                .collect();
            assert_eq!(
                pushed,
                [("write", 0x7FFF, None), ("write", 0x7FFE, None)],
                "{machine}: {ran}"
            );
            let counted = told(&ran["counted"]);
            assert!(
                counted.iter().all(|told| KINDS[told.kind] == "execute"),
                "{machine}: {ran}"
            );
            let first = ran["counted"]
                .as_array()
                .unwrap()
                .iter()
                .find(|counted| counted["execute"] == ampersand(instruction))
                .expect("the instruction counted");
            assert_eq!(first["bytes"], bytes, "{machine}: {ran}");
            let handler = ran["counted"]
                .as_array()
                .unwrap()
                .iter()
                .find(|counted| counted["execute"] == ampersand(0x66))
                .expect("the handler counted");
            assert_eq!(handler["bytes"], "ED45", "{machine}: {ran}");
        }
    }
}

// A processor halted on HALT idles on NOPs until an interrupt wakes it
// (UM0080), and none of them is an instruction the program begins.
#[test]
fn a_halted_processor_begins_no_instruction_while_it_idles() {
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = Roms::programmed(file, &[DI, HALT]);
        let mut session = Session::start(&roms);
        let handle = session.open(machine);
        let gathering = json!([{ "execute": 0, "to": "&FFFF" }]);
        let ran = session.run(&handle, json!({ "ticks": 1000, "gather": gathering }));
        assert_eq!(
            (&ran["stopped"], seen(&ran["gathered"])),
            (
                &json!("halted"),
                vec![("execute", 0, None, None), ("execute", 1, None, None)]
            ),
            "{machine}: {ran}"
        );
        let idled = session.run(&handle, json!({ "ticks": 1000, "gather": gathering }));
        assert_eq!(
            (&idled["stopped"], &idled["gathered"]),
            (&json!("ticks"), &json!([])),
            "{machine}: {idled}"
        );
        let until = json!([{ "execute": 0, "to": "&FFFF" }]);
        let idled = session.run(&handle, json!({ "ticks": 1000, "until": until }));
        assert_eq!(idled["stopped"], "ticks", "{machine}: {idled}");
    }
}

// HALT with interrupts disabled waits for good on either machine: IFF1 shuts
// out INT, and neither raises NMI. A run stops at the end of it and says so,
// and one that begins there runs as asked; with interrupts enabled, an
// interrupt wakes the processor, and a run goes on. DI 4 T-states, LD A,n 7
// and HALT 4 (UM0080), from a Spectrum's ROM, where nothing is contended.
#[test]
fn a_run_stops_where_its_processor_halts_for_good() {
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = Roms::programmed(file, &[DI, LD_A, 0x05, HALT]);
        let mut session = Session::start(&roms);
        let handle = session.open(machine);
        let halted = session.run(&handle, json!({ "frames": 5 }));
        assert_eq!(
            (&halted["stopped"], &halted["frames"], &halted["settled"]),
            (&json!("halted"), &json!(0), &json!(true)),
            "{machine}: {halted}"
        );
        if machine == "spectrum48" {
            assert_eq!(halted["ticks"], 4 + 7 + 4, "{halted}");
        }
        assert_eq!(session.inspect(&handle, "cpu.halted"), true, "{machine}");
        let ran = session.run(&handle, json!({ "ticks": 1000 }));
        assert_eq!(
            (&ran["stopped"], &ran["pc"]),
            (&json!("ticks"), &halted["pc"]),
            "{machine}: {ran}"
        );
        // A halted processor idles on fetches of 4 T-states (UM0080, HALT
        // Exit), a microsecond each on a CPC too.
        assert_eq!(ran["ticks"], 1000, "{machine}: {ran}");
    }
    // IFF1 gates INT and IFF2 only keeps a copy of it, which accepting an NMI
    // leaves as it clears IFF1 (UM0080, Interrupt Enable/Disable), so IFF2
    // set beside IFF1 clear, as an NMI taken with interrupts enabled leaves
    // them, wakes nothing.
    let roms = Roms::programmed("spectrum48.rom", &[HALT]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.set(&handle, json!({ "cpu.iff2": true }));
    let halted = session.run(&handle, json!({ "frames": 2 }));
    assert_eq!(halted["stopped"], "halted", "{halted}");
    // An NMI written in with set wakes a processor halted for good: it
    // answers from &0066 (UM0080, Nonmaskable Interrupt Response), where RETN
    // returns to the address pushed, past the HALT, since the emulator's
    // z80.c holds the program counter after the HALT's fetch, and the next
    // HALT with interrupts disabled stops the run as it stops any.
    let roms = Roms::programmed("spectrum48.rom", &[DI, HALT, NOP, DI, HALT]);
    roms.write_at("spectrum48.rom", 0x66, &RETN);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let first = session.run(&handle, json!({ "ticks": 1000 }));
    session.set(&handle, json!({ "cpu.nmi_pending": true }));
    let second = session.run(&handle, json!({ "ticks": 1000 }));
    assert_eq!(
        (&first["stopped"], &second["stopped"]),
        (&json!("halted"), &json!("halted")),
        "{first} {second}"
    );
    assert!(after_ampersand(&second["pc"], 4) > after_ampersand(&first["pc"], 4));
    // With IFF1 set, each frame's interrupt wakes the processor, and its
    // handler returns to a JR back to the HALT, which halts it again.
    let roms = Roms::programmed("spectrum48.rom", &[IM_1[0], IM_1[1], EI, HALT, JR, 0xFD]);
    roms.write_at("spectrum48.rom", 0x38, &[EI, RET]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let ran = session.run(&handle, json!({ "frames": 3 }));
    assert_eq!(ran["stopped"], "frames", "{ran}");
}

// The 128th execute gathered is a HALT that leaves interrupts disabled, so
// the gathering fills and the processor halts for good at the same
// instruction's end; the answer gives the halt, since gathering on from there
// would gather nothing.
#[test]
fn a_halt_for_good_is_answered_before_a_gathering_it_fills() {
    let mut program = vec![DI];
    program.extend([NOP; 126]);
    program.push(HALT);
    let roms = Roms::programmed("spectrum48.rom", &program);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let gathering = json!([{ "execute": 0, "to": "&FFFF" }]);
    let ran = session.run(&handle, json!({ "ticks": 10000, "gather": gathering }));
    assert_eq!(ran["stopped"], "halted", "{ran}");
    assert_eq!(ran["gathered"].as_array().unwrap().len(), 128, "{ran}");
}

// LD SP,0 and back to &0000: the machine comes to &0000 with its stack
// pointer at 0 again and again, and only a call returns.
#[test]
fn only_a_call_returns() {
    let roms = Roms::programmed("spectrum48.rom", &[LD_SP, 0x00, 0x00, JR, 0xFB]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let gathering = json!([{ "execute": 0 }]);
    let ran = session.run(&handle, json!({ "ticks": 200, "gather": gathering }));
    assert_eq!(ran["stopped"], "ticks", "{ran}");
}

// A routine at &0100 adds B to A and returns.
fn routine(file: &str, program: &[u8]) -> Roms {
    let roms = Roms::programmed(file, program);
    roms.write_at(file, 0x0100, &[ADD_A_B, RET]);
    roms
}

#[test]
fn a_called_routine_returns_with_its_registers_and_leaves_the_machine_where_it_was() {
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = routine(file, &COUNTING_FROM_9000);
        let mut session = Session::start(&roms);
        let handle = session.open(machine);
        session.step(&handle, 3);
        let before = session.inspect(&handle, "cpu");
        let called = session.answer(
            "call",
            json!({
                "handle": handle,
                "address": "&0100",
                "values": { "cpu.a": 2, "cpu.b": 3, "cpu.sp": 0x8000 },
            }),
        );
        let pc = u16::try_from(before["pc"].as_u64().unwrap()).unwrap();
        assert_eq!(
            (&called["stopped"], &called["pc"]),
            (&json!("returned"), &ampersand(pc)),
            "{machine}: {called}"
        );
        // ADD A,r 4 T-states and RET 10 (UM0080), from a Spectrum's ROM, where
        // nothing is contended.
        if machine == "spectrum48" {
            assert_eq!(called["ticks"], 4 + 10, "{called}");
        }
        assert_eq!(session.inspect(&handle, "cpu.a"), 5, "{machine}");
        assert_eq!(session.inspect(&handle, "cpu.sp"), 0x8000, "{machine}");
        assert_eq!(
            session.peek(&handle, json!("&7FFE"), 2),
            "0500",
            "{machine}"
        );
        // It runs on from where it stood, at INC HL.
        let stepped = session.step(&handle, 1);
        assert_eq!(stepped["pc"], ampersand(6), "{machine}: {stepped}");
    }
}

// A call counts what its routine does, ADD A,B and RET at &0100 and the two
// bytes the RET reads, and not the instruction it returns to, which the
// machine then stands before. Each place is told by its first match: RET
// begins once ADD A,r has taken its 4 T-states (Z80 CPU User Manual,
// UM0080), from a Spectrum's ROM, where nothing is contended, and each read
// at the tick the call's gathering lists it at. Called again, counting by pc
// and gathering the last, the two reads are one place, the RET's.
#[test]
fn a_call_counts_what_its_routine_does() {
    let roms = routine("spectrum48.rom", &COUNTING_FROM_9000);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let start = session.step(&handle, 3)["tick"].as_u64().unwrap();
    let called = session.answer(
        "call",
        json!({
            "handle": handle,
            "address": "&0100",
            "values": { "cpu.sp": 0x8000 },
            "count": [{ "execute": 0, "to": "&FFFF" }, { "read": "&7FFE", "to": "&7FFF" }],
            "gather": [{ "read": "&7FFE", "to": "&7FFF" }],
        }),
    );
    assert_eq!(called["stopped"], "returned", "{called}");
    let read = |index: usize| &called["gathered"][index]["tick"];
    assert_eq!(
        called["counted"],
        json!([
            { "tick": start, "execute": "&0100", "bytes": "80", "count": 1 },
            { "tick": start + 4, "execute": "&0101", "bytes": "C9", "count": 1 },
            { "tick": read(0), "read": "&7FFE", "pc": "&0101", "count": 1 },
            { "tick": read(1), "read": "&7FFF", "pc": "&0101", "count": 1 },
        ]),
        "{called}"
    );
    let start = called["tick"].as_u64().unwrap();
    let again = session.answer(
        "call",
        json!({
            "handle": handle,
            "address": "&0100",
            "values": { "cpu.sp": 0x8000 },
            "count": [{ "execute": 0, "to": "&FFFF" }, { "read": "&7FFE", "to": "&7FFF" }],
            "count_by": "pc",
            "gather": [{ "read": "&7FFE", "to": "&7FFF" }],
            "gather_last": true,
        }),
    );
    assert_eq!(seen(&again["gathered"]).len(), 2, "{again}");
    assert_eq!(
        again["counted"],
        json!([
            { "tick": start, "execute": "&0100", "bytes": "80", "count": 1 },
            { "tick": start + 4, "execute": "&0101", "bytes": "C9", "count": 1 },
            { "tick": again["gathered"][0]["tick"], "read": "&7FFE", "pc": "&0101", "count": 2 },
        ]),
        "{again}"
    );
}

// The call stands the machine at &0200, where a RET lies. The routine calls
// &0200 itself, which returns to it, before it loads A and returns; arriving
// at &0200 the first time, deeper in the stack, is not the call's return.
#[test]
fn a_call_ends_at_its_own_return_and_not_at_another_arrival_there() {
    let roms = Roms::programmed("spectrum48.rom", &[DI, HALT]);
    roms.write_at(
        "spectrum48.rom",
        0x0100,
        &[0xCD, 0x00, 0x02, LD_A, 0x42, RET],
    );
    roms.write_at("spectrum48.rom", 0x0200, &[RET]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let called = session.answer(
        "call",
        json!({ "handle": handle, "address": 256, "values": { "cpu.pc": 512 } }),
    );
    assert_eq!(
        (&called["stopped"], &called["pc"]),
        (&json!("returned"), &ampersand(0x0200)),
        "{called}"
    );
    assert_eq!(session.inspect(&handle, "cpu.a"), 0x42);
}

#[test]
fn a_processor_halted_when_called_is_halted_again_once_the_routine_returns() {
    let roms = routine("spectrum48.rom", &[DI, HALT]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "ticks": 100 }));
    assert_eq!(session.inspect(&handle, "cpu.halted"), true);
    let pc = session.inspect(&handle, "cpu.pc");
    let called = session.answer(
        "call",
        json!({ "handle": handle, "address": 256, "values": { "cpu.a": 1, "cpu.b": 1 } }),
    );
    assert_eq!(called["stopped"], "returned", "{called}");
    assert_eq!(session.inspect(&handle, "cpu.a"), 2);
    assert_eq!(session.inspect(&handle, "cpu.halted"), true);
    assert_eq!(session.inspect(&handle, "cpu.pc"), pc);
}

// A routine that waits on HALT for the next frame, called where IFF1 is
// clear, as from inside an interrupt's handler, waits for good, and the call
// stops there rather than at its frames, with the return address still on
// the stack. LD A,n 7 T-states and HALT 4 (UM0080).
#[test]
fn a_call_stops_where_its_routine_halts_for_good() {
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = Roms::programmed(file, &[DI, HALT]);
        roms.write_at(file, 0x0100, &[LD_A, 0x05, HALT, RET]);
        let mut session = Session::start(&roms);
        let handle = session.open(machine);
        let called = session.answer(
            "call",
            json!({ "handle": handle, "address": "&0100", "values": { "cpu.sp": "&8000" } }),
        );
        assert_eq!(
            (&called["stopped"], &called["frames"]),
            (&json!("halted"), &json!(0)),
            "{machine}: {called}"
        );
        if machine == "spectrum48" {
            assert_eq!(called["ticks"], 7 + 4, "{called}");
        }
        assert_eq!(session.inspect(&handle, "cpu.a"), 5, "{machine}");
        assert_eq!(session.inspect(&handle, "cpu.halted"), true, "{machine}");
        assert_eq!(session.inspect(&handle, "cpu.sp"), 0x7FFE, "{machine}");
    }
}

#[test]
fn a_call_that_cannot_return_is_refused_and_changes_nothing() {
    // A CPC stands up with its upper ROM enabled and its stack pointer at
    // &FFFF, under it.
    let roms = routine("cpc6128.rom", &[DI, HALT]);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    assert_eq!(
        session.inspect(&handle, "gate_array.upper_rom_enabled"),
        true
    );
    assert_eq!(session.inspect(&handle, "cpu.sp"), 0xFFFF);
    let before = session.inspect(&handle, "cpu");
    let refusal = session.refusal(
        "call",
        json!({ "handle": handle, "address": "&0100", "values": { "cpu.a": 9 } }),
    );
    assert_eq!(
        refusal,
        "cannot call &0100: the return address would be pushed under an enabled ROM, where the \
         routine's return could not read it back; give cpu.sp in values so that the 2 bytes below \
         it are RAM that no enabled ROM covers"
    );
    assert_eq!(session.inspect(&handle, "cpu"), before);
    let roms = routine("spectrum48.rom", &[DI, LD_SP, 0x00, 0x40, HALT]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.step(&handle, 2);
    let refusal = session.refusal("call", json!({ "handle": handle, "address": 256 }));
    assert_eq!(
        refusal,
        "cannot call &0100: the return address would be pushed into the ROM or past the RAM, where \
         it is lost; give cpu.sp in values so that the 2 bytes below it are RAM"
    );
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = Roms::programmed(file, &[PREFIX_DD; 0x4000]);
        let mut session = Session::start(&roms);
        let handle = session.open(machine);
        session.step(&handle, 1);
        let refusal = session.refusal(
            "call",
            json!({ "handle": handle, "address": 256, "values": { "cpu.sp": 0x8000 } }),
        );
        assert_eq!(
            refusal,
            "cannot call &0100: the processor is inside a chain of prefixes, and a routine can be \
             called only between instructions; step or run to the end of the chain first",
            "{machine}"
        );
    }
}

// A routine runs from what the processor reads at its address: with a
// CPC's ROMs enabled, as it stands up, LD A,&11 in the lower ROM at &0100
// and LD A,&33 in the upper ROM at &C100, BASIC's socket 0 being the second
// half of a 464's file; with them paged off, LD A,&22 and LD A,&44 in the
// RAM beneath them.
#[test]
fn a_call_runs_what_the_processor_reads_at_its_address() {
    let roms = Roms::all();
    roms.write_at("cpc464.rom", 0x0100, &[LD_A, 0x11, RET]);
    roms.write_at("cpc464.rom", 0x4100, &[LD_A, 0x33, RET]);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    session.poke(&handle, json!("&0100"), "3E22C9");
    session.poke(&handle, json!("&C100"), "3E44C9");
    let called = |session: &mut Session, address: &str| {
        let arguments = json!({
            "handle": handle,
            "address": address,
            "values": { "cpu.sp": 0x8000 },
        });
        let called = session.answer("call", arguments);
        assert_eq!(called["stopped"], "returned", "{called}");
        session.inspect(&handle, "cpu.a")
    };
    assert_eq!(called(&mut session, "&0100"), 0x11);
    assert_eq!(called(&mut session, "&C100"), 0x33);
    session.set(
        &handle,
        json!({ "gate_array.lower_rom_enabled": false, "gate_array.upper_rom_enabled": false }),
    );
    assert_eq!(called(&mut session, "&0100"), 0x22);
    assert_eq!(called(&mut session, "&C100"), 0x44);
}

// SYM SHIFT, written into the keyboard by set, is held through a call: the
// routine at &0100 reads it as bit 1 of &7FFE's half-row, clear while it is
// down (16K/48K reference, as over READING_TWO_HALF_ROWS), and it is still
// held once the call is done.
#[test]
fn keys_written_into_the_keyboard_are_held_through_a_call() {
    let roms = Roms::all();
    roms.write_at(
        "spectrum48.rom",
        0x0100,
        &[LD_BC, 0xFE, 0x7F, IN_A_C[0], IN_A_C[1], RET],
    );
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.set(&handle, json!({ "keyboard.lines[7]": 0xFD }));
    let called = session.answer(
        "call",
        json!({ "handle": handle, "address": "&0100", "values": { "cpu.sp": 0x8000 } }),
    );
    assert_eq!(called["stopped"], "returned", "{called}");
    assert_eq!(
        session.inspect(&handle, "cpu.a").as_u64().unwrap() & 0x1F,
        0x1D
    );
    assert_eq!(session.inspect(&handle, "keyboard.lines[7]"), 0xFD);
}

// A loop that stands at &0006 with interrupts on in mode 1, whose handler at
// &0038 writes &55 to &9000 and keeps A; and a routine at &0100 that counts
// BC down from &2000, three frames' worth, then writes A to &9001.
fn waiting(file: &str) -> Roms {
    let mut program = vec![LD_SP, 0x00, 0x80, IM_1[0], IM_1[1], EI, JR, 0xFE];
    program.resize(0x38, NOP);
    program.extend([PUSH_AF, LD_A, 0x55, LD_TO_A, 0x00, 0x90, POP_AF, EI, RET]);
    let roms = Roms::programmed(file, &program);
    let routine = [
        LD_BC, 0x00, 0x20, DEC_BC, LD_A_B, OR_C, JR_NZ, 0xFB, LD_TO_A, 0x01, 0x90, RET,
    ];
    roms.write_at(file, 0x0100, &routine);
    roms
}

#[test]
fn a_call_runs_the_interrupts_handlers_within_it_and_gathers_what_they_do() {
    let roms = waiting("spectrum48.rom");
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.step(&handle, 3);
    let gathering = json!([{ "write": "&9000", "to": "&9001" }]);
    let called = session.answer(
        "call",
        json!({ "handle": handle, "address": 256, "frames": 10, "gather": gathering }),
    );
    assert_eq!(
        (&called["stopped"], &called["pc"]),
        (&json!("returned"), &ampersand(6)),
        "{called}"
    );
    let writes = seen(&called["gathered"]);
    let (last, handled) = writes.split_last().expect("writes");
    assert_eq!(*last, ("write", 0x9001, Some(0), Some(0x0108)), "{called}");
    assert!(handled.len() >= 2, "{called}");
    for write in handled {
        assert_eq!(
            *write,
            ("write", 0x9000, Some(0x55), Some(0x003B)),
            "{called}"
        );
    }
}

// A routine the call stopped waiting for runs on with the next run, which
// stops at its return when until asks for the address it was called from.
#[test]
fn a_routine_that_has_not_returned_runs_on_with_the_next_run() {
    let roms = waiting("spectrum48.rom");
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.step(&handle, 3);
    let called = session.answer(
        "call",
        json!({ "handle": handle, "address": 256, "frames": 1 }),
    );
    assert_eq!(called["stopped"], "frames", "{called}");
    let pc = after_ampersand(&called["pc"], 4);
    assert!(
        (0x0100..0x010C).contains(&pc) || (0x0038..0x0041).contains(&pc),
        "{called}"
    );
    let until = json!([{ "execute": 6 }]);
    let ran = session.run(&handle, json!({ "frames": 10, "until": until }));
    assert_eq!(
        (&ran["stopped"], &ran["pc"]),
        (&json!("matched"), &ampersand(6)),
        "{ran}"
    );
    assert_eq!(session.inspect(&handle, "cpu.sp"), 0x8000);
    assert_eq!(session.peek(&handle, json!("&9001"), 1), "00");
}

// Every argument but the handle and what to call is the agent's to leave out.
#[test]
fn run_and_call_ask_for_nothing_they_can_go_without() {
    let roms = Roms::all();
    let tools = tools(&mut Session::start(&roms));
    assert_eq!(input_schema(&tools, "run")["required"], json!(["handle"]));
    assert_eq!(
        input_schema(&tools, "call")["required"],
        json!(["handle", "address"])
    );
    // An argument left out has no value at all, not a null one.
    for tool in TOOLS {
        let schema = input_schema(&tools, tool);
        for (name, property) in schema["properties"].as_object().into_iter().flatten() {
            assert!(
                property.get("default").is_none(),
                "{tool}.{name}: {property}"
            );
            assert!(
                fits(&Value::Null, property, &schema, name).is_err(),
                "{tool}.{name}: {property}"
            );
        }
    }
}

// Where each keyword in a schema stands, past the names of properties and
// definitions, which are no keywords.
fn keyword_paths(schema: &Value, at: &str, into: &mut Vec<String>) {
    match schema {
        Value::Object(fields) => {
            for (keyword, value) in fields {
                let at = format!("{at}/{keyword}");
                into.push(at.clone());
                if matches!(keyword.as_str(), "properties" | "$defs") {
                    for (name, part) in value.as_object().into_iter().flatten() {
                        keyword_paths(part, &format!("{at}/{name}"), into);
                    }
                } else {
                    keyword_paths(value, &at, into);
                }
            }
        }
        Value::Array(parts) => {
            for (index, part) in parts.iter().enumerate() {
                keyword_paths(part, &format!("{at}[{index}]"), into);
            }
        }
        _ => {}
    }
}

// Every format JSON Schema defines is of strings, so any other is a custom
// format, and "Save for agreement between parties, schema authors SHALL NOT
// expect a peer implementation to support such custom format attributes"
// (JSON Schema Validation 2020-12, 7.1 and 7.2.3,
// https://json-schema.org/draft/2020-12/json-schema-validation). No schema
// here names a format.
#[test]
fn no_schema_names_a_format() {
    let roms = Roms::all();
    let tools = tools(&mut Session::start(&roms));
    for tool in tools.as_array().unwrap() {
        let mut found = Vec::new();
        keyword_paths(&tool["inputSchema"], "inputSchema", &mut found);
        keyword_paths(&tool["outputSchema"], "outputSchema", &mut found);
        let formats: Vec<&String> = found.iter().filter(|at| at.ends_with("/format")).collect();
        assert!(formats.is_empty(), "{}: {formats:?}", tool["name"]);
    }
}

// An argument of the wrong kind is named, with the kind serde takes for it,
// and one missing is named as serde names it, with no path before it, and
// with every argument the tool requires where it requires more than one.
#[test]
fn an_argument_of_the_wrong_kind_is_named() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    assert_eq!(
        session.refusal("run", json!({ "frames": 1 })),
        "failed to deserialize parameters: missing field `handle`"
    );
    assert_eq!(
        session.refusal(
            "state_save",
            json!({ "handle": handle, "state": "state-1" })
        ),
        "failed to deserialize parameters: missing field `path`; give `handle`, `state` and `path`"
    );
    assert_eq!(
        session.refusal(
            "run",
            json!({
                "handle": handle,
                "frames": 1,
                "gather": [{ "execute": 0 }],
                "gather_last": [{ "execute": 0 }],
            })
        ),
        "failed to deserialize parameters: gather_last: invalid type: sequence, expected a boolean"
    );
    assert_eq!(
        session.refusal("screen", json!({ "handle": handle, "palette": [0, "&1A"] })),
        "failed to deserialize parameters: palette[1]: invalid type: string \"&1A\", expected i64"
    );
}

// What a refused condition is told a condition is.
const CONDITION_FORMS: &str = "a condition is one of {\"execute\": address}, {\"read\": address}, \
                               {\"write\": address}, {\"in\": port, \"mask\": bits}, {\"out\": \
                               port, \"mask\": bits}, {\"psg\": register} or {\"crtc\": \
                               register}; execute, read and write take an address or a location, \
                               such as \"ram &1C000\"; port and mask are addresses, mask's set \
                               bits being those the port's device decodes; all but in and out may \
                               add \"to\", the last address, location or register of a range, a \
                               location in the same memory as the first; all but execute and in \
                               may add \"value\", a byte, and with it \"value_to\", the last byte \
                               of a range; write, psg and crtc may add \"changes\": true; any may \
                               add \"when\", bytes memory must hold for a match; in until and \
                               gather, any may add \"capture\"";

// Clients SHOULD follow $ref resolution "when validating tool inputs and
// outputs against `inputSchema` and `outputSchema`" (2026-07-28, tools), so
// the schema admits what the server takes; being the tool's reference, it
// refuses what the server refuses.
#[test]
fn the_schema_of_a_condition_admits_what_the_server_takes() {
    let roms = Roms::all();
    let tools = tools(&mut Session::start(&roms));
    let schema = input_schema(&tools, "run");
    let fitting = |condition: &Value| {
        let arguments = json!({ "handle": "cpc6128-1", "frames": 1, "until": [condition] });
        fits(&arguments, &schema, &schema, "run")
    };
    for condition in [
        json!({ "execute": "&0038" }),
        json!({ "read": 1, "to": 2 }),
        json!({ "write": "&C000", "to": "&FFFF" }),
        json!({ "in": "&F500", "mask": "&0B00" }),
        json!({ "out": "&7F00", "mask": "&C000" }),
        json!({ "psg": 7 }),
        json!({ "psg": 0, "to": 15 }),
        json!({ "execute": "rom 1 &15F2" }),
        json!({ "write": "ram &1C000", "to": "ram &1FFFF" }),
        json!({ "execute": "&0038", "capture": { "values": ["cpu.a"] } }),
        json!({ "write": 1, "capture": { "memory": [{ "address": "&9000", "length": 64 }] } }),
        json!({ "out": "&7F00", "mask": "&C000", "capture": { "values": [], "memory": [{ "address": 0 }] } }),
        json!({ "psg": 7, "capture": { "values": ["cpu.h"], "memory": [] } }),
        json!({ "crtc": 12 }),
        json!({ "crtc": 0, "to": 31, "value": "&19", "changes": true }),
        json!({ "write": "&C7EC", "value": 6, "changes": true }),
        json!({ "read": "upper rom 7 &0006", "value": "&20", "value_to": 255 }),
        json!({ "out": "&7F00", "mask": "&C000", "value": "&80", "value_to": "&BF" }),
        json!({ "psg": 7, "value": 0, "changes": false }),
        json!({ "write": 1, "capture": { "memory": [
            { "address": "cpu.sp", "length": 63 },
            { "address": "cpu.pc" },
        ] } }),
        json!({ "write": "&AE1D", "to": "&AE1E", "when": { "address": "&AE1D", "bytes": "3B 02" } }),
        json!({ "in": "&F500", "mask": "&0B00", "when": { "address": 0, "bytes": "??" } }),
        json!({ "execute": 1, "when": { "address": "ram &1C000", "bytes": "C9" } }),
        json!({ "execute": 1, "capture": { "memory": [{ "address": "ram &1C000", "length": 2 }] } }),
    ] {
        if let Err(problem) = fitting(&condition) {
            panic!("{condition}: {problem}");
        }
    }
    for condition in [
        json!({ "psg": 16 }),
        json!({ "psg": "&07" }),
        json!({ "psg": 1, "mask": 2 }),
        json!({ "crtc": 32 }),
        json!({ "crtc": 1, "mask": 2 }),
        json!({ "execute": 1, "value": 1 }),
        json!({ "in": "&F500", "mask": "&0B00", "value": 1 }),
        json!({ "read": 1, "changes": true }),
        json!({ "out": "&7F00", "mask": "&C000", "changes": true }),
        json!({ "write": 1, "value": 256 }),
        json!({ "write": 1, "value": 1, "changes": "yes" }),
        json!({ "in": "&F500" }),
        json!({ "execute": 1, "memory": "ram" }),
        json!({ "execute": 1, "capture": {} }),
        json!({ "execute": 1, "capture": { "values": [], "memory": [] } }),
        json!({ "execute": 1, "capture": { "registers": ["hl"] } }),
        json!({ "execute": 1, "when": { "address": 1 } }),
        json!({ "execute": 1, "when": { "bytes": "00" } }),
        json!({ "execute": 1, "when": { "address": 1, "bytes": 0 } }),
        json!({ "execute": 1, "when": { "address": 1, "bytes": "00", "mask": "FF" } }),
        json!({ "execute": 1, "capture": { "values": [7] } }),
        json!({ "execute": 1, "capture": { "memory": [{ "address": 0, "length": 65 }] } }),
        json!({ "execute": 1, "capture": { "memory": [{ "length": 1 }] } }),
        json!({ "execute": 1, "capture": { "values": vec!["cpu.a"; 17] } }),
        json!({ "execute": 1, "capture": { "memory": vec![json!({ "address": 0 }); 17] } }),
    ] {
        assert!(fitting(&condition).is_err(), "{condition}");
    }
    let counting = json!({
        "handle": "cpc6128-1",
        "frames": 1,
        "count": [{ "execute": 1, "capture": { "values": ["cpu.a"] } }],
    });
    assert!(fits(&counting, &schema, &schema, "run").is_err());
}

// A read that may start where SP or PC points offers them in its schema, and
// an address that may not, a condition's or find's range among them, offers
// an address or a location; what reads only by location, compare and a
// screen's base, offers a location alone, and call, which jumps where the
// processor would, an address alone.
#[test]
fn each_schema_offers_the_forms_its_argument_takes() {
    let roms = Roms::all();
    let tools = tools(&mut Session::start(&roms));
    let registers = json!({ "enum": ["cpu.sp", "cpu.pc"] });
    let forms = |tool: &str, field: &Value| -> Vec<Value> {
        let schema = input_schema(&tools, tool);
        let name = field["$ref"]
            .as_str()
            .and_then(|reference| reference.strip_prefix("#/$defs/"))
            .expect("a definition named");
        let definition = &schema["$defs"][name];
        definition["anyOf"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| vec![definition.clone()])
    };
    let location = |forms: &[Value]| {
        forms.iter().any(|form| {
            form["pattern"]
                .as_str()
                .is_some_and(|pattern| pattern.contains(" +("))
        })
    };
    let address = |forms: &[Value]| forms.iter().any(|form| form["type"] == "integer");
    let property = |tool: &str, name: &str| input_schema(&tools, tool)["properties"][name].clone();
    let run = input_schema(&tools, "run");
    let condition = |kind: usize, name: &str| {
        run["$defs"]["Condition"]["oneOf"][kind]["properties"][name].clone()
    };
    let span =
        run["$defs"]["Capture"]["properties"]["memory"]["items"]["properties"]["address"].clone();
    let guard = run["$defs"]["Guard"]["properties"]["address"].clone();
    for (tool, field, offered) in [
        ("peek", property("peek", "address"), (true, true, true)),
        (
            "disassemble",
            property("disassemble", "address"),
            (true, true, true),
        ),
        ("run", span, (true, true, true)),
        ("find", property("find", "address"), (true, false, true)),
        ("find", property("find", "to"), (true, false, true)),
        ("poke", property("poke", "address"), (true, false, true)),
        ("run", condition(0, "execute"), (true, false, true)),
        ("run", condition(2, "to"), (true, false, true)),
        ("run", guard, (true, false, true)),
        ("run", condition(3, "in"), (true, false, false)),
        ("call", property("call", "address"), (true, false, false)),
        (
            "compare",
            property("compare", "location"),
            (false, false, true),
        ),
        ("compare", property("compare", "to"), (false, false, true)),
        ("screen", property("screen", "base"), (false, false, true)),
    ] {
        let forms = forms(tool, &field);
        assert_eq!(
            (
                address(&forms),
                forms.contains(&registers),
                location(&forms)
            ),
            offered,
            "{tool} {field}"
        );
    }
}

#[test]
fn what_until_and_gather_take_is_said_when_they_are_given_otherwise() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let refused = |session: &mut Session, condition: Value| {
        session.refusal(
            "run",
            json!({ "handle": handle, "frames": 1, "until": [{ "execute": 1 }, condition] }),
        )
    };
    let forms = CONDITION_FORMS;
    assert_eq!(
        refused(&mut session, json!({ "read": 5, "out": 6 })),
        format!(
            "until[1]: {{\"read\":5,\"out\":6}} has more than one kind, read and out; give one; \
             {forms}"
        )
    );
    assert_eq!(
        refused(&mut session, json!({ "to": 5 })),
        format!("until[1]: {{\"to\":5}} has no kind; {forms}")
    );
    for (kind, memory) in [("write", "ram"), ("execute", "flash")] {
        assert_eq!(
            refused(&mut session, json!({ kind: 5, "memory": memory })),
            format!(
                "until[1]: {{\"{kind}\":5,\"memory\":\"{memory}\"}} has memory; to match the bytes \
                 of one memory, give {kind} and to as locations in it, such as {{\"{kind}\": \"lower \
                 rom &0000\", \"to\": \"lower rom &3FFF\"}}; {forms}"
            )
        );
    }
    assert_eq!(
        refused(
            &mut session,
            json!({ "out": "&FE", "mask": 1, "memory": "ram" })
        ),
        format!(
            "until[1]: {{\"out\":\"&FE\",\"mask\":1,\"memory\":\"ram\"}} has memory, which out \
             conditions do not take; {forms}"
        )
    );
    assert_eq!(
        refused(&mut session, json!({ "out": "&FE", "mask": 70000 })),
        format!(
            "until[1]: mask 70000 is past &FFFF; an address is a number from 0 to 65535, or \
             hexadecimal from &0000 to &FFFF, written with &, #, $ or 0x before it; {forms}"
        )
    );
    assert_eq!(
        session.refusal(
            "run",
            json!({ "handle": handle, "frames": 1, "until": { "execute": "&0038" } })
        ),
        format!(
            "until must be a list of conditions, such as [{{\"execute\": \"&0038\"}}]; {forms}"
        )
    );
    assert_eq!(
        refused(&mut session, json!({ "in": "&FE" })),
        format!("until[1]: {{\"in\":\"&FE\"}} has no mask; {forms}")
    );
    assert_eq!(
        refused(
            &mut session,
            json!({ "in": "&FE", "mask": "&01", "to": "&FF" })
        ),
        format!(
            "until[1]: {{\"in\":\"&FE\",\"mask\":\"&01\",\"to\":\"&FF\"}} has to, which in \
             conditions do not take; {forms}"
        )
    );
    assert_eq!(
        refused(&mut session, json!({ "write": 10, "to": 5 })),
        format!(
            "until[1]: {{\"write\":10,\"to\":5}} runs from &000A down to &0005; a range must run \
             upward; {forms}"
        )
    );
    assert_eq!(
        refused(&mut session, json!({ "execute": 1, "mask": 2 })),
        format!(
            "until[1]: {{\"execute\":1,\"mask\":2}} has mask, which execute conditions do not \
             take; {forms}"
        )
    );
    let registers = "a PSG register is a number from 0 to 15";
    assert_eq!(
        refused(&mut session, json!({ "psg": 16 })),
        format!("until[1]: psg 16 is not a register; {registers}; {forms}")
    );
    assert_eq!(
        refused(&mut session, json!({ "psg": "&07" })),
        format!("until[1]: psg \"&07\" is not a register; {registers}; {forms}")
    );
    assert_eq!(
        refused(&mut session, json!({ "psg": 13, "to": 0 })),
        format!(
            "until[1]: {{\"psg\":13,\"to\":0}} runs from 13 down to 0; a range must run upward; \
             {forms}"
        )
    );
    let no_psg = "a spectrum48 has no PSG for psg to watch; its speaker is bit 4 of its ULA's \
                  port, which {\"out\": \"&FE\", \"mask\": \"&01\"} watches; a cpc464, a cpc664, \
                  a cpc6128 or a spectrumplus2 has a PSG";
    assert_eq!(refused(&mut session, json!({ "psg": 0, "to": 13 })), no_psg);
    assert_eq!(
        session.refusal(
            "call",
            json!({ "handle": handle, "address": 0, "gather": [{ "psg": 7 }] })
        ),
        no_psg
    );
    let crtc_registers = "a 6845 register is a number from 0 to 31, of which the chip has 0 to 17";
    assert_eq!(
        refused(&mut session, json!({ "crtc": 32 })),
        format!("until[1]: crtc 32 is not a register; {crtc_registers}; {forms}")
    );
    let no_6845 = "a spectrum48 has no 6845 for crtc to watch; its border's colour is the lowest 3 \
                   bits of its ULA's port, which {\"out\": \"&FE\", \"mask\": \"&01\"} watches; a \
                   cpc464, a cpc664 or a cpc6128 has a 6845";
    assert_eq!(
        refused(&mut session, json!({ "crtc": 12, "to": 13 })),
        no_6845
    );
    let bytes = "a byte is a number from 0 to 255, or hexadecimal from &00 to &FF, written with \
                 &, #, $ or 0x before it";
    for (condition, problem) in [
        (
            json!({ "execute": 1, "value": 1 }),
            "{\"execute\":1,\"value\":1} has value, which execute conditions do not \
             take"
                .to_owned(),
        ),
        (
            json!({ "in": "&FE", "mask": "&01", "value": 1 }),
            "{\"in\":\"&FE\",\"mask\":\"&01\",\"value\":1} has value, which in conditions do not \
             take"
                .to_owned(),
        ),
        (
            json!({ "read": 1, "changes": true }),
            "{\"read\":1,\"changes\":true} has changes, which read conditions do not \
             take"
                .to_owned(),
        ),
        (
            json!({ "out": "&FE", "mask": "&01", "changes": true }),
            "{\"out\":\"&FE\",\"mask\":\"&01\",\"changes\":true} has changes, which out \
             conditions do not take"
                .to_owned(),
        ),
        (
            json!({ "write": 1, "value_to": 3 }),
            "{\"write\":1,\"value_to\":3} has value_to without value; give value too, or leave \
             value_to out"
                .to_owned(),
        ),
        (
            json!({ "write": 1, "value": 9, "value_to": 3 }),
            "{\"write\":1,\"value\":9,\"value_to\":3} runs from value &09 down to &03; a \
             range must run upward"
                .to_owned(),
        ),
        (
            json!({ "write": 1, "value": 256 }),
            format!("value 256 is past &FF; {bytes}"),
        ),
        (
            json!({ "write": 1, "value": "&100" }),
            format!("value \"&100\" is not a byte; {bytes}"),
        ),
        (
            json!({ "write": 1, "value": "&0FF" }),
            format!("value \"&0FF\" is not a byte; {bytes}"),
        ),
        (
            json!({ "write": 1, "value": 5, "value_to": -1 }),
            format!("value_to -1 is not a byte; {bytes}"),
        ),
        (
            json!({ "psg": 1, "changes": 1 }),
            "changes is 1; give true or false".to_owned(),
        ),
    ] {
        assert_eq!(
            refused(&mut session, condition),
            format!("until[1]: {problem}; {forms}")
        );
    }
    let many = vec![json!({ "execute": 1 }); 17];
    assert_eq!(
        session.refusal(
            "run",
            json!({ "handle": handle, "ticks": 10, "gather": many })
        ),
        "gather has 17 conditions; give at most 16"
    );
    assert_eq!(
        session.refusal(
            "run",
            json!({ "handle": handle, "ticks": 10, "gather_last": true })
        ),
        "gather_last is given without gather; give gather, or leave gather_last out"
    );
    assert_eq!(
        session.refusal(
            "call",
            json!({ "handle": handle, "address": 0, "count_by": "pc" })
        ),
        "count_by is given without count; give count, or leave count_by out"
    );
    assert_eq!(
        session.refusal(
            "call",
            json!({ "handle": handle, "address": 0, "count": [{ "write": 3, "to": 2 }] })
        ),
        format!(
            "count[0]: {{\"write\":3,\"to\":2}} runs from &0003 down to &0002; a range must run \
             upward; {forms}"
        )
    );
    assert_eq!(session.inspect(&handle, "cpu.pc"), 0);
}

// What a machine was asked before machine_close is done, and answered.
#[test]
fn a_machine_put_away_answers_what_it_was_asked_first() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let ran = session.send_call("run", json!({ "handle": handle, "frames": 50 }));
    session.send_call("machine_close", json!({ "handle": handle }));
    let answers = [session.receive(), session.receive()];
    let run = answers
        .iter()
        .find(|answer| answer["id"] == ran)
        .expect("the run is answered");
    assert_eq!(run["result"]["structuredContent"]["frames"], 50, "{run}");
    assert!(session.handles().is_empty());
}

// A picture as a tool answers it, read back out of its PNG by the png crate:
// each pixel's index, and the palette the indices name.
struct Picture {
    width: usize,
    height: usize,
    indices: Vec<u8>,
    palette: Vec<u32>,
}

impl Picture {
    fn at(&self, x: usize, y: usize) -> u8 {
        self.indices[y * self.width + x]
    }
}

// "Unstructured content is returned in the content field of a result, and can
// contain multiple content items of different types", an image among them as
// "type": "image", "data": "base64-encoded-data" and its "mimeType"
// (2026-07-28, server/tools, Tool Result).
fn picture_of(result: &Value) -> Picture {
    let content = result["content"].as_array().expect("content");
    assert_eq!(content.len(), 2, "{result}");
    let image = &content[1];
    assert_eq!(
        (&image["type"], &image["mimeType"]),
        (&json!("image"), &json!("image/png")),
        "{image}"
    );
    let png = STANDARD
        .decode(image["data"].as_str().expect("data"))
        .expect("base64");
    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
        .read_info()
        .expect("a PNG");
    let info = reader.info();
    assert_eq!(
        (info.color_type, info.bit_depth),
        (png::ColorType::Indexed, png::BitDepth::Eight)
    );
    let palette = info
        .palette
        .as_ref()
        .expect("a palette")
        .chunks(3)
        .map(|rgb| u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]))
        .collect();
    let (width, height) = (info.width as usize, info.height as usize);
    let mut indices = vec![0; reader.output_buffer_size().expect("a size")];
    reader.next_frame(&mut indices).expect("the pixels");
    assert_eq!(indices.len(), width * height);
    Picture {
        width,
        height,
        indices,
        palette,
    }
}

impl Session {
    // A picture's answer, its JSON told as text first, and the picture.
    fn pictured(&mut self, tool: &str, arguments: Value) -> (Value, Picture) {
        let result = self.call(tool, arguments);
        let answer = self.conforming(tool, &result);
        let text: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().expect("text"))
                .expect("JSON");
        assert_eq!(text, answer);
        let picture = picture_of(&result);
        assert_eq!(
            (picture.width, picture.height),
            if tool == "monitor" {
                (
                    answer["width"].as_u64().unwrap() as usize,
                    answer["height"].as_u64().unwrap() as usize,
                )
            } else {
                (
                    answer["picture_width"].as_u64().unwrap() as usize,
                    answer["picture_height"].as_u64().unwrap() as usize,
                )
            }
        );
        (answer, picture)
    }

    fn fill(&mut self, handle: &str, address: u16, bytes: &[u8]) {
        for (offset, chunk) in (0..).step_by(4096).zip(bytes.chunks(4096)) {
            let written: String = chunk.iter().map(|byte| format!("{byte:02X}")).collect();
            self.poke(handle, json!(address + offset), &written);
        }
    }
}

// The firmware's 50Hz screen, as its table at &05C5 in the 6128's ROM sets
// the 6845 ("The Amstrad CPC CRTC Compendium" v1.11, ch. 4.1): every register
// it sets to other than zero, save R14's &C0, which belongs to the cursor.
const STANDARD_SCREEN: [(u8, u8); 9] = [
    (0, 63),
    (1, 40),
    (2, 46),
    (3, 0x8E),
    (4, 38),
    (6, 25),
    (7, 30),
    (9, 7),
    (12, 0x30),
];

// Sixteen inks all told apart, and a border unlike any of them.
// Pen 0's is not 20, the black the Gate Array shows where it blanks.
const INKS: [u8; 16] = [4, 21, 28, 24, 29, 12, 5, 13, 22, 6, 23, 30, 0, 31, 14, 20];
const BORDER: u8 = 18;

// A CPC whose 6845 is set to the firmware's screen and whose inks and border
// are set, then halted for good: OUT (C),C to the 6845's select and data
// ports, &BCxx and &BDxx, and to the Gate Array's, &7Fxx, PENR choosing a pen
// and INKR, &40 and a colour code, setting it ("The Gate Array", Grim).
fn cpc_screen_program() -> Vec<u8> {
    let mut program = vec![DI];
    let mut out = |port: u8, value: u8| {
        program.extend([LD_BC, value, port, OUT_C_C[0], OUT_C_C[1]]);
    };
    for (register, value) in STANDARD_SCREEN {
        out(0xBC, register);
        out(0xBD, value);
    }
    for (pen, ink) in (0..).zip(INKS.iter().chain([&BORDER])) {
        out(0x7F, pen);
        out(0x7F, 0x40 | ink);
    }
    program.push(HALT);
    program
}

// Bytes that run through every value in each 256 of them, a step further on
// in each, so that no pen and no pixel goes unused.
fn varied(length: usize) -> Vec<u8> {
    (0..length)
        .map(|index| (index * 37 + index / 256) as u8)
        .collect()
}

#[test]
fn a_picture_comes_with_its_answer_told_as_text_first() {
    let roms = Roms::programmed("spectrum48.rom", &[DI, HALT]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let ran = session.run_past_its_halt(&handle, 2);
    let (shown, _) = session.pictured("monitor", json!({ "handle": handle }));
    assert_eq!(
        (&shown["handle"], &shown["machine"], &shown["tick"]),
        (&json!(handle), &json!("spectrum48"), &ran["tick"])
    );
}

// Each INKR command and the colour a 40010 was measured giving it, as "The
// Gate Array" (Grim) tabulates them, INKR color-codes: the twenty-seven
// colours and the five that ghost them.
const GATE_ARRAY_COLOURS: [(u8, u32); 32] = [
    (0x54, 0x000201),
    (0x44, 0x00026B),
    (0x55, 0x0C02F4),
    (0x5C, 0x6C0201),
    (0x58, 0x690268),
    (0x5D, 0x6C02F2),
    (0x4C, 0xF30506),
    (0x45, 0xF00268),
    (0x4D, 0xF302F4),
    (0x56, 0x027801),
    (0x46, 0x007868),
    (0x57, 0x0C7BF4),
    (0x5E, 0x6E7B01),
    (0x40, 0x6E7D6B),
    (0x5F, 0x6E7BF6),
    (0x4E, 0xF37D0D),
    (0x47, 0xF37D6B),
    (0x4F, 0xFA80F9),
    (0x52, 0x02F001),
    (0x42, 0x00F36B),
    (0x53, 0x0FF3F2),
    (0x5A, 0x71F504),
    (0x59, 0x71F36B),
    (0x5B, 0x71F3F4),
    (0x4A, 0xF3F30D),
    (0x43, 0xF3F36D),
    (0x4B, 0xFFF3F9),
    (0x41, 0x6E7B6D),
    (0x48, 0xF30268),
    (0x49, 0xF3F36B),
    (0x50, 0x000268),
    (0x51, 0x02F36B),
];

// The window is the command line's, cut where its CPC_CROP_* and
// SPECTRUM_*_CROP_* say, and its picture is what the machine put on the cable:
// a CPC's border and its display, whose first byte is shown at sample 272 of
// line 70 (the comment over those constants in the emulator's cli/main.c), and
// a Spectrum's border, set by OUT (&FE) ("16K/48K reference", comp.sys.
// sinclair FAQ, https://worldofspectrum.org/faq/reference/48kreference.htm),
// and its picture, at sample 116 of line 60 on a 48K and sample 130 of line
// 59 on a +2 (the comment over SPECTRUM_*_CROP_* in its cli/main.c),
// coloured by its attributes, which follow the display file's 6144 bytes
// line by line from &5800, each in ATTR's form: 64 if bright, 8 times the
// paper's colour, and the ink's (ZX Spectrum BASIC programming, ch. 16 and
// 24,
// https://worldofspectrum.org/ZXBasicManual/zxmanchap16.html). A run by
// frames leaves the beam at the top of the frame.
#[test]
fn the_monitor_shows_what_the_machine_put_on_the_cable() {
    let roms = Roms::programmed("cpc464.rom", &cpc_screen_program());
    let mut session = Session::start(&roms);
    let cpc = session.open("cpc464");
    session.run_past_its_halt(&cpc, 3);
    let (shown, monitor) = session.pictured("monitor", json!({ "handle": cpc }));
    assert_eq!(
        (
            &shown["width"],
            &shown["height"],
            &shown["beam_y"],
            &shown["whole"]
        ),
        (&json!(768), &json!(544), &json!(0), &json!(true))
    );
    for (inkr, colour) in GATE_ARRAY_COLOURS {
        assert_eq!(
            monitor.palette[usize::from(inkr & 0x1F)],
            colour,
            "&{inkr:02X}"
        );
    }
    let display = (272 - 208, (70 - 34) * 2);
    assert_eq!(monitor.at(0, 0), BORDER);
    assert_eq!(monitor.at(display.0 - 1, display.1), BORDER);
    assert_eq!(monitor.at(display.0, display.1 - 1), BORDER);
    assert_eq!(monitor.at(display.0, display.1), INKS[0]);
    let program = [DI, LD_A, 0x05, OUT_N_A, 0xFE, HALT];
    for (file, name, picture, window) in [
        ("spectrum48.rom", "spectrum48", (116, 60), (72, 24)),
        ("spectrumplus2-0.rom", "spectrumplus2", (130, 59), (82, 23)),
    ] {
        let roms = Roms::programmed(file, &program);
        let mut session = Session::start(&roms);
        let spectrum = session.open(name);
        // The first character's attribute: bright, white paper, black ink.
        session.poke(&spectrum, json!("&5800"), "78");
        session.run_past_its_halt(&spectrum, 2);
        let (shown, monitor) = session.pictured("monitor", json!({ "handle": spectrum }));
        assert_eq!(
            (
                &shown["width"],
                &shown["height"],
                &shown["beam_y"],
                &shown["whole"]
            ),
            (&json!(352), &json!(264), &json!(0), &json!(true)),
            "{name}"
        );
        let picture = (picture.0 - window.0, picture.1 - window.1);
        assert_eq!(monitor.at(0, 0), 5, "{name}");
        assert_eq!(monitor.at(picture.0 - 1, picture.1), 5, "{name}");
        assert_eq!(monitor.at(picture.0, picture.1 - 1), 5, "{name}");
        assert_eq!(monitor.at(picture.0, picture.1), 15, "{name}");
        assert_eq!(monitor.at(picture.0 + 8, picture.1), 0, "{name}");
    }
    let roms = Roms::programmed("spectrum48.rom", &program);
    let mut session = Session::start(&roms);
    let spectrum = session.open("spectrum48");
    session.run_past_its_halt(&spectrum, 2);
    let (_, monitor) = session.pictured("monitor", json!({ "handle": spectrum }));
    // Brightness lifts every gun of white, and the guns stay level.
    let [_, red, green, blue] = monitor.palette[15].to_be_bytes();
    let [_, dim_red, dim_green, dim_blue] = monitor.palette[7].to_be_bytes();
    assert!(red == green && green == blue && dim_red == dim_green && dim_green == dim_blue);
    assert!(red > dim_red, "{red} over {dim_red}");
    // Where the beam stands, as the machine counts it, once it has left the
    // corner a retrace sends it to.
    session.step(&spectrum, 1000);
    let (shown, _) = session.pictured("monitor", json!({ "handle": spectrum }));
    assert_eq!(
        (&shown["beam_x"], &shown["beam_y"]),
        (
            &session.inspect(&spectrum, "monitor.beam_x"),
            &session.inspect(&spectrum, "monitor.beam_y")
        )
    );
    assert!(shown["beam_y"].as_u64() > Some(0), "{shown}");
}

// The monitor paints the sample its beam stands on and then steps the beam
// (the emulator's src/monitor.c, monitor_receive), so no pass is partway
// through the picture while the beam stands at or before its first sample,
// or past its last: on a CPC sample 208 of line 34 and sample 975 of line
// 305, on a 48K sample 72 of line 24 and sample 423 of line 287, and on a +2
// sample 82 of line 23 and sample 433 of line 286, the window the emulator's
// command line crops to (CPC_CROP_* and SPECTRUM_*_CROP_* in its cli/main.c).
#[test]
fn the_monitor_says_whether_its_beam_is_partway_through_its_picture() {
    let roms = Roms::programmed("spectrum48.rom", &[DI, HALT]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let whole = |session: &mut Session, handle: &str| {
        session.pictured("monitor", json!({ "handle": handle })).0["whole"].clone()
    };
    session.run_past_its_halt(&handle, 2);
    assert_eq!(whole(&mut session, &handle), true);
    let partway = session.run(&handle, json!({ "ticks": 20000 }));
    assert_eq!(whole(&mut session, &handle), false, "{partway}");
    let cpc = session.open("cpc464");
    let plus2 = session.open("spectrumplus2");
    for (handle, first, last) in [
        (&handle, (24, 72), (287, 423)),
        (&plus2, (23, 82), (286, 433)),
        (&cpc, (34, 208), (305, 975)),
    ] {
        for ((line, sample), one_frame) in [
            ((first.0 - 1, last.1), true),
            (first, true),
            ((first.0, first.1 + 1), false),
            (last, false),
            ((last.0, last.1 + 1), true),
            ((last.0 + 1, 0), true),
        ] {
            session.set(
                handle,
                json!({ "monitor.beam_y": line, "monitor.beam_x": sample }),
            );
            assert_eq!(
                whole(&mut session, handle),
                one_frame,
                "{handle}: sample {sample} of line {line}"
            );
        }
    }
}

// A run by frames ends just past the monitor's retrace, inside the Gate
// Array's frame sync, which ends with the sixth of the 6845's line syncs
// since its vertical sync began (Compendium ch. 16.2.3). "When C0=R2 then a
// HSYNC is generated" (ch. 14.7.1), and with C0 below 13 when R0 is set to
// 13, C0 counts no further than 13 and never reaches R2's 46, so the frame
// sync never ends. The monitor retraces once in a frame sync and is armed
// again only by a line's short pulse (the emulator's monitor.c), so its beam
// stays on line 0, above the picture. The run stops at its limit, and the
// picture is the one before it, painted before the border changed.
#[test]
fn a_picture_after_a_run_whose_frames_never_came_holds_what_came_before() {
    let roms = Roms::programmed("cpc464.rom", &cpc_screen_program());
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    session.run_past_its_halt(&handle, 2);
    let (_, before) = session.pictured("monitor", json!({ "handle": handle }));
    assert!(session.inspect(&handle, "crtc.c0").as_u64().unwrap() < 13);
    session.set(
        &handle,
        json!({ "crtc.registers[0]": 13, "gate_array.inks[16]": INKS[1] }),
    );
    let ran = session.run(&handle, json!({ "frames": 1 }));
    assert_eq!(
        (&ran["stopped"], &ran["frames"]),
        (&json!("limit"), &json!(0)),
        "{ran}"
    );
    let (answer, after) = session.pictured("monitor", json!({ "handle": handle }));
    assert!(after.indices == before.indices, "{answer}");
}

// The monitor's picture where the display falls, held to the memory the 6845
// is displaying, as screen reads it with nothing asked: pen for colour, every
// pixel of every line. With the firmware's horizontal timing and its frame
// sync at line 240, the display's first byte is shown at sample 272 of line
// 70 (the comment over CPC_CROP_* in the emulator's cli/main.c).
fn the_screen_is_the_monitors_picture(session: &mut Session, handle: &str) -> Value {
    let display = (272 - 208, (70 - 34) * 2);
    let (_, monitor) = session.pictured("monitor", json!({ "handle": handle }));
    let (drawn, screen) = session.pictured("screen", json!({ "handle": handle }));
    let inks: Vec<u8> = drawn["palette"]
        .as_array()
        .expect("a palette")
        .iter()
        .map(|code| code.as_u64().unwrap() as u8)
        .collect();
    let colours: Vec<u32> = inks
        .iter()
        .map(|code| {
            let (_, colour) = GATE_ARRAY_COLOURS
                .iter()
                .find(|(inkr, _)| inkr & 0x1F == *code)
                .expect("a colour code");
            *colour
        })
        .collect();
    assert_eq!(screen.palette, colours);
    for y in 0..screen.height {
        let shown = &monitor.indices[(display.1 + y) * monitor.width + display.0..][..screen.width];
        let drawn: Vec<u8> = screen.indices[y * screen.width..][..screen.width]
            .iter()
            .map(|pen| inks[usize::from(*pen)])
            .collect();
        assert_eq!(shown, drawn.as_slice(), "line {y}");
    }
    drawn
}

// The 6845 programmed otherwise, each time keeping 312 lines to the frame and
// its sync at line 240: rows of five lines, R5's two lines more, and a start
// partway into its 2K whose rows wrap inside it; rows of sixteen lines, which
// the board's three raster lines cannot tell apart from rows of eight, in
// the 16K at &8000, where a fourth would reach another; and a
// screen of 27 rows that starts where R12's bits 3 and 2, MA11 and MA10,
// carry its rows from the 16K at &8000 on into the one at &C000, as a screen
// of 32K does.
#[test]
fn the_screen_follows_the_6845_wherever_it_starts_and_however_it_counts() {
    let roms = Roms::programmed("cpc464.rom", &cpc_screen_program());
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    session.run_past_its_halt(&handle, 3);
    session.fill(&handle, 0x8000, &varied(0x8000));
    for (registers, expected) in [
        (
            json!({
                "crtc.registers[4]": 61, "crtc.registers[5]": 2, "crtc.registers[6]": 40,
                "crtc.registers[7]": 48, "crtc.registers[9]": 4, "crtc.registers[12]": 0x33,
                "crtc.registers[13]": 0xD1,
            }),
            (0xC7A2, 200, 5),
        ),
        (
            json!({
                "crtc.registers[4]": 18, "crtc.registers[5]": 8, "crtc.registers[6]": 12,
                "crtc.registers[7]": 15, "crtc.registers[9]": 15, "crtc.registers[12]": 0x21,
                "crtc.registers[13]": 0x28,
            }),
            (0x8250, 192, 16),
        ),
        (
            json!({
                "crtc.registers[4]": 38, "crtc.registers[5]": 0, "crtc.registers[6]": 27,
                "crtc.registers[7]": 30, "crtc.registers[9]": 7, "crtc.registers[12]": 0x2C,
                "crtc.registers[13]": 0xF0,
            }),
            (0x81E0, 216, 8),
        ),
    ] {
        session.set(&handle, registers);
        session.run(&handle, json!({ "frames": 3 }));
        let drawn = the_screen_is_the_monitors_picture(&mut session, &handle);
        assert_eq!(
            (&drawn["base"], &drawn["height"], &drawn["rasters"]),
            (
                &json!(format!("ram &{:04X}", expected.0)),
                &json!(expected.1),
                &json!(expected.2)
            )
        );
    }
}

// The memory the 6845 is displaying, read by screen with nothing asked, is
// the monitor's picture where the display falls, pen for colour, in each of
// the Gate Array's modes: what the emulator's own video put on the cable is
// the measure. The mode is set where the machine stands at a retrace, so the
// whole frame after it is drawn in it.
#[test]
fn the_screen_the_6845_displays_is_the_picture_on_the_monitor_in_every_mode() {
    let roms = Roms::programmed("cpc464.rom", &cpc_screen_program());
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    session.run_past_its_halt(&handle, 3);
    session.fill(&handle, 0xC000, &varied(0x4000));
    for mode in 0..4 {
        // The mode in force is read, and not one written and still to come.
        session.set(
            &handle,
            json!({ "gate_array.mode": mode, "gate_array.mode_pending": (mode + 1) % 4 }),
        );
        let (drawn, _) = session.pictured("screen", json!({ "handle": handle }));
        assert_eq!(drawn["mode"], mode);
        session.set(&handle, json!({ "gate_array.mode_pending": mode }));
        session.run(&handle, json!({ "frames": 1 }));
        let drawn = the_screen_is_the_monitors_picture(&mut session, &handle);
        assert_eq!(
            drawn,
            json!({
                "handle": handle,
                "machine": "cpc464",
                "tick": drawn["tick"],
                "reading": "video",
                "base": "ram &C000",
                "width": 80,
                "height": 200,
                "rasters": 8,
                "mode": mode,
                "palette": INKS,
                "picture_width": 640,
                "picture_height": 400,
            })
        );
    }
    // A mode past 3 and an ink past five bits, which only set can write, are
    // drawn by the Gate Array as mode 3 and as the ink's five bits, and read
    // so; a height not given is R6's rows of the rasters given.
    session.set(
        &handle,
        json!({
            "gate_array.mode": 7, "gate_array.mode_pending": 7,
            "gate_array.inks[0]": 0x40 | INKS[0],
        }),
    );
    session.run(&handle, json!({ "frames": 1 }));
    let drawn = the_screen_is_the_monitors_picture(&mut session, &handle);
    assert_eq!(
        (&drawn["mode"], &drawn["palette"]),
        (&json!(3), &json!(INKS))
    );
    let (drawn, _) = session.pictured("screen", json!({ "handle": handle, "rasters": 4 }));
    assert_eq!(drawn["height"], 25 * 4);
}

// "The Gate Array" (Grim), Byte/Pixel structure: each mode's byte from bit 7
// to bit 0, each bit named by the pixel it belongs to, A the leftmost, and by
// the bit of that pixel's pen it is; mode 2's bits are each a whole pen, and
// mode 3 reads none of the bits written x.
const BYTE_PIXEL_STRUCTURE: [&str; 4] = [
    "A0 B0 A2 B2 A1 B1 A3 B3",
    "A0 B0 C0 D0 A1 B1 C1 D1",
    "A B C D E F G H",
    "A0 B0 x x A1 B1 x x",
];

#[test]
fn a_byte_becomes_pixels_as_the_gate_array_reads_it() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    let pens: Vec<u8> = (0..16).collect();
    for (mode, structure) in BYTE_PIXEL_STRUCTURE.iter().enumerate() {
        let bits: Vec<&str> = structure.split(' ').collect();
        let pixels = bits
            .iter()
            .filter(|bit| **bit != "x")
            .map(|bit| bit.as_bytes()[0])
            .collect::<BTreeSet<u8>>()
            .len();
        for (place, bit) in (0..8).rev().zip(&bits) {
            session.poke(&handle, json!("&4000"), &format!("{:02X}", 1u8 << place));
            let (_, picture) = session.pictured(
                "screen",
                json!({
                    "handle": handle, "reading": "linear", "base": "ram &4000", "width": 1,
                    "height": 1, "mode": mode, "palette": pens,
                }),
            );
            let mut expected = vec![0; 8];
            if *bit != "x" {
                let pixel = usize::from(bit.as_bytes()[0] - b'A');
                let pen = bit[1..].parse::<u32>().map_or(1, |digit| 1 << digit);
                let wide = 8 / pixels;
                expected[pixel * wide..][..wide].fill(pen);
            }
            let expected = [expected.clone(), expected].concat();
            assert_eq!(picture.indices, expected, "mode {mode}, bit {place}");
        }
    }
}

// Mode 2 lights a pixel for each bit set, so a byte with one bit set shows
// where screen placed it, each a bit further right than the last. The bytes
// from &0000 lie under the lower ROM, which the processor reads instead, and
// which a screen does not.
#[test]
fn linear_and_columns_lay_out_the_bytes_and_wrap_at_the_end_of_the_ram() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    session.poke(&handle, json!("&FFFD"), "804020");
    session.poke(&handle, json!(0), "100804");
    assert_eq!(session.peek(&handle, json!(0), 3), "000000");
    let lit = |session: &mut Session, reading: &str| {
        let (_, picture) = session.pictured(
            "screen",
            json!({
                "handle": handle, "reading": reading, "base": "ram &FFFD", "width": 3,
                "height": 2, "mode": 2,
            }),
        );
        (0..picture.height)
            .step_by(2)
            .map(|y| {
                (0..picture.width)
                    .filter(|x| picture.at(*x, y) == 1)
                    .collect()
            })
            .collect::<Vec<Vec<usize>>>()
    };
    assert_eq!(
        lit(&mut session, "linear"),
        [vec![0, 9, 18], vec![3, 12, 21]]
    );
    assert_eq!(
        lit(&mut session, "columns"),
        [vec![0, 10, 20], vec![1, 11, 21]]
    );
}

// A row read as the video hardware reads it wraps inside its 2K, "rather
// than running on into the next one", and its next line lies 2K on
// (colophon-player's docs/debugger/screen.en.md, "The readings"); an odd
// base begins at the second byte of its character. The next row of
// characters begins `width` bytes on, where the 6845's begins R1 characters,
// twice R1 bytes, on. Mode 2 lights a pixel for each bit set.
#[test]
fn a_video_row_wraps_inside_its_2k_begins_at_any_byte_and_steps_by_its_width() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    session.poke(&handle, json!("&C7FE"), "8040");
    session.poke(&handle, json!("&C000"), "2010");
    session.poke(&handle, json!("&CFFE"), "0804");
    session.poke(&handle, json!("&C800"), "0201");
    session.poke(&handle, json!("&C002"), "C0");
    let lit = |session: &mut Session, base: &str, width: u32, height: u32| {
        let (_, picture) = session.pictured(
            "screen",
            json!({
                "handle": handle, "reading": "video", "base": base, "width": width,
                "height": height, "rasters": 8, "mode": 2,
            }),
        );
        (0..picture.height)
            .step_by(2)
            .map(|y| {
                (0..picture.width)
                    .filter(|x| picture.at(*x, y) == 1)
                    .collect()
            })
            .collect::<Vec<Vec<usize>>>()
    };
    assert_eq!(
        lit(&mut session, "ram &C7FE", 4, 2),
        [vec![0, 9, 18, 27], vec![4, 13, 22, 31]]
    );
    assert_eq!(lit(&mut session, "ram &C7FF", 2, 1), [vec![1, 10]]);
    let rows = lit(&mut session, "ram &C000", 2, 9);
    assert_eq!((&rows[0], &rows[8]), (&vec![2, 11], &vec![0, 1]));
}

// RAM configuration 4 pages the second 64K's first bank in at &4000 ("Ram
// management", cpctech, https://web.archive.org/web/20260511001355/https://cpctech.cpcwiki.de/docs/rampage.html), and a
// screen reads it at its location, past the processor's reach.
#[test]
fn a_screen_reads_a_6128s_second_64k_by_location() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    session.set(&handle, json!({ "mmr": 0xC4 }));
    session.poke(&handle, json!("&4000"), "80");
    session.set(&handle, json!({ "mmr": 0xC0 }));
    assert_eq!(session.peek(&handle, json!("&4000"), 1), "00");
    for base in ["ram &10000", "RAM #10000"] {
        let (drawn, picture) = session.pictured(
            "screen",
            json!({
                "handle": handle, "reading": "linear", "base": base, "width": 1,
                "height": 1, "mode": 2,
            }),
        );
        assert_eq!(drawn["base"], "ram &10000");
        assert_eq!(picture.indices[..8], [1, 0, 0, 0, 0, 0, 0, 0]);
    }
}

#[test]
fn screen_says_what_would_have_worked() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let cpc = session.open("cpc464");
    let spectrum = session.open("spectrum48");
    let refused = |session: &mut Session, arguments: Value| {
        let mut arguments = arguments;
        if arguments.get("handle").is_none() {
            arguments["handle"] = json!(cpc);
        }
        session.refusal("screen", arguments)
    };
    for asked in [
        json!({ "handle": spectrum }),
        json!({ "handle": spectrum, "base": "rom &0000" }),
    ] {
        assert_eq!(
            refused(&mut session, asked),
            "screen draws a CPC's memory only; use monitor for a Spectrum's picture"
        );
    }
    assert_eq!(
        refused(&mut session, json!({})),
        "R1 is 0, which gives a width of 0, outside 1 to 128; give width"
    );
    assert_eq!(
        refused(&mut session, json!({ "width": 80 })),
        "R6 is 0, which with rasters of 1 gives a height of 0, outside 1 to 512; \
         give height"
    );
    assert_eq!(
        refused(&mut session, json!({ "reading": "linear", "rasters": 8 })),
        "rasters applies to the video reading only, since linear and columns have rows of one \
         line; give it with the video reading, or leave it out"
    );
    assert_eq!(
        refused(
            &mut session,
            json!({ "base": "ram &C800", "width": 2, "height": 2 })
        ),
        "ram &C800 is not a display start; for the video reading a base is ram &0000 to &07FF, \
         &4000 to &47FF, &8000 to &87FF or &C000 to &C7FF, since A13 to A11 carry the raster \
         line; linear and columns read the rest of the RAM"
    );
    assert_eq!(
        refused(
            &mut session,
            json!({ "reading": "columns", "base": "ram &10000", "width": 2, "height": 2 })
        ),
        "base \"ram &10000\" is past ram &FFFF, the end of ram; give an offset of &FFFF or below"
    );
    assert_eq!(
        refused(&mut session, json!({ "base": "&C000" })),
        "base \"&C000\" is not a location; a location is a memory's name and an offset in it, in \
         hexadecimal after &, #, $ or 0x, such as \"ram &1C000\""
    );
    assert_eq!(
        refused(&mut session, json!({ "base": "lower rom &0000" })),
        "base \"lower rom &0000\" is in a ROM; screen reads the RAM, so give a location in ram, \
         such as \"ram &C000\""
    );
    assert_eq!(
        refused(&mut session, json!({ "width": 129 })),
        "width is 129; give 1 to 128"
    );
    assert_eq!(
        refused(&mut session, json!({ "height": 0 })),
        "height is 0; give 1 to 512"
    );
    assert_eq!(
        refused(&mut session, json!({ "mode": 4 })),
        "mode is 4; give 0 to 3"
    );
    assert_eq!(
        refused(&mut session, json!({ "palette": [1, 2, 32] })),
        "palette is [1, 2, 32]; give 16 hardware colour codes, one per pen, each 0 to 31"
    );
}

// Zilog's mnemonics for these bytes (Z80 CPU User Manual, UM0080), read
// through the lower ROM the processor sees at &0000 rather than the RAM
// beneath it, a relative jump's target worked out from the end of the jump,
// and ED FF named as WinAPE names it ("Using the Debugger",
// http://www.winape.net/help/debug.html).
#[test]
fn a_listing_reads_memory_as_the_processor_would() {
    let program = [
        DI, LD_HL, 0x34, 0x12, PREFIX_DD, LD_HL, 0x78, 0x56, JR, 0xFE, PREFIX_DD, LD_A_AT_HL, 0xFB,
        0xED, 0xFF,
    ];
    let roms = Roms::programmed("cpc464.rom", &program);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    session.poke(&handle, json!(0), "C9C9C9C9");
    let listed = session.answer(
        "disassemble",
        json!({ "handle": handle, "address": 0, "instructions": 6 }),
    );
    assert_eq!(
        listed,
        json!({ "instructions": [
            { "address": "&0000", "bytes": "F3", "text": "DI" },
            { "address": "&0001", "bytes": "213412", "text": "LD HL,&1234" },
            { "address": "&0004", "bytes": "DD217856", "text": "LD IX,&5678" },
            { "address": "&0008", "bytes": "18FE", "text": "JR &0008" },
            { "address": "&000A", "bytes": "DD7EFB", "text": "LD A,(IX-&05)" },
            { "address": "&000D", "bytes": "EDFF", "text": "BRK" },
        ]})
    );
    for (asked, given) in [(None, 16), (Some(256), 256)] {
        let mut arguments = json!({ "handle": handle, "address": 15 });
        if let Some(asked) = asked {
            arguments["instructions"] = json!(asked);
        }
        let listed = session.answer("disassemble", arguments);
        assert_eq!(listed["instructions"].as_array().unwrap().len(), given);
    }
}

// An instruction at &FFFF reads on from &0000, as the program counter goes.
#[test]
fn a_listing_runs_past_ffff_as_the_program_counter_does() {
    let roms = Roms::programmed("spectrum48.rom", &[0x34, 0x12]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.poke(&handle, json!("&FFFF"), "21");
    let listed = session.answer(
        "disassemble",
        json!({ "handle": handle, "address": "&FFFF", "instructions": 2 }),
    );
    assert_eq!(
        listed,
        json!({ "instructions": [
            { "address": "&FFFF", "bytes": "213412", "text": "LD HL,&1234" },
            { "address": "&0002", "bytes": "00", "text": "NOP" },
        ]})
    );
}

// What a step runs is one instruction listed, a chain of prefixes and all.
#[test]
fn a_chain_of_prefixes_is_listed_as_the_one_instruction_a_step_runs() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.poke(&handle, json!("&8000"), "FDDDFD213412");
    session.set(&handle, json!({ "cpu.pc": 0x8000 }));
    let listed = session.answer(
        "disassemble",
        json!({ "handle": handle, "address": "&8000", "instructions": 1 }),
    );
    assert_eq!(
        listed["instructions"],
        json!([{ "address": "&8000", "bytes": "FDDDFD213412", "text": "LD IY,&1234" }])
    );
    let stepped = session.step(&handle, 1);
    assert_eq!(stepped["pc"], "&8006", "{stepped}");
    assert_eq!(
        (
            session.inspect(&handle, "cpu.iyh"),
            session.inspect(&handle, "cpu.ixh")
        ),
        (json!(0x12), json!(0))
    );
}

// A jump or a call to an entry of a CPC's firmware jumpblocks is named for
// the entry, on the machines whose firmware has it, whatever memory holds
// there: here zeros, as nothing has run. The firmware tier holds which
// addresses are named to the jumpblocks each firmware sets up, and the
// disassembly tier the names to SOFT 968.
#[test]
fn a_call_or_a_jump_to_a_firmware_entry_is_named_for_it() {
    let every = |name| [Some(name); 3];
    let from_the_664 = |name| [None, Some(name), Some(name)];
    let listing: [(&str, [Option<&str>; 3]); 23] = [
        ("CD00B9", every("KL U ROM ENABLE")),
        ("C321B9", every("KL POLL SYNCHRONOUS")),
        ("CD24B9", [None; 3]),
        ("CD2AB9", from_the_664("KL SCAN NEEDED")),
        ("CD00BB", every("KM INITIALISE")),
        ("C406BB", every("KM WAIT CHAR")),
        ("DDCD09BB", every("KM READ CHAR")),
        ("CD18BB", every("KM WAIT KEY")),
        ("CD19BB", [None; 3]),
        ("CA5ABB", every("TXT OUTPUT")),
        ("CD37BD", every("JUMP RESTORE")),
        ("CD3ABD", from_the_664("KM SET LOCKS")),
        ("C358BD", from_the_664("MC PRINT TRANSLATION")),
        ("CD5BBD", [None, None, Some("KL BANK SWITCH")]),
        ("CD5EBD", [None; 3]),
        ("CDCDBD", every("TXT DRAW CURSOR")),
        ("CDF1BD", every("MC WAIT PRINTER")),
        ("CDF4BD", from_the_664("KM SCAN KEYS")),
        ("CDF7BD", [None; 3]),
        ("CD3800", [None; 3]),
        ("F7", [None; 3]),
        ("2118BB", [None; 3]),
        ("1800", [None; 3]),
    ];
    let bytes: String = listing.iter().map(|(bytes, _)| *bytes).collect();
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    for (machine, column) in [
        ("cpc464", Some(0)),
        ("cpc664", Some(1)),
        ("cpc6128", Some(2)),
        ("spectrum48", None),
    ] {
        let handle = session.open(machine);
        session.poke(&handle, json!("&8000"), &bytes);
        let listed = session.answer(
            "disassemble",
            json!({ "handle": handle, "address": "&8000", "instructions": listing.len() }),
        );
        let named: Vec<Option<&str>> = listed["instructions"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|instruction| {
                instruction
                    .get("firmware")
                    .map(|name| name.as_str().expect("a name"))
            })
            .collect();
        let expected: Vec<Option<&str>> = listing
            .iter()
            .map(|(_, names)| column.and_then(|column| names[column]))
            .collect();
        assert_eq!(named, expected, "{machine}");
        session.poke(&handle, json!("&BAFE"), "1800");
        let listed = session.answer(
            "disassemble",
            json!({ "handle": handle, "address": "&BAFE", "instructions": 1 }),
        );
        let expected = column.map(|_| "KM INITIALISE");
        assert_eq!(
            listed["instructions"][0]
                .get("firmware")
                .map(|name| name.as_str().expect("a name")),
            expected,
            "{machine}: JR &BB00"
        );
    }
}

#[test]
fn disassemble_says_what_would_have_worked() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    for instructions in [0, 257] {
        assert_eq!(
            session.refusal(
                "disassemble",
                json!({ "handle": handle, "address": 0, "instructions": instructions })
            ),
            format!(
                "instructions is {instructions}; give 1 to 256, and disassemble again from where \
                 the listing ends to go further"
            )
        );
    }
    session.fill(&handle, 0x8000, &[PREFIX_DD; 4096]);
    assert_eq!(
        session.refusal(
            "disassemble",
            json!({ "handle": handle, "address": "&8000" })
        ),
        "&8000 starts a chain of DD and FD prefixes running to &8FFF, which with the instruction \
         it prefixes is longer than the 4096 bytes a listing reads; the last prefix decides the \
         instruction, so disassemble from &8FFF"
    );
    // With its last three bytes an instruction, the chain and the
    // instruction it prefixes come to the 4096 bytes a listing reads.
    session.poke(&handle, json!("&8FFD"), "213412");
    let listed = session.answer(
        "disassemble",
        json!({ "handle": handle, "address": "&8000", "instructions": 2 }),
    );
    assert_eq!(
        listed["instructions"].as_array().unwrap().len(),
        1,
        "{listed:.200}"
    );
    assert_eq!(listed["instructions"][0]["text"], "LD IX,&1234");
}

// By location, a 6128's RAM is listed whatever is paged in: beneath the
// enabled lower ROM, and in the second 64K, a relative jump's target counted
// in the RAM as the instruction's own location is; the listing ends with
// the RAM, and an instruction that would run past it is not listed. A +2's
// ROM 1 is listed while ROM 0 is paged in.
#[test]
fn disassemble_reads_a_memory_by_location_whatever_is_paged_in() {
    let roms = Roms::programmed("cpc6128.rom", &[LD_A, 0x11]);
    roms.write_at("spectrumplus2-1.rom", 0x15F2, &[0x18, 0xFE]);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    session.poke(&handle, json!(0), "18FE");
    session.set(&handle, json!({ "mmr": 0xC7 }));
    session.poke(&handle, json!("&7FFD"), "1000");
    session.poke(&handle, json!("&7FFF"), "21");
    session.set(&handle, json!({ "mmr": 0xC0 }));
    let listed = |session: &mut Session, handle: &str, arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        session.answer("disassemble", arguments)["instructions"].clone()
    };
    assert_eq!(
        listed(
            &mut session,
            &handle,
            json!({ "address": 0, "instructions": 1 })
        ),
        json!([{ "address": "&0000", "bytes": "3E11", "text": "LD A,&11" }])
    );
    assert_eq!(
        listed(
            &mut session,
            &handle,
            json!({ "address": "ram &0000", "instructions": 1 })
        ),
        json!([{ "location": "ram &0000", "bytes": "18FE", "text": "JR &0000" }])
    );
    assert_eq!(
        listed(&mut session, &handle, json!({ "address": "ram &1FFFD" })),
        json!([{ "location": "ram &1FFFD", "bytes": "1000", "text": "DJNZ &1FFFF" }])
    );
    assert_eq!(
        session.refusal(
            "disassemble",
            json!({ "handle": handle, "address": "ram &1FFFF" })
        ),
        "the instruction at ram &1FFFF runs past ram &1FFFF, the end of the memory, where a \
         listing by location ends; read the bytes with peek, or disassemble by an address the \
         processor reaches them at"
    );
    let plus2 = session.open("spectrumplus2");
    assert_eq!(
        listed(
            &mut session,
            &plus2,
            json!({ "address": "rom 1 &15F2", "instructions": 1 })
        ),
        json!([{ "location": "rom 1 &15F2", "bytes": "18FE", "text": "JR &15F2" }])
    );
    assert_eq!(
        listed(
            &mut session,
            &plus2,
            json!({ "address": "&15F2", "instructions": 1 })
        ),
        json!([{ "address": "&15F2", "bytes": "00", "text": "NOP" }])
    );
}

// A listing of either 64K of a 6128's RAM by location is the processor's
// listing of it with the ROMs disabled, in configuration 2 for the second
// and 0 for the base, but for the locations, which a relative jump's target
// counts in too: the same bytes, the same texts, the same firmware names,
// save where a relative jump's target in the second 64K is a location there,
// no jumpblock's address. A restart at &0007 told apart in each 64K shows
// each listing read its own. Where the processor's listing wraps past
// &FFFF, a listing by location reads on into the next 64K, and ends with the
// RAM.
#[test]
fn a_listing_by_location_is_the_processors_but_for_the_locations() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    session.set(
        &handle,
        json!({ "gate_array.lower_rom_enabled": false, "gate_array.upper_rom_enabled": false }),
    );
    let program = [
        ("&0000", "18FE10FCC3FFFF"),
        ("&BB14", "180218FCCD18BB"),
        ("&FFFD", "0018FD"),
    ];
    let listed = |session: &mut Session, arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        arguments["instructions"] = json!(4);
        session.answer("disassemble", arguments)["instructions"].clone()
    };
    for (mmr, base, restart) in [(0xC2, 0x10000, "FF"), (0xC0, 0, "C7")] {
        session.set(&handle, json!({ "mmr": mmr }));
        for (address, bytes) in program {
            session.poke(&handle, json!(address), bytes);
        }
        session.poke(&handle, json!("&0007"), restart);
        for start in [0x0000, 0xBB14] {
            let mut expected = listed(&mut session, json!({ "address": start }));
            for instruction in expected.as_array_mut().expect("a listing") {
                let address = instruction
                    .as_object_mut()
                    .expect("an instruction")
                    .remove("address")
                    .expect("an address");
                let location = base + after_ampersand(&address, 4);
                instruction["location"] = json!(format!("ram &{location:04X}"));
                let text = instruction["text"].as_str().expect("a text").to_owned();
                if base > 0 && (text.starts_with("JR ") || text.starts_with("DJNZ ")) {
                    let (mnemonic, target) = text.rsplit_once('&').expect("a target");
                    let target = base + u64::from_str_radix(target, 16).expect("hexadecimal");
                    instruction["text"] = json!(format!("{mnemonic}&{target:04X}"));
                    instruction.as_object_mut().unwrap().remove("firmware");
                }
            }
            assert_eq!(
                listed(
                    &mut session,
                    json!({ "address": format!("ram &{:04X}", base + start) })
                ),
                expected,
                "configuration {mmr:02X}, from &{start:04X}"
            );
        }
    }
    assert_eq!(
        listed(&mut session, json!({ "address": "ram &FFFD" })),
        json!([
            { "location": "ram &FFFD", "bytes": "00", "text": "NOP" },
            { "location": "ram &FFFE", "bytes": "18FD", "text": "JR &FFFD" },
            { "location": "ram &10000", "bytes": "18FE", "text": "JR &10000" },
            { "location": "ram &10002", "bytes": "10FC", "text": "DJNZ &10000" },
        ])
    );
    assert_eq!(
        listed(&mut session, json!({ "address": "ram &1FFFD" })),
        json!([
            { "location": "ram &1FFFD", "bytes": "00", "text": "NOP" },
            { "location": "ram &1FFFE", "bytes": "18FD", "text": "JR &1FFFD" },
        ])
    );
}

// The two bytes after a CPC firmware restart that takes an address are
// listed with it as the word they hold, as SOFT 968 writes a FAR CALL's:
// "RST 3 ;Far CALL / DEFW CMD_FAR_ADDRESS" (10.7). The word is not counted
// among the instructions asked for. LOW JUMP, SIDE CALL, FAR CALL and FIRM
// JUMP take one, RAM LAM and the rest none (2.3). A restart is the
// firmware's while its first three bytes are the lower ROM's JP, here the
// 6128's four, written into the test's ROM, in the memory the processor
// reads them from: the ROM, or the RAM beneath it, which may hold a
// program's own restart, as Aliens' RAM holds JP &00C2 at &0028. A listing
// by location reads them from the RAM's own &0000, wherever it lists, even
// in a 6128's second 64K, but in the lower ROM, whose code runs only while
// the ROM is enabled and reaches its own restarts. RST &00 and RST &38,
// whose RAM holds what the ROM does here, take none; a restart behind DD,
// which `step` runs with it as one instruction, takes one too. A restart
// wraps past &FFFF to its word, and the two are listed only where both fit
// in the bytes a listing reads, or neither is; by location, only where both
// fit in the memory. A Spectrum's restarts are listed alone.
#[test]
fn a_cpc_firmware_restart_is_listed_with_the_address_it_takes() {
    let firmware_jumps = [
        (0x0008, "C38AB9"),
        (0x0010, "C31DBA"),
        (0x0018, "C3C7B9"),
        (0x0028, "C335BA"),
    ];
    let roms = Roms::all();
    for (offset, jump) in firmware_jumps {
        roms.write_at("cpc6128.rom", offset, &bytes_of(jump));
    }
    roms.write_at("cpc6128.rom", 0x0100, &bytes_of("EF35BA"));
    roms.write_at("cpc6128.rom", 0x3FFF, &bytes_of("CF"));
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    let program = "CFFE93D700C0DF3412E7EF35BAF7CD1800";
    session.poke(&handle, json!("&4000"), program);
    let texts = |session: &mut Session, arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        if arguments.get("instructions").is_none() {
            arguments["instructions"] = json!(8);
        }
        let listed = session.answer("disassemble", arguments)["instructions"].clone();
        let texts: Vec<String> = listed
            .as_array()
            .expect("a listing")
            .iter()
            .map(|instruction| instruction["text"].as_str().expect("a text").to_owned())
            .collect();
        (listed, texts)
    };
    let every_word = [
        "RST &08",
        "DEFW &93FE",
        "RST &10",
        "DEFW &C000",
        "RST &18",
        "DEFW &1234",
        "RST &20",
        "RST &28",
        "DEFW &BA35",
        "RST &30",
        "CALL &0018",
        "NOP",
    ];
    let (listed, through_the_rom) = texts(&mut session, json!({ "address": "&4000" }));
    assert_eq!(through_the_rom, every_word);
    assert_eq!(
        listed.as_array().expect("a listing")[..2],
        [
            json!({ "address": "&4000", "bytes": "CF", "text": "RST &08" }),
            json!({ "address": "&4001", "bytes": "FE93", "text": "DEFW &93FE" }),
        ]
    );
    let one = json!({ "address": "&4000", "instructions": 1 });
    assert_eq!(texts(&mut session, one).1, ["RST &08", "DEFW &93FE"]);
    let no_word = [
        "RST &08",
        "CP &93",
        "RST &10",
        "NOP",
        "RET NZ",
        "RST &18",
        "INC (HL)",
        "LD (DE),A",
    ];
    assert_eq!(
        texts(&mut session, json!({ "address": "ram &4000" })).1,
        no_word
    );
    session.poke(&handle, json!("&0008"), firmware_jumps[0].1);
    session.poke(&handle, json!("&0010"), "C31DBB");
    session.poke(&handle, json!("&0018"), firmware_jumps[2].1);
    session.poke(&handle, json!("&0028"), "C3C200");
    session.set(&handle, json!({ "gate_array.lower_rom_enabled": false }));
    let programs_own = [
        "RST &08",
        "DEFW &93FE",
        "RST &10",
        "NOP",
        "RET NZ",
        "RST &18",
        "DEFW &1234",
        "RST &20",
        "RST &28",
        "DEC (HL)",
    ];
    assert_eq!(
        texts(&mut session, json!({ "address": "&4000" })).1,
        programs_own
    );
    let (listed, by_location) = texts(&mut session, json!({ "address": "ram &4000" }));
    assert_eq!(by_location, programs_own);
    assert_eq!(listed[1]["location"], "ram &4001");
    let in_the_rom = json!({ "address": "lower rom &0100", "instructions": 1 });
    assert_eq!(texts(&mut session, in_the_rom).1, ["RST &28", "DEFW &BA35"]);
    assert_eq!(
        session.refusal(
            "disassemble",
            json!({ "handle": handle, "address": "lower rom &3FFF" })
        ),
        "the restart at lower rom &3FFF and the word after it run past lower rom &3FFF, the end \
         of the memory, where a listing by location ends; read the bytes with peek, or \
         disassemble by an address the processor reaches them at"
    );
    session.poke(&handle, json!("&5000"), "C7FFDDCFFE93");
    let listed = texts(
        &mut session,
        json!({ "address": "&5000", "instructions": 3 }),
    )
    .0;
    assert_eq!(
        listed,
        json!([
            { "address": "&5000", "bytes": "C7", "text": "RST &00" },
            { "address": "&5001", "bytes": "FF", "text": "RST &38" },
            { "address": "&5002", "bytes": "DDCF", "text": "RST &08" },
            { "address": "&5004", "bytes": "FE93", "text": "DEFW &93FE" },
        ])
    );
    session.set(&handle, json!({ "gate_array.upper_rom_enabled": false }));
    session.poke(&handle, json!("&FFFF"), "CF");
    session.poke(&handle, json!("&0000"), "FE93");
    let listed = texts(
        &mut session,
        json!({ "address": "&FFFF", "instructions": 1 }),
    )
    .0;
    assert_eq!(
        listed[1],
        json!({ "address": "&0000", "bytes": "FE93", "text": "DEFW &93FE" })
    );
    session.poke(&handle, json!("&6000"), &"DD".repeat(4093));
    session.poke(&handle, json!("&6FFD"), "00CFFE93");
    let listed = texts(
        &mut session,
        json!({ "address": "&6000", "instructions": 2 }),
    )
    .1;
    assert_eq!(listed, ["NOP"]);
    session.answer(
        "poke",
        json!({ "handle": handle, "address": "ram &14000", "bytes": program }),
    );
    assert_eq!(
        texts(&mut session, json!({ "address": "ram &14000" })).1,
        programs_own
    );
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.poke(&handle, json!("&8000"), "CF0100");
    let listed = session.answer(
        "disassemble",
        json!({ "handle": handle, "address": "&8000", "instructions": 2 }),
    );
    assert_eq!(listed["instructions"][1]["text"], "LD BC,&0000");
}

#[test]
fn disassemble_says_what_would_have_worked_by_location() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let spectrum = session.open("spectrum48");
    let cpc464 = session.open("cpc464");
    let cpc6128 = session.open("cpc6128");
    for half in [0, 0x8000] {
        session.fill(&cpc6128, half, &[PREFIX_DD; 0x8000]);
    }
    session.set(&cpc6128, json!({ "mmr": 0xC4 }));
    session.fill(&cpc6128, 0x4000, &[PREFIX_DD; 4096]);
    session.set(&cpc6128, json!({ "mmr": 0xC7 }));
    session.fill(&cpc6128, 0x7800, &[PREFIX_DD; 0x800]);
    let mut refused = |handle: &str, arguments: Value| {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        session.refusal("disassemble", arguments)
    };
    assert_eq!(
        refused(&spectrum, json!({ "address": "rom 1 &0000" })),
        "\"rom 1 &0000\" names no memory a spectrum48 has; its memories are \"ram\", \"rom\""
    );
    assert_eq!(
        refused(&cpc464, json!({ "address": "ram &10000" })),
        "\"ram &10000\" is past ram &FFFF, the end of ram; give an offset of &FFFF or below"
    );
    assert_eq!(
        refused(&cpc6128, json!({ "address": "ram &10000" })),
        "ram &10000 starts a chain of DD and FD prefixes running to ram &10FFF, which with the \
         instruction it prefixes is longer than the 4096 bytes a listing reads; the last prefix \
         decides the instruction, so disassemble from ram &10FFF"
    );
    assert_eq!(
        refused(&cpc6128, json!({ "address": "ram &1F800" })),
        "ram &1F800 to ram &1FFFF hold nothing but DD and FD prefixes, which the processor runs \
         as one instruction with what follows; there is nothing to list"
    );
    let prefixed = Roms::programmed("spectrum48.rom", &[PREFIX_DD; 0x4000]);
    let mut session = Session::start(&prefixed);
    let spectrum = session.open("spectrum48");
    session.fill(&spectrum, 0x4000, &[PREFIX_DD; 0xC000]);
    assert_eq!(
        session.refusal("disassemble", json!({ "handle": spectrum, "address": 0 })),
        "memory holds nothing but DD and FD prefixes, which the processor runs as one endless \
         instruction; there is nothing to list"
    );
}

const KINDS: [&str; 5] = ["execute", "read", "write", "in", "out"];

// A match or a place as a run or a call answered it: its tick, its kind, by
// its place among KINDS, its address or port, where the instruction that
// made it begins, the locations given beside either, and how many times it
// matched, once for a match.
#[derive(Clone, Debug)]
struct Told {
    tick: u64,
    kind: usize,
    address: u64,
    pc: Option<u64>,
    memory: Option<String>,
    pc_memory: Option<String>,
    count: u64,
}

fn told(list: &Value) -> Vec<Told> {
    list.as_array()
        .expect("a list")
        .iter()
        .map(|told| {
            let kind = KINDS
                .iter()
                .position(|kind| told.get(*kind).is_some())
                .expect("a kind");
            Told {
                tick: told["tick"].as_u64().unwrap(),
                kind,
                address: after_ampersand(&told[KINDS[kind]], 4),
                pc: told.get("pc").map(|pc| after_ampersand(pc, 4)),
                memory: told.get("location").map(Value::to_string),
                pc_memory: told.get("pc_location").map(Value::to_string),
                count: told.get("count").map_or(1, |count| count.as_u64().unwrap()),
            }
        })
        .collect()
}

// A machine gathering over a stretch, and its twins counting over the same
// ticks by address and by pc, each run again wherever it fills, see the same
// matches: the gathering, tallied by place, is the count, and each place a
// run counts is told by the first match gathered there since that run
// began. Each pass of the program walks 256 bytes, so the gathering and the
// count by address fill on the way, and the count by pc, of a dozen
// instructions, does not; interrupts are disabled, so every access is an
// instruction's.
#[test]
fn counting_a_stretch_is_tallying_a_gathering_of_it() {
    for (file, machine, port, port_address) in [
        (
            "cpc6128.rom",
            "cpc6128",
            json!({ "out": "&7F00", "mask": "&C000" }),
            0x7F00,
        ),
        (
            "spectrum48.rom",
            "spectrum48",
            json!({ "out": "&FE", "mask": "&01" }),
            0x00FE,
        ),
    ] {
        let roms = Roms::programmed(file, &passing(port_address));
        let mut session = Session::start(&roms);
        let conditions = json!([
            { "execute": 0, "to": "&3FFF" },
            { "read": "&9000", "to": "&90FF" },
            { "write": "&7F00", "to": "&90FF" },
            port,
        ]);
        let stretch = 2 * SPECTRUM_FRAME_TICKS;
        // Each run's answer, after the tick the run began at.
        let mut over = |list: &str, count_by: Option<&str>| {
            let handle = session.open(machine);
            let (mut tick, mut runs) = (0, Vec::new());
            while tick < stretch {
                let mut arguments = json!({ "ticks": stretch - tick });
                arguments[list] = conditions.clone();
                if let Some(count_by) = count_by {
                    arguments["count_by"] = json!(count_by);
                }
                let ran = session.run(&handle, arguments);
                let answered = if list == "gather" {
                    told(&ran["gathered"])
                } else {
                    assert!(ran.get("gathered").is_none(), "{ran}");
                    let counted = told(&ran["counted"]);
                    // A full count holds 256 places and the rest of the
                    // instruction that filled it.
                    if ran["stopped"] == "full" {
                        assert!(counted.len() >= 256, "{ran}");
                    }
                    counted
                };
                runs.push((tick, answered));
                tick = ran["tick"].as_u64().unwrap();
            }
            (tick, runs)
        };
        let (gathered_to, gatherings) = over("gather", None);
        let gathered: Vec<Told> = gatherings
            .iter()
            .flat_map(|(_, answered)| answered.iter().cloned())
            .collect();
        for count_by in ["address", "pc"] {
            let place = |told: &Told| match told.pc.filter(|_| count_by == "pc") {
                Some(pc) => (told.kind, pc, told.pc_memory.clone()),
                None => (told.kind, told.address, told.memory.clone()),
            };
            let (counted_to, countings) = over("count", Some(count_by));
            assert_eq!(gathered_to, counted_to, "{machine}");
            let mut tally: BTreeMap<(usize, u64, Option<String>), u64> = BTreeMap::new();
            for seen in &gathered {
                *tally.entry(place(seen)).or_insert(0) += 1;
            }
            let mut counted: BTreeMap<(usize, u64, Option<String>), u64> = BTreeMap::new();
            for (began, answered) in &countings {
                // Executes first, then reads, writes and ports, each kind by
                // address or by pc.
                assert!(
                    answered
                        .windows(2)
                        .all(|pair| place(&pair[0]) < place(&pair[1])),
                    "{machine} by {count_by}: {answered:?}"
                );
                let since = gathered.partition_point(|seen| seen.tick < *began);
                for told in answered {
                    *counted.entry(place(told)).or_insert(0) += told.count;
                    let first = gathered[since..]
                        .iter()
                        .find(|seen| place(seen) == place(told))
                        .expect("gathered");
                    assert_eq!(
                        (first.tick, first.address, first.pc),
                        (told.tick, told.address, told.pc),
                        "{machine} by {count_by}: {told:?}"
                    );
                    assert_eq!(
                        (&first.memory, &first.pc_memory),
                        (&told.memory, &told.pc_memory),
                        "{machine} by {count_by}: {told:?}"
                    );
                }
            }
            assert_eq!(tally, counted, "{machine} by {count_by}");
            let fills = countings.len() > 10;
            assert!(
                gatherings.len() > 100 && (fills || countings.len() == 1),
                "{machine} by {count_by}: {} gatherings, {} countings",
                gatherings.len(),
                countings.len()
            );
            assert_eq!(fills, count_by == "address", "{machine} by {count_by}");
        }
    }
}

// Each place is counted by its whole address, so two values sent to the
// Spectrum's ULA with OUT (&FE),A, whose high byte is A, are two places of one
// condition; the instruction a run stops before is not yet counted; and a JR
// to itself, 12 T-states each time from the ROM, where nothing holds the
// processor (UM0080), is counted 1000 times in 12000 ticks, and gathered and
// counted alike where one run does both. Each place is told by its first
// match: DI takes 4 T-states, LD A,n 7 and OUT (n),A 11 (UM0080), and each
// port written at the tick the run's gathering lists it at. The ULA delays a
// write to an even port only while it draws the screen, from "cycle 14335"
// after the interrupt (16K/48K reference), and the emulator stands a
// Spectrum at its interrupt as it powers on, so nothing delays these.
#[test]
fn a_count_counts_each_place_by_its_whole_address_however_often() {
    let program = [
        DI, LD_A, 0x05, OUT_N_A, 0xFE, LD_A, 0x06, OUT_N_A, 0xFE, JR, 0xFE,
    ];
    let roms = Roms::programmed("spectrum48.rom", &program);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let ran = session.run(
        &handle,
        json!({
            "ticks": 1000,
            "until": [{ "execute": 9 }],
            "count": [{ "execute": 0, "to": 9 }, { "out": "&FE", "mask": "&01" }],
            "gather": [{ "out": "&FE", "mask": "&01" }],
        }),
    );
    assert_eq!(ran["stopped"], "matched", "{ran}");
    let out = |index: usize| &ran["gathered"][index]["tick"];
    assert_eq!(
        ran["counted"],
        json!([
            { "tick": 0, "execute": "&0000", "bytes": "F3", "count": 1 },
            { "tick": 4, "execute": "&0001", "bytes": "3E05", "count": 1 },
            { "tick": 11, "execute": "&0003", "bytes": "D3FE", "count": 1 },
            { "tick": 22, "execute": "&0005", "bytes": "3E06", "count": 1 },
            { "tick": 29, "execute": "&0007", "bytes": "D3FE", "count": 1 },
            { "tick": out(0), "out": "&05FE", "pc": "&0003", "count": 1 },
            { "tick": out(1), "out": "&06FE", "pc": "&0007", "count": 1 },
        ]),
        "{ran}"
    );
    let jump = json!([{ "execute": 9 }]);
    let jumped = |count: u64, tick: &Value| json!([{ "tick": tick, "execute": "&0009", "bytes": "18FE", "count": count }]);
    let ran = session.run(&handle, json!({ "ticks": 12000, "count": jump }));
    assert_eq!(
        (&ran["ticks"], &ran["counted"]),
        (&json!(12000), &jumped(1000, &json!(40))),
        "{ran}"
    );
    let ran = session.run(
        &handle,
        json!({ "ticks": 120, "count": jump, "gather": jump }),
    );
    assert_eq!(seen(&ran["gathered"]).len(), 10, "{ran}");
    assert_eq!(ran["counted"], jumped(10, &json!(40 + 12000)));
}

// The program writes RET at &9001 and INC A at &9000 and calls them, then
// writes INC B over INC A and calls them again. An instruction counted keeps
// the bytes the processor fetched as it first began there, its opcodes and
// its operands: an address after ED's opcode, and a displacement before a
// DD CB instruction's own opcode, which follows it (UM0080); of a chain of
// DD prefixes, one instruction, since "no interrupts are accepted during the
// execution of these sequences" ("The Undocumented Z80 Documented", Sean
// Young, 5.5), the first four bytes.
#[test]
fn an_instruction_counted_keeps_the_bytes_it_first_ran() {
    let program = [
        &[
            DI, LD_SP, 0x00, 0x80, LD_HL, 0x01, 0x90, LD_AT_HL, RET, DEC_HL,
        ][..],
        &[
            LD_AT_HL, INC_A, CALL, 0x00, 0x90, LD_AT_HL, 0x04, CALL, 0x00, 0x90,
        ],
        &LD_BC_TO,
        &[0x02, 0x90],
        &[
            PREFIX_DD, PREFIX_DD, PREFIX_DD, PREFIX_DD, LD_HL, 0x34, 0x12,
        ],
        &[PREFIX_DD, BIT_0_AT_HL[0], 0x02, BIT_0_AT_HL[1], HALT],
    ]
    .concat();
    for (file, machine) in [("cpc6128.rom", "cpc6128"), ("spectrum48.rom", "spectrum48")] {
        let roms = Roms::programmed(file, &program);
        let mut session = Session::start(&roms);
        let handle = session.open(machine);
        let ran = session.run(
            &handle,
            json!({ "ticks": 1000, "count": [{ "execute": 0, "to": "&FFFF" }] }),
        );
        assert_eq!(ran["stopped"], "halted", "{machine}: {ran}");
        let counted: Vec<(u64, &str, u64)> = ran["counted"]
            .as_array()
            .unwrap()
            .iter()
            .map(|counted| {
                (
                    after_ampersand(&counted["execute"], 4),
                    counted["bytes"].as_str().unwrap(),
                    counted["count"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            counted,
            [
                (0x0000, "F3", 1),
                (0x0001, "310080", 1),
                (0x0004, "210190", 1),
                (0x0007, "36C9", 1),
                (0x0009, "2B", 1),
                (0x000A, "363C", 1),
                (0x000C, "CD0090", 1),
                (0x000F, "3604", 1),
                (0x0011, "CD0090", 1),
                (0x0014, "ED430290", 1),
                (0x0018, "DDDDDDDD", 1),
                (0x001F, "DDCB0246", 1),
                (0x0023, "76", 1),
                (0x9000, "3C", 2),
                (0x9001, "C9", 2),
            ],
            "{machine}: {ran}"
        );
        assert_eq!(session.peek(&handle, json!("&9000"), 1), "04");
    }
}

// A 464's lower ROM and the RAM beneath it each hold code from &0000 on
// that turns the lower ROM off, or on, through the Gate Array's RMR, whose
// LR bit enables (0) or disables (1) it; while it is enabled, "all CPU read
// operations where the ROM is paged will, fortunatly, read the ROM", and
// writes "affect the “underlying” RAM" ("The Gate Array", Grim,
// https://web.archive.org/web/20260710174425/https://www.grimware.org/doku.php/documentations/devices/gatearray),
// as a poke's do. So the processor runs &0000 and &0003 from the ROM, &0005,
// &0000 and &0003 from the RAM, and &0005 from the ROM again, round and
// round.
const LOWER_ROM_TURNING_ITSELF_OFF: [u8; 7] = [LD_BC, 0x84, 0x7F, OUT_C_C[0], OUT_C_C[1], JR, 0xF9];
const RAM_TURNING_THE_LOWER_ROM_ON: [u8; 8] =
    [LD_BC, 0x80, 0x7F, OUT_C_C[0], OUT_C_C[1], JP, 0x00, 0x00];

#[test]
fn a_cpcs_match_says_which_memory_held_its_byte() {
    let roms = Roms::programmed("cpc464.rom", &LOWER_ROM_TURNING_ITSELF_OFF);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    session.poke(
        &handle,
        json!(0),
        &digit_pairs(&RAM_TURNING_THE_LOWER_ROM_ON),
    );
    let until = |memory: &str| json!([{ "execute": format!("{memory} &0000") }]);
    let ran = session.run(
        &handle,
        json!({
            "ticks": 1000,
            "until": until("lower rom"),
            "gather": [{ "execute": 0, "to": 7 }, { "out": "&7F00", "mask": "&C000" }],
        }),
    );
    assert_eq!(
        timeless(&ran["gathered"]),
        [
            json!({ "execute": "&0000", "location": "lower rom &0000" }),
            json!({ "execute": "&0003", "location": "lower rom &0003" }),
            json!({
                "out": "&7F84", "value": "&84", "pc": "&0003", "pc_location": "lower rom &0003"
            }),
            json!({ "execute": "&0005", "location": "ram &0005" }),
            json!({ "execute": "&0000", "location": "ram &0000" }),
            json!({ "execute": "&0003", "location": "ram &0003" }),
            json!({ "out": "&7F80", "value": "&80", "pc": "&0003", "pc_location": "ram &0003" }),
            json!({ "execute": "&0005", "location": "lower rom &0005" }),
        ],
        "{ran}"
    );
    assert_eq!(
        timeless(&ran["matched"]),
        [json!({ "execute": "&0000", "location": "lower rom &0000" })]
    );
    let ran = session.run(&handle, json!({ "ticks": 1000, "until": until("ram") }));
    assert_eq!(
        timeless(&ran["matched"]),
        [json!({ "execute": "&0000", "location": "ram &0000" })]
    );
    let state = keep(&mut session, &handle);
    let ran = session.run(
        &handle,
        json!({
            "ticks": 1000,
            "until": [{
                "execute": "ram &0003",
                "when": { "address": "lower rom &0005", "bytes": "18 F9" },
                "capture": { "memory": [{ "address": "lower rom &0000", "length": 3 }] },
            }],
        }),
    );
    assert_eq!(
        timeless(&ran["matched"]),
        [json!({
            "execute": "&0003",
            "location": "ram &0003",
            "captured": { "memory": [{ "location": "lower rom &0000", "bytes": "01847F" }] },
        })],
        "{ran}"
    );
    restore(&mut session, &handle, &state);
    assert_eq!(
        session.refusal(
            "run",
            json!({ "handle": handle, "ticks": 1, "until": [{ "write": "lower rom &0010" }] })
        ),
        format!(
            "until[0]: {{\"write\":\"lower rom &0010\"}} watches lower rom, which a CPC's writes \
             pass through to the RAM beneath; give write a location in ram; {CONDITION_FORMS}"
        )
    );
    assert_eq!(
        session.inspect(&handle, "gate_array.lower_rom_enabled"),
        false
    );
    let ran = session.run(
        &handle,
        json!({ "ticks": 1000, "until": until("ram"), "count": [{ "execute": 0, "to": 7 }] }),
    );
    let counted = |address: &str, memory: &str, bytes: &str| {
        json!({
            "execute": address,
            "location": format!("{memory} {address}"),
            "bytes": bytes,
            "count": 1,
        })
    };
    assert_eq!(
        timeless(&ran["counted"]),
        [
            counted("&0000", "ram", "01807F"),
            counted("&0000", "lower rom", "01847F"),
            counted("&0003", "ram", "ED49"),
            counted("&0003", "lower rom", "ED49"),
            counted("&0005", "ram", "C30000"),
            counted("&0005", "lower rom", "18F9"),
        ],
        "{ran}"
    );
    let ran = session.run(
        &handle,
        json!({
            "ticks": 1000,
            "until": until("ram"),
            "count": [{ "out": "&7F00", "mask": "&C000" }],
            "count_by": "pc",
        }),
    );
    assert_eq!(
        timeless(&ran["counted"]),
        [
            json!({ "out": "&7F80", "pc": "&0003", "pc_location": "ram &0003", "count": 1 }),
            json!({
                "out": "&7F84", "pc": "&0003", "pc_location": "lower rom &0003", "count": 1
            }),
        ],
        "{ran}"
    );
}

// A step ends inside a chain of 200 DD prefixes in a 464's lower ROM, longer
// than the core waits for an instruction's end, and a run begun there still
// says the ROM held the instruction that reads at the chain's end.
#[test]
fn a_run_begun_inside_a_chain_of_prefixes_names_its_memory() {
    let program = [&[PREFIX_DD; 200][..], &[LD_A_FROM, 0x00, 0x90, JR, 0xFE]].concat();
    let roms = Roms::programmed("cpc464.rom", &program);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    let step = session.step(&handle, 1);
    assert_eq!(step["stopped"], "unsettled", "{step}");
    let ran = session.run(
        &handle,
        json!({ "ticks": 2000, "gather": [{ "read": "&9000" }] }),
    );
    let read = &ran["gathered"][0];
    let pc = read["pc"].as_str().expect("a pc");
    assert_eq!(
        (&read["pc_location"], read.get("location")),
        (&json!(format!("lower rom {pc}")), None),
        "{ran}"
    );
}

// A routine in a 6128's RAM at &8000 pages RAM configurations 4, 3 and 1 in
// by the PAL's MMR, and the ROMs by the Gate Array's RMR and the ROM number
// latch at &DFxx, and writes or reads under each, first calling a routine of
// the second 64K at &4000. Configuration 4 puts the second 64K's first block
// at &4000, 3 the base 64K's last, and 1 the second 64K's last at &C000
// ("Ram management", Kevin Thacker's cpctech,
// https://web.archive.org/web/20260511001355/https://cpctech.cpcwiki.de/docs/rampage.html):
// ram &10000, &C000 and &1C000. The upper ROM the latch selects answers a
// read at &C000: AMSDOS at 7, and at 5, where nothing is fitted, BASIC, ROM
// 0: "BASIC will be selected if an attempt is made to select a rom which is
// not connected" (cpctech's "Expansion ROM Selection",
// https://web.archive.org/web/20190604090025/http://cpctech.cpc-live.com/docs/exprom.html).
// Last it writes &C000 under configuration 0, the byte configuration 3 put at
// &4000, which a count then holds as one place with the write that went
// there first, beside the second 64K's byte at &4000. A 6128 can page any
// address, so every match gives its location.
#[test]
fn a_6128s_match_says_where_its_ram_and_its_roms_answer() {
    let roms = Roms::programmed("cpc6128.rom", &[0x11]);
    roms.write_at("cpc6128.rom", 0x4000, &[0xF0]);
    roms.write_at("amsdos.rom", 0, &[0x07]);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    session.set(&handle, json!({ "mmr": 0xC4 }));
    session.poke(
        &handle,
        json!("&4000"),
        &digit_pairs(&[LD_TO_A, 0x00, 0x90, RET]),
    );
    session.set(&handle, json!({ "mmr": 0xC1 }));
    session.poke(&handle, json!("&C000"), "3C");
    session.set(&handle, json!({ "mmr": 0xC0 }));
    let routine = [
        &[LD_BC, 0xC4, 0x7F, OUT_C_C[0], OUT_C_C[1], CALL, 0x00, 0x40][..],
        &[LD_A, 0xAB, LD_TO_A, 0x00, 0x40],
        &[LD_C, 0xC3, OUT_C_C[0], OUT_C_C[1], LD_TO_A, 0x00, 0x40],
        &[
            LD_C, 0xC1, OUT_C_C[0], OUT_C_C[1], LD_C, 0x8C, OUT_C_C[0], OUT_C_C[1],
        ],
        &[LD_A_FROM, 0x00, 0xC0],
        &[
            LD_C, 0x84, OUT_C_C[0], OUT_C_C[1], LD_BC, 0x07, 0xDF, OUT_C_C[0], OUT_C_C[1],
        ],
        &[
            LD_A_FROM, 0x00, 0xC0, LD_C, 0x05, OUT_C_C[0], OUT_C_C[1], LD_A_FROM, 0x00, 0xC0,
        ],
        &[
            LD_BC, 0x80, 0x7F, OUT_C_C[0], OUT_C_C[1], LD_A_FROM, 0x00, 0x00,
        ],
        &[LD_C, 0xC0, OUT_C_C[0], OUT_C_C[1], LD_TO_A, 0x00, 0xC0, RET],
    ]
    .concat();
    session.poke(&handle, json!("&8000"), &digit_pairs(&routine));
    let called = session.answer(
        "call",
        json!({
            "handle": handle,
            "address": "&8000",
            "values": { "cpu.sp": "&A000", "cpu.a": "&5A" },
            "gather": [
                { "execute": "&4000" },
                { "write": "&4000" },
                { "write": "&9000" },
                { "read": "&C000" },
                { "read": 0 },
            ],
            "count": [{ "write": "&4000" }, { "write": "&C000" }],
        }),
    );
    assert_eq!(called["stopped"], "returned", "{called}");
    let access = |kind: &str, address: &str, location: &str, value: &str, pc: &str| {
        json!({
            kind: address,
            "location": location,
            "value": value,
            "pc": pc,
            "pc_location": format!("ram {pc}"),
        })
    };
    assert_eq!(
        timeless(&called["gathered"]),
        [
            json!({ "execute": "&4000", "location": "ram &10000" }),
            json!({
                "write": "&9000", "location": "ram &9000", "value": "&5A", "pc": "&4000",
                "pc_location": "ram &10000"
            }),
            access("write", "&4000", "ram &10000", "&AB", "&800A"),
            access("write", "&4000", "ram &C000", "&AB", "&8011"),
            access("read", "&C000", "ram &1C000", "&3C", "&801C"),
            access("read", "&C000", "upper rom 7 &0000", "&07", "&8028"),
            access("read", "&C000", "upper rom 0 &0000", "&F0", "&802F"),
            access("read", "&0000", "lower rom &0000", "&11", "&8037"),
        ],
        "{called}"
    );
    assert_eq!(
        timeless(&called["counted"]),
        [
            json!({
                "write": "&4000", "location": "ram &C000", "pc": "&8011",
                "pc_location": "ram &8011", "count": 2
            }),
            json!({
                "write": "&4000", "location": "ram &10000", "pc": "&800A",
                "pc_location": "ram &800A", "count": 1
            }),
        ],
        "{called}"
    );
}

// A Spectrum's conditions match by location as by address: one on the RAM
// and one on the ROM, each over the whole of its memory, stop at the next
// instruction it holds. A 48K pages nothing, so a match gives no location,
// its address saying where.
#[test]
fn a_spectrums_conditions_tell_its_rom_from_its_ram() {
    let roms = Roms::programmed("spectrum48.rom", &[DI, JP, 0x00, 0x90]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.poke(&handle, json!("&9000"), &digit_pairs(&[JP, 0x01, 0x00]));
    let ran = session.run(
        &handle,
        json!({
            "ticks": 100,
            "until": [{ "execute": "ram &0000", "to": "ram &BFFF" }],
            "gather": [{ "execute": 0, "to": "&FFFF" }],
        }),
    );
    assert_eq!(timeless(&ran["matched"]), [json!({ "execute": "&9000" })]);
    assert_eq!(
        timeless(&ran["gathered"]),
        [json!({ "execute": "&0000" }), json!({ "execute": "&0001" })]
    );
    let ran = session.run(
        &handle,
        json!({ "ticks": 100, "until": [{ "execute": "rom &0000", "to": "rom &3FFF" }] }),
    );
    assert_eq!(timeless(&ran["matched"]), [json!({ "execute": "&0001" })]);
    let ran = session.run(
        &handle,
        json!({ "ticks": 100, "gather": [{ "write": "rom &0000", "to": "rom &3FFF" }] }),
    );
    assert_eq!(ran["stopped"], "ticks", "{ran}");
}

// A +2 writes &C123 with bank 0 paged in at &C000, pages bank 7 in through
// its bank register at &7FFD, whose bits 0 to 2 select "which RAM goes into
// the C000h to FFFFh slot" and bit 4 "whether ROM 0 (the editor ROM) or ROM
// 1 (the BASIC ROM) is paged into 0000h to 3FFFh" (the +2 manual, p. 147),
// writes &C123 again, then pages ROM 1 in and runs on in it. A condition by
// address matches both writes, each giving its location; one by location
// matches the write to bank 7 alone, and one on ROM 1 the first instruction
// ROM 1 holds. A guard and a capture read by location whatever is paged in,
// and the journal keeps the locations as given.
#[test]
fn a_plus2s_conditions_match_a_bank_by_location() {
    let program = [
        &[DI, LD_A, 0x11, LD_TO_A, 0x23, 0xC1, LD_BC, 0xFD, 0x7F][..],
        &[
            LD_A, 0x07, OUT_C_A[0], OUT_C_A[1], LD_A, 0x77, LD_TO_A, 0x23, 0xC1,
        ],
        &[LD_A, 0x17, OUT_C_A[0], OUT_C_A[1], HALT],
    ]
    .concat();
    let roms = Roms::programmed("spectrumplus2-0.rom", &program);
    roms.write_at("spectrumplus2-1.rom", 0x16, &[NOP, HALT]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrumplus2");
    let state = keep(&mut session, &handle);
    let guarded = json!([{
        "write": "ram &1C123",
        "when": { "address": "rom 1 &0016", "bytes": "00 76" },
        "capture": { "memory": [{ "address": "ram &0123" }, { "address": "rom 1 &0016", "length": 2 }] },
    }]);
    let ran = session.run(&handle, json!({ "ticks": 1000, "until": guarded }));
    assert_eq!(
        timeless(&ran["matched"]),
        [json!({
            "write": "&C123", "location": "ram &1C123", "value": "&77", "pc": "&000F",
            "pc_location": "rom 0 &000F",
            "captured": { "memory": [
                { "location": "ram &0123", "bytes": "11" },
                { "location": "rom 1 &0016", "bytes": "0076" },
            ] },
        })],
        "{ran}"
    );
    let journal = session.answer("journal", json!({ "handle": handle }));
    assert_eq!(
        journal["entries"][1]["arguments"]["until"],
        json!([{
            "write": "ram &1C123",
            "when": { "address": "rom 1 &0016", "bytes": "00 76" },
            "capture": { "memory": [
                { "address": "ram &0123", "length": 1 },
                { "address": "rom 1 &0016", "length": 2 },
            ] },
        }])
    );
    restore(&mut session, &handle, &state);
    let mut unmet = guarded.clone();
    unmet[0]["when"]["bytes"] = json!("76 00");
    let ran = session.run(&handle, json!({ "ticks": 1000, "until": unmet }));
    assert_eq!(
        (&ran["stopped"], ran.get("matched")),
        (&json!("halted"), None),
        "{ran}"
    );
    let write = |location: &str, value: &str, pc: &str| {
        json!({
            "write": "&C123", "location": location, "value": value, "pc": pc,
            "pc_location": format!("rom 0 {pc}"),
        })
    };
    for (gather, gathered) in [
        (
            json!({ "write": "&C123" }),
            vec![
                write("ram &0123", "&11", "&0003"),
                write("ram &1C123", "&77", "&000F"),
            ],
        ),
        (
            json!({ "write": "ram &1C123" }),
            vec![write("ram &1C123", "&77", "&000F")],
        ),
    ] {
        restore(&mut session, &handle, &state);
        let ran = session.run(&handle, json!({ "ticks": 1000, "gather": [gather] }));
        assert_eq!(timeless(&ran["gathered"]), gathered, "{gather}");
    }
    restore(&mut session, &handle, &state);
    let ran = session.run(
        &handle,
        json!({ "ticks": 1000, "count": [{ "write": "&C000", "to": "&FFFF" }] }),
    );
    assert_eq!(
        timeless(&ran["counted"]),
        [
            json!({
                "write": "&C123", "location": "ram &0123", "pc": "&0003",
                "pc_location": "rom 0 &0003", "count": 1
            }),
            json!({
                "write": "&C123", "location": "ram &1C123", "pc": "&000F",
                "pc_location": "rom 0 &000F", "count": 1
            }),
        ],
        "{ran}"
    );
    restore(&mut session, &handle, &state);
    let ran = session.run(
        &handle,
        json!({ "ticks": 1000, "until": [{ "execute": "rom 1 &0000", "to": "rom 1 &3FFF" }] }),
    );
    assert_eq!(
        timeless(&ran["matched"]),
        [json!({ "execute": "&0016", "location": "rom 1 &0016" })],
        "{ran}"
    );
    for (condition, refusal) in [
        (
            json!({ "write": "ram &1C123", "to": "&C200" }),
            "{\"write\":\"ram &1C123\",\"to\":\"&C200\"} runs from a location in ram to \
             \"&C200\"; give to as a location in ram too",
        ),
        (
            json!({ "write": "&C123", "to": "ram &1C200" }),
            "{\"write\":\"&C123\",\"to\":\"ram &1C200\"} runs from an address to a location; \
             give to as an address too, or both as locations in one memory",
        ),
        (
            json!({ "execute": "rom 1 &0010", "to": "rom 0 &0020" }),
            "{\"execute\":\"rom 1 &0010\",\"to\":\"rom 0 &0020\"} runs from a location in rom \
             1 to \"rom 0 &0020\"; give to as a location in rom 1 too",
        ),
        (
            json!({ "read": "ram &1C200", "to": "ram &1C100" }),
            "{\"read\":\"ram &1C200\",\"to\":\"ram &1C100\"} runs from ram &1C200 down to ram \
             &1C100; a range must run upward",
        ),
    ] {
        assert_eq!(
            session.refusal(
                "run",
                json!({ "handle": handle, "ticks": 1, "until": [condition] })
            ),
            format!("until[0]: {refusal}; {CONDITION_FORMS}")
        );
    }
}

// The stand-in firmware is zeros, NOPs from &0000 on, each beginning at an
// address of its own; interrupts are disabled at power-on. A NOP takes 4
// T-states (UM0080), and nothing holds the processor in a Spectrum's ROM.
#[test]
fn a_count_that_fills_stops_and_the_next_run_counts_on() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let counting = json!([{ "execute": 0, "to": "&3FFF" }]);
    for first in [0, 256] {
        let ran = session.run(&handle, json!({ "ticks": 2000, "count": counting }));
        assert_eq!(
            (&ran["stopped"], &ran["pc"]),
            (&json!("full"), &ampersand(first + 256)),
            "{ran}"
        );
        let expected: Vec<Value> = (first..first + 256)
            .map(|address| {
                json!({
                    "tick": 4 * u64::from(address),
                    "execute": ampersand(address),
                    "bytes": "00",
                    "count": 1,
                })
            })
            .collect();
        assert_eq!(ran["counted"], json!(expected));
    }
    let ran = session.run(&handle, json!({ "ticks": 4 }));
    assert!(ran.get("counted").is_none(), "{ran}");
}

// The lines of a file a run wrote, each a JSON object ending in a newline,
// split into the list it names first and the rest.
fn lines_of(path: &Path) -> Vec<(String, Value)> {
    let text = fs::read_to_string(path).expect("the file");
    assert!(text.is_empty() || text.ends_with('\n'), "{text:?}");
    text.lines()
        .map(|line| {
            let Value::Object(mut fields) = serde_json::from_str(line).expect("a JSON line") else {
                panic!("{line} is no object");
            };
            assert_eq!(fields.keys().next().map(String::as_str), Some("list"));
            let list = fields.shift_remove("list").unwrap();
            (
                list.as_str().expect("a list's name").to_owned(),
                Value::Object(fields),
            )
        })
        .collect()
}

// A gathering written to a file holds what a gathering carried through runs
// that fill lists over the same stretch, a match to a line, and the run
// writing it does not fill.
#[test]
fn a_gathering_written_to_a_file_is_the_stretch_gathered_through_runs_that_fill() {
    for (file, machine, port, port_address) in [
        (
            "cpc6128.rom",
            "cpc6128",
            json!({ "out": "&7F00", "mask": "&C000" }),
            0x7F00,
        ),
        (
            "spectrum48.rom",
            "spectrum48",
            json!({ "out": "&FE", "mask": "&01" }),
            0x00FE,
        ),
    ] {
        let roms = Roms::programmed(file, &passing(port_address));
        let mut session = Session::start(&roms);
        let conditions = json!([
            { "execute": 0, "to": "&3FFF" },
            { "read": "&9000", "to": "&90FF" },
            { "write": "&7F00", "to": "&90FF" },
            port,
        ]);
        let stretch = SPECTRUM_FRAME_TICKS;
        let carried = session.open(machine);
        let (mut tick, mut gathered) = (0, Vec::new());
        while tick < stretch {
            let ran = session.run(
                &carried,
                json!({ "ticks": stretch - tick, "gather": conditions }),
            );
            gathered.extend(ran["gathered"].as_array().unwrap().iter().cloned());
            tick = ran["tick"].as_u64().unwrap();
        }
        let filed = session.open(machine);
        let path = roms.0.join("gathered.jsonl");
        let ran = session.run(
            &filed,
            json!({ "ticks": stretch, "gather": conditions, "path": path }),
        );
        assert_eq!(
            (&ran["stopped"], &ran["tick"], ran.get("gathered")),
            (&json!("ticks"), &json!(tick), None),
            "{machine}: {ran}"
        );
        let lines = lines_of(&path);
        assert!(lines.iter().all(|(list, _)| list == "gather"), "{machine}");
        let entries: Vec<Value> = lines.into_iter().map(|(_, entry)| entry).collect();
        assert!(gathered.len() > 1000, "{machine}: {}", gathered.len());
        assert!(entries == gathered, "{machine}");
        assert_eq!(
            ran["written"],
            json!({
                "path": path,
                "sha256": sha256(&fs::read(&path).unwrap()),
                "gathered": gathered.len(),
            }),
            "{machine}"
        );
    }
}

// The stand-in firmware is NOPs, as for a count that fills, each at an
// address of its own, so a count written to a file holds a place for each
// of the thousand begun in 4000 ticks, far past the 256 at which an answer's
// fills, and the run runs the ticks it was asked.
#[test]
fn a_count_written_to_a_file_never_fills() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let path = roms.0.join("counted.jsonl");
    let ran = session.run(
        &handle,
        json!({ "ticks": 4000, "count": [{ "execute": 0, "to": "&3FFF" }], "path": path }),
    );
    assert_eq!(
        (&ran["stopped"], &ran["ticks"], ran.get("counted")),
        (&json!("ticks"), &json!(4000), None),
        "{ran}"
    );
    let expected: Vec<(String, Value)> = (0..1000)
        .map(|address| {
            let told = json!({
                "tick": 4 * u64::from(address),
                "execute": ampersand(address),
                "bytes": "00",
                "count": 1,
            });
            ("count".to_owned(), told)
        })
        .collect();
    assert!(lines_of(&path) == expected);
    assert_eq!(ran["written"]["counted"], 1000, "{ran}");
}

// A run that gathers and counts writes both lists to its one file, the
// matches gathered first and the places counted after, each as the answer of
// a twin given no path lists them, captures and all, and what until matched,
// the read of the 17th pass, stays in the answer; a gathering of the last
// matches that never comes to its most writes the same file.
#[test]
fn a_file_holds_what_gather_and_count_would_have_listed() {
    let roms = Roms::programmed("spectrum48.rom", &COUNTING_FROM_9000);
    let mut session = Session::start(&roms);
    let capture = json!({ "values": ["cpu.l"], "memory": [{ "address": "&9000", "length": 2 }] });
    let asked = json!({
        "ticks": 1000,
        "until": [{ "read": "&9010" }],
        "gather": [{ "write": "&9000", "to": "&FFFF", "capture": capture }],
        "count": [{ "execute": 0, "to": "&3FFF" }],
    });
    let twin = session.open("spectrum48");
    let listed = session.run(&twin, asked.clone());
    let mut written = Vec::new();
    for (last, file) in [(false, "first.jsonl"), (true, "last.jsonl")] {
        let handle = session.open("spectrum48");
        let path = roms.0.join(file);
        let mut arguments = asked.clone();
        arguments["path"] = json!(path);
        arguments["gather_last"] = json!(last);
        let ran = session.run(&handle, arguments);
        assert_eq!(
            (&ran["stopped"], &ran["matched"]),
            (&json!("matched"), &listed["matched"]),
            "{ran}"
        );
        let gathered = listed["gathered"].as_array().unwrap();
        let counted = listed["counted"].as_array().unwrap();
        assert_eq!(
            (&ran["written"]["gathered"], &ran["written"]["counted"]),
            (&json!(gathered.len()), &json!(counted.len())),
            "{ran}"
        );
        let lists: Vec<(String, Value)> = gathered
            .iter()
            .map(|entry| ("gather".to_owned(), entry.clone()))
            .chain(
                counted
                    .iter()
                    .map(|entry| ("count".to_owned(), entry.clone())),
            )
            .collect();
        assert_eq!(lines_of(&path), lists);
        written.push(fs::read(&path).unwrap());
    }
    assert!(written[0] == written[1]);
}

// What a count by range answers, folded from the places a count by address
// lists, in their order: a place joins a range of its kind where its bytes
// begin inside the range's or right after them, the processor reaching it at
// an address the same distance from its offset in its memory as the range's
// first place is. An instruction's bytes are those it first ran with, which
// the programs folded here fetch from one memory each, and on a 48K, whose
// places give no location, they keep to the ROM or the RAM.
fn ranges_of(places: &[Value]) -> Vec<Value> {
    let every_kind = ["execute", "read", "write", "in", "out", "psg", "crtc"];
    let kind = |place: &Value| {
        *every_kind
            .iter()
            .find(|kind| place.get(**kind).is_some())
            .expect("a kind")
    };
    let number = |place: &Value| {
        let given = &place[kind(place)];
        given.as_u64().unwrap_or_else(|| after_ampersand(given, 4))
    };
    let apart = |place: &Value| {
        let (memory, offset) = place
            .get("location")
            .map_or((None, number(place)), |location| {
                let (memory, offset) = location.as_str().unwrap().rsplit_once(" &").unwrap();
                (
                    Some(memory.to_owned()),
                    u64::from_str_radix(offset, 16).unwrap(),
                )
            });
        (kind(place), memory, offset as i64 - number(place) as i64)
    };
    let mut order: Vec<usize> = (0..places.len()).collect();
    order.sort_by_key(|index| (apart(&places[*index]), number(&places[*index])));
    let mut ranges: Vec<(usize, u64, u64, u64, u64)> = Vec::new();
    for index in order {
        let place = &places[index];
        let (begins, count) = (number(place), place["count"].as_u64().unwrap());
        let covered = place
            .get("bytes")
            .map_or(1, |bytes| bytes.as_str().unwrap().len() as u64 / 2);
        match ranges.last_mut() {
            Some((first, last, end, held, matched))
                if apart(&places[*first]) == apart(place) && begins <= *end =>
            {
                *last = begins;
                *end = (*end).max(begins + covered);
                *held += 1;
                *matched += count;
            }
            _ => ranges.push((index, begins, begins + covered, 1, count)),
        }
    }
    ranges.sort();
    ranges
        .into_iter()
        .map(|(first, last, _, held, matched)| {
            let place = &places[first];
            let mut range = json!({ kind(place): place[kind(place)] });
            range["to"] = if place[kind(place)].is_u64() {
                json!(last)
            } else {
                ampersand(u16::try_from(last).unwrap())
            };
            if let Some(location) = place.get("location") {
                range["location"] = location.clone();
            }
            range["places"] = json!(held);
            range["count"] = json!(matched);
            range
        })
        .collect()
}

// A machine counting over a stretch by address to a file, which never fills,
// and its twin counting over the same ticks by range see the same places: the
// first's, folded, are the twin's ranges, which a third writes to a file as
// the answer lists them. The stretches run the program that walks 256 bytes
// on either machine, and on a 6128 the one that sets up its screen through
// the 6845 and the Gate Array, then counts in both its 64Ks.
#[test]
fn counting_by_range_folds_what_counting_by_address_lists() {
    let memory = json!([
        { "execute": 0, "to": "&FFFF" },
        { "read": 0, "to": "&FFFF" },
        { "write": 0, "to": "&FFFF" },
        { "out": 0, "mask": 0 },
    ]);
    let mut chips = memory.clone();
    chips
        .as_array_mut()
        .unwrap()
        .push(json!({ "crtc": 0, "to": 31 }));
    for (file, machine, program, conditions) in [
        ("spectrum48.rom", "spectrum48", passing(0x00FE), &memory),
        ("cpc6128.rom", "cpc6128", passing(0x7F00), &memory),
        (
            "cpc6128.rom",
            "cpc6128",
            cpc_counting_in_both_64ks(),
            &chips,
        ),
    ] {
        let roms = Roms::programmed(file, &program);
        let mut session = Session::start(&roms);
        let stretch = 3 * SPECTRUM_FRAME_TICKS;
        let path = roms.0.join("places.jsonl");
        let handle = session.open(machine);
        session.run(
            &handle,
            json!({ "ticks": stretch, "count": conditions, "path": path }),
        );
        let places: Vec<Value> = lines_of(&path)
            .into_iter()
            .map(|(_, place)| place)
            .collect();
        let ranges = ranges_of(&places);
        assert!(
            ranges.len() > 4 && ranges.len() * 4 < places.len() && ranges.len() <= 256,
            "{machine}: {} ranges of {} places",
            ranges.len(),
            places.len()
        );
        let twin = session.open(machine);
        let ranged = session.run(
            &twin,
            json!({ "ticks": stretch, "count": conditions, "count_by": "range" }),
        );
        assert_eq!(
            (&ranged["stopped"], ranged.get("counted")),
            (&json!("ticks"), None),
            "{machine}: {ranged}"
        );
        assert_eq!(ranged["ranges"], json!(ranges), "{machine}");
        assert_eq!(ranged["ranges_counted"], ranges.len(), "{machine}");
        let path = roms.0.join("ranges.jsonl");
        let filed = session.open(machine);
        let ranged = session.run(
            &filed,
            json!({ "ticks": stretch, "count": conditions, "count_by": "range", "path": path }),
        );
        assert_eq!(ranged["written"]["counted"], ranges.len(), "{machine}");
        let lines: Vec<(String, Value)> = ranges
            .into_iter()
            .map(|range| ("count".to_owned(), range))
            .collect();
        assert_eq!(lines_of(&path), lines, "{machine}");
    }
}

// Instructions laid one after another make a range, and one the processor
// jumps over ends it: JR's operand is the distance from the address after it
// (UM0080), so JR at &001F goes over the two bytes at &0021. LD DE,nn holds
// nn after its opcode, low byte first, so CALL &0027 runs the RET at &0027,
// the low byte of the operand of LD DE,&00C9 at &0026, which runs whole once
// the RET returns to it: the RET begins inside its bytes and ends before they
// do, and both are of the range. A chain of DD prefixes is one instruction,
// since "no interrupts are accepted during the execution of these sequences"
// ("The Undocumented Z80 Documented", Sean Young, 5.5), of which a count
// keeps the first four bytes: the chain at &0029 follows on from LD DE,nn,
// and the HALT at &0030 begins past the bytes counted for the chain, a range
// of its own. Each of LDIR's sixteen repetitions begins the instruction again
// (UM0080), reading sixteen bytes on from &3FF8, eight of them in "the 16K
// ROM which occupies the lowest part of the address space", and eight in the
// RAM after it (comp.sys.sinclair FAQ, 16K/48K reference,
// https://worldofspectrum.org/faq/reference/48kreference.htm), and writing
// sixteen on from &A000; LD A,(nn) reads &4009, past the gap at &4008, and
// RET the two bytes CALL pushed below &8000. OUT (C),A writes the port BC
// holds, &1234, then &1235, and IN A,(C) reads &1235, then &1234.
#[test]
fn a_range_is_the_places_whose_bytes_follow_on() {
    let program = [
        &[DI, LD_SP, 0x00, 0x80, LD_HL, 0xF8, 0x3F, LD_DE, 0x00, 0xA0][..],
        &[LD_BC, 0x10, 0x00],
        &LDIR,
        &[LD_A_FROM, 0x09, 0x40, LD_BC, 0x34, 0x12],
        &OUT_C_A,
        &[INC_BC],
        &OUT_C_A,
        &IN_A_C,
        &[DEC_BC],
        &IN_A_C,
        &[JR, 0x02, NOP, NOP, CALL, 0x27, 0x00, LD_DE, RET, 0x00],
        &[
            PREFIX_DD, PREFIX_DD, PREFIX_DD, PREFIX_DD, LD_HL, 0x34, 0x12, HALT,
        ],
    ]
    .concat();
    let roms = Roms::programmed("spectrum48.rom", &program);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let ran = session.run(
        &handle,
        json!({
            "ticks": 1000,
            "count": [
                { "execute": 0, "to": "&3FFF" },
                { "read": 0, "to": "&FFFF" },
                { "write": "&A000", "to": "&FFFF" },
                { "in": 0, "mask": 0 },
                { "out": 0, "mask": 0 },
            ],
            "count_by": "range",
        }),
    );
    assert_eq!(ran["stopped"], "halted", "{ran}");
    assert_eq!(
        ran["ranges"],
        json!([
            { "execute": "&0000", "to": "&001F", "places": 15, "count": 30 },
            { "execute": "&0023", "to": "&0029", "places": 4, "count": 4 },
            { "execute": "&0030", "to": "&0030", "places": 1, "count": 1 },
            { "read": "&3FF8", "to": "&3FFF", "places": 8, "count": 8 },
            { "read": "&4000", "to": "&4007", "places": 8, "count": 8 },
            { "read": "&4009", "to": "&4009", "places": 1, "count": 1 },
            { "read": "&7FFE", "to": "&7FFF", "places": 2, "count": 2 },
            { "write": "&A000", "to": "&A00F", "places": 16, "count": 16 },
            { "in": "&1234", "to": "&1235", "places": 2, "count": 2 },
            { "out": "&1234", "to": "&1235", "places": 2, "count": 2 },
        ]),
        "{ran}"
    );
    assert_eq!(ran["ranges_counted"], 10, "{ran}");
}

// An instruction covers only the bytes the processor fetched one after
// another from the memory holding its first. RAM configuration 4 puts the
// second 64K's block 0 at &4000, and configuration 0 the first 64K's blocks
// 0 to 3 ("Ram management", cpctech,
// https://web.archive.org/web/20260511001355/https://cpctech.cpcwiki.de/docs/rampage.html),
// so in configuration 4 LD HL,nn at &3FFF fetches its opcode from the first
// 64K and nn, which follows it (UM0080), from the second, where the program
// runs on and selects configuration 0. Its JP to &4001 then runs the HALT
// there from the first 64K, whose &4000 never runs, so the HALT is a range of
// its own. A count by address still keeps all three bytes of LD HL,nn.
#[test]
fn an_instruction_covers_the_bytes_its_own_memory_held() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let mut stood_up = || {
        let handle = session.open("cpc6128");
        session.set(&handle, json!({ "mmr": 0xC4 }));
        session.poke(&handle, json!("&4000"), "34 12 01 C0 7F ED 49");
        session.set(&handle, json!({ "mmr": 0xC0 }));
        session.poke(&handle, json!("&3FFF"), "21");
        session.poke(&handle, json!("&4001"), "76");
        session.poke(&handle, json!("&4007"), "C30140");
        session.set(
            &handle,
            json!({ "mmr": 0xC4, "gate_array.lower_rom_enabled": false, "cpu.pc": 0x3FFF }),
        );
        handle
    };
    let ranged = stood_up();
    let counted = stood_up();
    let count = json!([{ "execute": 0, "to": "&FFFF" }]);
    let ran = session.run(
        &ranged,
        json!({ "ticks": 200, "count": count, "count_by": "range" }),
    );
    assert_eq!(ran["stopped"], "halted", "{ran}");
    assert_eq!(
        ran["ranges"],
        json!([
            { "execute": "&3FFF", "to": "&3FFF", "location": "ram &3FFF", "places": 1, "count": 1 },
            { "execute": "&4001", "to": "&4001", "location": "ram &4001", "places": 1, "count": 1 },
            { "execute": "&4002", "to": "&4005", "location": "ram &10002", "places": 2, "count": 2 },
            { "execute": "&4007", "to": "&4007", "location": "ram &4007", "places": 1, "count": 1 },
        ]),
        "{ran}"
    );
    let ran = session.run(&counted, json!({ "ticks": 200, "count": count }));
    assert_eq!(ran["counted"][0]["bytes"], "213412", "{ran}");
}

// Registers follow one another by number. The routine at &0100 is the
// .write_to_psg of "AY-3-8912 PSG" (Kevin Thacker's cpctech,
// https://web.archive.org/web/20220626135348/https://cpctech.cpcwiki.de/docs/psg.html),
// the register in C and the byte in A, after the page's %10000010, "Port A
// output, Port B input, Port C output", and writes the PSG's registers 0, 1
// and 7; the 6845's are selected through &BCxx and written through &BDxx
// ("CRTC", cpctech,
// https://web.archive.org/web/20220626145908id_/https://cpctech.cpcwiki.de/docs/crtcnew.html),
// 12, 13 and 1.
#[test]
fn registers_follow_one_another_by_number() {
    let mut program = vec![
        DI, LD_SP, 0x00, 0xC0, LD_BC, 0x82, 0xF7, OUT_C_C[0], OUT_C_C[1],
    ];
    for (register, value) in [(0, 0x11), (1, 0x02), (7, 0x3E)] {
        program.extend([LD_C, register, LD_A, value, CALL, 0x00, 0x01]);
    }
    for (register, value) in [(12, 0x30), (13, 0x00), (1, 0x28)] {
        program.extend([LD_BC, register, 0xBC, OUT_C_C[0], OUT_C_C[1]]);
        program.extend([LD_BC, value, 0xBD, OUT_C_C[0], OUT_C_C[1]]);
    }
    program.push(HALT);
    let roms = Roms::programmed("cpc6128.rom", &program);
    roms.write_at("cpc6128.rom", 0x100, &WRITE_TO_PSG);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    let ran = session.run(
        &handle,
        json!({
            "ticks": 2000,
            "count": [{ "psg": 0, "to": 15 }, { "crtc": 0, "to": 31 }],
            "count_by": "range",
        }),
    );
    assert_eq!(ran["stopped"], "halted", "{ran}");
    assert_eq!(
        ran["ranges"],
        json!([
            { "psg": 0, "to": 1, "places": 2, "count": 2 },
            { "psg": 7, "to": 7, "places": 1, "count": 1 },
            { "crtc": 1, "to": 1, "places": 1, "count": 1 },
            { "crtc": 12, "to": 13, "places": 2, "count": 2 },
        ]),
        "{ran}"
    );
}

// A range keeps to the memory that holds it. While a 6128's lower ROM is
// enabled, "all CPU read operations where the ROM is paged will, fortunatly,
// read the ROM" ("The Gate Array", Grim,
// https://web.archive.org/web/20260710174425/https://www.grimware.org/doku.php/documentations/devices/gatearray),
// so LDIR from &3FF8 reads eight bytes of the ROM, then eight of the RAM from
// &4000. RAM configuration 4 puts the second 64K's block 0 at &4000, among
// the first 64K's blocks 0, 2 and 3 ("Ram management", cpctech,
// https://web.archive.org/web/20260511001355/https://cpctech.cpcwiki.de/docs/rampage.html),
// so LDIR from &7FF8 reads the last eight bytes of that block, at &13FF8 in
// the RAM, then eight of the first 64K's from &8000, and LDIR from &4000 the
// block's first eight, at &10000, which the first 64K's eight at &4000 stay
// apart from. Configuration 5 puts the second 64K's block 1 there instead,
// whose first eight bytes, at &14000, follow block 0's last in the RAM, but
// not at the addresses the processor reads them at.
#[test]
fn a_range_keeps_to_the_memory_that_holds_it() {
    let program = [
        &[DI, LD_HL, 0xF8, 0x3F, LD_DE, 0x00, 0x90, LD_BC, 0x10, 0x00][..],
        &LDIR,
        &[LD_BC, 0xC4, 0x7F],
        &OUT_C_C,
        &[LD_HL, 0xF8, 0x7F, LD_DE, 0x00, 0x91, LD_BC, 0x10, 0x00],
        &LDIR,
        &[LD_HL, 0x00, 0x40, LD_DE, 0x00, 0x92, LD_BC, 0x08, 0x00],
        &LDIR,
        &[LD_BC, 0xC5, 0x7F],
        &OUT_C_C,
        &[LD_HL, 0x00, 0x40, LD_DE, 0x00, 0x93, LD_BC, 0x08, 0x00],
        &LDIR,
        &[HALT],
    ]
    .concat();
    let roms = Roms::programmed("cpc6128.rom", &program);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    let ran = session.run(
        &handle,
        json!({
            "ticks": 2000,
            "count": [{ "read": 0, "to": "&FFFF" }, { "write": 0, "to": "&FFFF" }],
            "count_by": "range",
        }),
    );
    assert_eq!(ran["stopped"], "halted", "{ran}");
    assert_eq!(
        ran["ranges"],
        json!([
            { "read": "&3FF8", "to": "&3FFF", "location": "lower rom &3FF8", "places": 8, "count": 8 },
            { "read": "&4000", "to": "&4007", "location": "ram &4000", "places": 8, "count": 8 },
            { "read": "&4000", "to": "&4007", "location": "ram &10000", "places": 8, "count": 8 },
            { "read": "&4000", "to": "&4007", "location": "ram &14000", "places": 8, "count": 8 },
            { "read": "&7FF8", "to": "&7FFF", "location": "ram &13FF8", "places": 8, "count": 8 },
            { "read": "&8000", "to": "&8007", "location": "ram &8000", "places": 8, "count": 8 },
            { "write": "&9000", "to": "&900F", "location": "ram &9000", "places": 16, "count": 16 },
            { "write": "&9100", "to": "&910F", "location": "ram &9100", "places": 16, "count": 16 },
            { "write": "&9200", "to": "&9207", "location": "ram &9200", "places": 8, "count": 8 },
            { "write": "&9300", "to": "&9307", "location": "ram &9300", "places": 8, "count": 8 },
        ]),
        "{ran}"
    );
}

// The program writes every other byte from &9000, three hundred of them, then
// halts. Counted by range, the places never stop the run, which halts, and
// its answer lists the first 256 ranges of the three hundred, the last at
// &91FE; a file takes them all. Counted by address, the run stops at the
// 256th place.
#[test]
fn a_count_by_range_runs_on_and_lists_its_first_256_ranges() {
    let program = [
        DI, LD_HL, 0x00, 0x90, LD_BC, 0x2C, 0x01, LD_AT_HL_A, INC_HL, INC_HL, DEC_BC, LD_A_B, OR_C,
        JR_NZ, 0xF8, HALT,
    ];
    let roms = Roms::programmed("spectrum48.rom", &program);
    let mut session = Session::start(&roms);
    let writes = json!([{ "write": "&9000", "to": "&9FFF" }]);
    let range = |address: u16| json!({ "write": ampersand(address), "to": ampersand(address), "places": 1, "count": 1 });
    let all: Vec<Value> = (0..300).map(|index| range(0x9000 + 2 * index)).collect();
    let handle = session.open("spectrum48");
    let ran = session.run(
        &handle,
        json!({ "ticks": 20000, "count": writes, "count_by": "range" }),
    );
    assert_eq!(
        (&ran["stopped"], &ran["ranges_counted"]),
        (&json!("halted"), &json!(300)),
        "{ran}"
    );
    assert_eq!(ran["ranges"], json!(all[..256]), "{ran}");
    let path = roms.0.join("ranges.jsonl");
    let handle = session.open("spectrum48");
    let ran = session.run(
        &handle,
        json!({ "ticks": 20000, "count": writes, "count_by": "range", "path": path }),
    );
    assert_eq!(
        (&ran["stopped"], &ran["written"]["counted"]),
        (&json!("halted"), &json!(300)),
        "{ran}"
    );
    assert_eq!((ran.get("ranges"), ran.get("ranges_counted")), (None, None));
    let lines: Vec<(String, Value)> = all
        .into_iter()
        .map(|range| ("count".to_owned(), range))
        .collect();
    assert_eq!(lines_of(&path), lines);
    let handle = session.open("spectrum48");
    let ran = session.run(&handle, json!({ "ticks": 20000, "count": writes }));
    assert_eq!(ran["stopped"], "full", "{ran}");
}

// A file is made only where none is, and a request whose file cannot be made
// is refused before the machine moves, its journal as it was; a call refused
// takes the file made for it away again. A relative path is taken from the
// server's working directory, and the answer and the journal name the file
// by its absolute path and its hash.
#[test]
fn a_run_writes_its_file_only_where_none_is_and_the_journal_names_it() {
    let roms = Roms::all();
    roms.write_at("spectrum48.rom", 0x3000, &[INC_A, RET]);
    let taken = roms.write("taken.jsonl", b"kept");
    let directory = roms.working_directory_of_a_server_beside();
    let mut session = Session::beside(&roms);
    let handle = session.open("spectrum48");
    let counting = json!([{ "execute": 0, "to": "&3FFF" }]);
    let run =
        |path: &str| json!({ "handle": handle, "ticks": 400, "count": counting, "path": path });
    assert_eq!(
        session.refusal("run", run("taken.jsonl")),
        format!(
            "{} already exists, and files are never overwritten; give a path that names nothing \
             yet",
            directory.join("taken.jsonl").display()
        )
    );
    assert_eq!(fs::read(&taken).unwrap(), b"kept");
    let refused = session.refusal("run", run("nowhere/counted.jsonl"));
    assert!(
        refused.starts_with(&format!(
            "cannot write {}: ",
            directory.join("nowhere").join("counted.jsonl").display()
        )),
        "{refused}"
    );
    assert_eq!(
        session.refusal(
            "run",
            json!({ "handle": handle, "ticks": 400, "path": "counted.jsonl" })
        ),
        "path is given without gather or count; give gather or count, or leave path out"
    );
    session.refusal(
        "call",
        json!({
            "handle": handle,
            "address": "&3000",
            "values": { "cpu.sp": 2 },
            "count": counting,
            "path": "called.jsonl",
        }),
    );
    assert!(!directory.join("called.jsonl").exists());
    let journal = session.answer("journal", json!({ "handle": handle }));
    assert_eq!(journal["count"], 1, "{journal}");
    let ran = session.answer("run", run("counted.jsonl"));
    let counted = directory.join("counted.jsonl");
    let file = json!({ "path": counted, "sha256": sha256(&fs::read(&counted).unwrap()) });
    assert_eq!(
        ran["written"],
        json!({ "path": counted, "sha256": file["sha256"], "counted": 100 }),
        "{ran}"
    );
    let called = session.answer(
        "call",
        json!({
            "handle": handle,
            "address": "&3000",
            "values": { "cpu.sp": "&9000" },
            "count": counting,
            "path": "called.jsonl",
        }),
    );
    assert_eq!(called["stopped"], "returned", "{called}");
    let call_file = directory.join("called.jsonl");
    assert_eq!(
        lines_of(&call_file)
            .iter()
            .map(|(list, told)| (list.as_str(), told["execute"].as_str().unwrap()))
            .collect::<Vec<_>>(),
        [("count", "&3000"), ("count", "&3001")]
    );
    let journal = session.answer("journal", json!({ "handle": handle }));
    assert_eq!(
        journal["entries"][1],
        json!({
            "tick": 0,
            "tool": "run",
            "arguments": {
                "ticks": 400,
                "count": [{ "execute": "&0000", "to": "&3FFF" }],
                "path": counted,
            },
            "written": file,
        })
    );
    assert_eq!(
        journal["entries"][2]["written"],
        json!({ "path": call_file, "sha256": sha256(&fs::read(&call_file).unwrap()) })
    );
}

// A server whose files can hold no more than four blocks, as a full disc
// would stop them. ulimit's -f sets "the file size limit(s) in units of 512
// bytes. [RLIMIT_FSIZE]"; a trap whose action is "" has the shell "ignore
// each specified condition"; "signals set to be ignored (SIG_IGN) by the
// calling process image shall be set to be ignored by the new process image"
// of exec; and past RLIMIT_FSIZE, "if the thread is blocking, or the process
// is catching or ignoring SIGXFSZ, the operation shall fail with an [EFBIG]
// error" (POSIX.1-2024: ulimit, trap in the Shell Command Language, exec,
// getrlimit; https://pubs.opengroup.org/onlinepubs/9799919799/).
#[cfg(unix)]
fn held_to_four_blocks(roms: &Roms) -> Session {
    Session::spawned(
        Command::new("sh")
            .arg("-c")
            .arg("trap '' XFSZ; ulimit -f 4; exec \"$0\" --roms \"$1\"")
            .arg(env!("CARGO_BIN_EXE_colophon-mcp"))
            .arg(&roms.0),
    )
}

// A file that cannot be written whole is taken away, and the request,
// which cannot be taken back, is journaled without it, and the refusal says
// how far it ran and where the machine stands: after the thousand NOPs of
// 4000 ticks, and after a call of a thousand more and a RET, 10 T-states
// (UM0080), which returns there.
#[test]
#[cfg(unix)]
fn a_request_whose_file_cannot_be_written_stands_and_says_where() {
    let roms = Roms::all();
    roms.write_at("spectrum48.rom", 0x23E8, &[RET]);
    let mut session = held_to_four_blocks(&roms);
    let handle = session.open("spectrum48");
    let refused = |session: &mut Session, tool: &str, arguments: Value| {
        let path = roms.0.join(format!("{tool}.jsonl"));
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        arguments["count"] = json!([{ "execute": 0, "to": "&FFFF" }]);
        arguments["path"] = json!(path);
        let refused = session.refusal(tool, arguments);
        assert!(!path.exists());
        let begun = format!("cannot write {}: ", path.display());
        assert!(refused.starts_with(&begun), "{refused}");
        refused
    };
    let ran = refused(&mut session, "run", json!({ "ticks": 4000 }));
    assert!(
        ran.ends_with(
            "; the partial file has been removed. The run still happened: it ran 4000 \
             ticks, and the machine is at tick 4000 with its program counter at &03E8, the \
             request in its journal. To get the file, make the request again, from a state kept \
             before it or from the journal's earlier requests, with a path the file system can \
             take"
        ),
        "{ran}"
    );
    let called = refused(
        &mut session,
        "call",
        json!({ "address": "&2000", "values": { "cpu.sp": "&9000" } }),
    );
    assert!(
        called.contains(
            "The run still happened: it ran 4010 ticks, and the machine is at tick 8010 with \
             its program counter at &03E8"
        ),
        "{called}"
    );
    let journal = session.answer("journal", json!({ "handle": handle }));
    let entries: Vec<(&Value, &Value, Option<&Value>)> = journal["entries"].as_array().unwrap()
        [1..]
        .iter()
        .map(|entry| {
            (
                &entry["tool"],
                &entry["arguments"]["path"],
                entry.get("written"),
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            (&json!("run"), &json!(roms.0.join("run.jsonl")), None),
            (&json!("call"), &json!(roms.0.join("call.jsonl")), None),
        ]
    );
}

fn sha256(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

// A Spectrum's keyboard, read by a program the test writes: port &7FFE's
// half-row, then &FDFE's, each into a byte of its own, again and again. "A
// zero on one of these lines selects a particular half-row of five keys",
// 0x7ffe's "SPACE, SYM SHFT, M, N, B" and 0xfdfe's "A, S, D, F, G", and "a
// zero in one of the five lowest bits means that the corresponding key is
// pressed" (comp.sys.sinclair FAQ, 16K/48K reference,
// https://worldofspectrum.org/faq/reference/48kreference.htm).
const READING_TWO_HALF_ROWS: [u8; 17] = [
    DI, LD_A, 0x7F, IN_A_N, 0xFE, LD_TO_A, 0x00, 0x80, LD_A, 0xFD, IN_A_N, 0xFE, LD_TO_A, 0x01,
    0x80, JR, 0xF0,
];

fn half_rows(session: &mut Session, handle: &str, at: u16) -> (u8, u8) {
    let bytes = bytes_of(&session.peek(handle, json!(at), 2));
    (bytes[0] & 0x1F, bytes[1] & 0x1F)
}

#[test]
fn keys_are_held_down_through_a_run_and_let_go_at_its_end() {
    let roms = Roms::programmed("spectrum48.rom", &READING_TWO_HALF_ROWS);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "ticks": 1000, "keys": ["SPACE", "A"] }));
    assert_eq!(half_rows(&mut session, &handle, 0x8000), (0x1E, 0x1E));
    session.run(&handle, json!({ "ticks": 1000 }));
    assert_eq!(half_rows(&mut session, &handle, 0x8000), (0x1F, 0x1F));
    session.run(
        &handle,
        json!({ "ticks": 1000, "keys": ["SPACE", "SYM", "M", "N", "B"] }),
    );
    assert_eq!(half_rows(&mut session, &handle, 0x8000), (0x00, 0x1F));
    // A key the keyboard holds already, as set wrote it, is held on top of
    // and held still once the run is done.
    session.set(&handle, json!({ "keyboard.lines[7]": 0xFD }));
    session.run(&handle, json!({ "ticks": 1000, "keys": ["SPACE"] }));
    assert_eq!(half_rows(&mut session, &handle, 0x8000), (0x1C, 0x1F));
    session.run(&handle, json!({ "ticks": 1000 }));
    assert_eq!(half_rows(&mut session, &handle, 0x8000), (0x1D, 0x1F));
    assert_eq!(session.inspect(&handle, "keyboard.lines[7]"), 0xFD);
}

#[test]
fn a_key_neither_named_nor_numbered_is_refused_with_the_keys_there_are() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let cpc = session.open("cpc6128");
    let refused = session.refusal(
        "run",
        json!({ "handle": cpc, "ticks": 100, "keys": ["SPACE", "FIRE"] }),
    );
    assert!(
        refused.starts_with(
            "a cpc6128 has no key \"FIRE\"; give a key's name, or its number from 0 to 79 \
             as the firmware numbers it"
        ),
        "{refused}"
    );
    assert!(
        refused.contains("47 SPACE") && refused.contains("76 (FIRE 2)"),
        "{refused}"
    );
    let refused = session.refusal("run", json!({ "handle": cpc, "ticks": 100, "keys": [80] }));
    assert!(refused.starts_with("a cpc6128 has no key 80;"), "{refused}");
    let spectrum = session.open("spectrum48");
    let refused = session.refusal(
        "run",
        json!({ "handle": spectrum, "ticks": 100, "keys": [56] }),
    );
    assert!(
        refused.starts_with("a spectrum48 has no key 56; give a key's name: CAPS, Z, X, C, V, A"),
        "{refused}"
    );
    for handle in [cpc, spectrum] {
        let ran = session.run(&handle, json!({ "ticks": 1 }));
        assert_eq!(ran["tick"], ran["ticks"], "{handle} ran before");
    }
}

// Three half-rows logged once a frame, a byte each: 0xfefe's "SHIFT, Z, X,
// C, V", 0xdffe's "P, O, I, U, Y" and 0x7ffe's (16K/48K reference). The ULA's
// interrupt, in mode 1, wakes the program from HALT at the start of each
// frame, and the restart at &0038, which the test writes, enables
// interrupts again and returns.
const LOGGING_THREE_HALF_ROWS: [u8; 31] = [
    DI, LD_SP, 0x00, 0xFF, IM_1[0], IM_1[1], LD_HL, 0x00, 0x80, EI, HALT, LD_A, 0xFE, IN_A_N, 0xFE,
    LD_AT_HL_A, INC_HL, LD_A, 0xDF, IN_A_N, 0xFE, LD_AT_HL_A, INC_HL, LD_A, 0x7F, IN_A_N, 0xFE,
    LD_AT_HL_A, INC_HL, JR, 0xEB,
];

// A double quote is P with SYM SHFT, for the ROM's "(e) Symbol code. Letter
// keys and symbol shift." gives P, its sixteenth letter, &22, and a capital
// P is P with CAPS SHIFT, for "(a) The main key table - L mode and CAPS
// SHIFT." holds the letters as capitals (The Complete Spectrum ROM
// Disassembly, https://skoolkid.github.io/rom/asm/0205.html). The command
// line holds a key for 3 frames and lets it go for 6
// (keys_are_held_and_let_go_as_the_command_line_types holds the server to
// its source). M, held by set beforehand, stays held throughout.
#[test]
fn a_typed_key_is_held_and_let_go_for_the_frames_the_command_line_takes() {
    let roms = Roms::programmed("spectrum48.rom", &LOGGING_THREE_HALF_ROWS);
    roms.write_at("spectrum48.rom", 0x38, &[EI, RET]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "frames": 1 }));
    let cpu = session.inspect(&handle, "cpu");
    let from =
        u16::try_from(cpu["h"].as_u64().unwrap() * 256 + cpu["l"].as_u64().unwrap()).unwrap();
    session.set(&handle, json!({ "keyboard.lines[7]": 0xFB }));
    let typed = session.answer("type", json!({ "handle": handle, "text": "\"P" }));
    assert_eq!(typed["stopped"], "typed", "{typed}");
    let logged: Vec<Vec<u8>> = bytes_of(&session.peek(&handle, json!(from), 3 * 19))
        .chunks(3)
        .map(|frame| frame.iter().map(|half_row| half_row & 0x1F).collect())
        .collect();
    let frames = |count: usize, half_rows: [u8; 3]| vec![half_rows.to_vec(); count];
    assert_eq!(
        logged,
        [
            frames(3, [0x1F, 0x1E, 0x19]),
            frames(6, [0x1F, 0x1F, 0x1B]),
            frames(3, [0x1E, 0x1E, 0x1B]),
            frames(6, [0x1F, 0x1F, 0x1B]),
            frames(1, [0, 0, 0]),
        ]
        .concat()
    );
    assert_eq!(session.inspect(&handle, "keyboard.lines[7]"), 0xFB);
    // Each stretch is measured from where the typing began, so the typing
    // runs the ticks one run of its 18 frames' ticks runs, which the keys do
    // not change, since the program reads them and goes on alike.
    let twin = session.open("spectrum48");
    session.run(&twin, json!({ "frames": 1 }));
    let ran = session.run(&twin, json!({ "ticks": 18 * SPECTRUM_FRAME_TICKS }));
    assert_eq!(typed["ticks"], ran["ticks"], "{typed}");
}

// Typing takes its ticks whatever the program does: one that halts for good
// partway through the last stretch, a key's letting go, does not end the
// typing there. The loop counts BC down from &3495, 26 T-states a pass
// (UM0080), some five frames, and a key is held for 3 and let go for 6.
// A +2's frames are its own, as long as each takes.
#[test]
fn typing_takes_its_ticks_though_the_processor_halts_for_good() {
    let program = [
        DI, LD_BC, 0x95, 0x34, DEC_BC, LD_A_B, OR_C, JR_NZ, 0xFB, HALT,
    ];
    for (file, name, frame) in [
        ("spectrum48.rom", "spectrum48", SPECTRUM_FRAME_TICKS),
        ("spectrumplus2-0.rom", "spectrumplus2", PLUS2_FRAME_TICKS),
    ] {
        let roms = Roms::programmed(file, &program);
        let mut session = Session::start(&roms);
        let handle = session.open(name);
        let typed = session.answer("type", json!({ "handle": handle, "text": "a" }));
        assert_eq!(typed["stopped"], "typed", "{typed}");
        let ticks = typed["ticks"].as_u64().unwrap();
        assert!((9 * frame..9 * frame + 4).contains(&ticks), "{typed}");
        assert_eq!(session.inspect(&handle, "cpu.halted"), true);
    }
}

// A stretch of typing that ends in a chain of prefixes ends the typing
// there, as it ends a run, with the keyboard as it stood: here the chain is
// all of memory, so the first stretch ends in it.
#[test]
fn typing_caught_in_a_chain_of_prefixes_stops_there() {
    let roms = Roms::programmed("spectrum48.rom", &[PREFIX_DD; 0x4000]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.fill(&handle, 0x4000, &[PREFIX_DD; 0xC000]);
    let typed = session.answer("type", json!({ "handle": handle, "text": "ab" }));
    assert_eq!(
        (&typed["settled"], &typed["stopped"]),
        (&json!(false), &json!("unsettled")),
        "{typed}"
    );
    assert!(
        typed["ticks"].as_u64().unwrap() < 3 * SPECTRUM_FRAME_TICKS + 1000,
        "{typed}"
    );
    assert!(
        session
            .inspect(&handle, "keyboard.lines")
            .as_array()
            .unwrap()
            .iter()
            .all(|line| *line == 0xFF)
    );
}

#[test]
fn text_a_keyboard_cannot_type_is_refused_before_a_key_goes_down() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let cpc = session.open("cpc6128");
    let spectrum = session.open("spectrum48");
    for (handle, text, refused) in [
        (
            &cpc,
            "PRINT £5".to_owned(),
            "'£' is not ASCII, and type takes ASCII only; if the machine has a key for it, hold \
             that key with run's keys",
        ),
        (
            &spectrum,
            "p2\t2".to_owned(),
            "no key of a spectrum48 types '\\t', with or without a shift; press the machine's keys \
             directly with run's keys",
        ),
        (
            &cpc,
            String::new(),
            "text has 0 characters; give 1 to 250, 1500 frames' worth on a cpc6128",
        ),
        (
            &cpc,
            "a".repeat(251),
            "text has 251 characters; give 1 to 250, 1500 frames' worth on a cpc6128, and type \
             the rest in another request",
        ),
        (
            &spectrum,
            "a".repeat(167),
            "text has 167 characters; give 1 to 166, 1500 frames' worth on a spectrum48, and \
             type the rest in another request",
        ),
    ] {
        assert_eq!(
            session.refusal("type", json!({ "handle": handle, "text": text })),
            refused
        );
    }
    for handle in [cpc, spectrum] {
        let ran = session.run(&handle, json!({ "ticks": 1 }));
        assert_eq!(ran["tick"], ran["ticks"], "{handle} ran before");
        assert!(
            session
                .inspect(&handle, "keyboard.lines")
                .as_array()
                .unwrap()
                .iter()
                .all(|line| *line == 0xFF),
            "{handle}"
        );
    }
}

// A blank disc of AMSDOS's DATA format, laid out as "Extended DiSK image
// definition" (Marco Vieth, Ulrich Doewich and Kevin Thacker, with
// extensions by John Elliott and Simon Owen,
// https://web.archive.org/web/20260212054051/https://cpctech.cpcwiki.de/docs/extdsk.html) lays an image out: a disc
// information block of &100 bytes, "EXTENDED CPC DSK File\r\nDisk-Info\r\n",
// the name of its creator, the number of tracks at &30 and of sides at &31,
// and a track size table from &34 of each track's "high byte of track
// length", which "includes the size of the TRACK INFORMATION BLOCK (256
// bytes)"; then each track's information block, "Track-Info\r\n", the track
// and the side at &10 and &11, the sector size at &14, the number of sectors
// at &15, GAP#3 at &16 and the filler at &17, and a sector information list
// from &18 of eight bytes a sector, C, H, R, N, the two status registers and
// the data's length, followed by the sectors' data. The format is SOFT
// 968's, The Amstrad 6128 Firmware Manual
// (https://archive.org/details/SOFT968TheAmstrad6128FirmwareManual): in
// section 9.4, "Single sided", "512 byte physical sector size", "40 tracks
// numbered 0 to 39", and for the DATA format "9 sectors per track numbered
// #C1 to #C9", "0 reserved tracks" and "2 to 1 sector interleave"; in its
// table of the format in section 9.9, 82 for "gap length (format)", "179
// number of blocks-1" and "2 directory blocks", which leave 178 blocks of
// 1K free. Every byte is &E5, which AMSDOS's ROM takes as the "user number
// for deleted files" (its disassembly,
// https://web.archive.org/web/20260721051000/https://cpctech.cpcwiki.de/docs/amsdos.asm), so that the directory, in the
// disc's first blocks, holds nothing; SOFT 968 prints the format's filler as
// #E9, which the ROM's own table of the format does not hold.
fn blank_data_disc() -> Vec<u8> {
    const TRACKS: u8 = 40;
    const SECTORS: [u8; 9] = [0xC1, 0xC6, 0xC2, 0xC7, 0xC3, 0xC8, 0xC4, 0xC9, 0xC5];
    let track_length = 0x100 + SECTORS.len() * 512;
    let mut disc = vec![0; 0x100];
    disc[..0x22].copy_from_slice(b"EXTENDED CPC DSK File\r\nDisk-Info\r\n");
    disc[0x22..0x30].copy_from_slice(b"colophon-mcp  ");
    disc[0x30] = TRACKS;
    disc[0x31] = 1;
    for track in 0..TRACKS {
        disc[0x34 + usize::from(track)] = u8::try_from(track_length / 0x100).unwrap();
        let mut block = vec![0; 0x100];
        block[..0x0C].copy_from_slice(b"Track-Info\r\n");
        block[0x10] = track;
        block[0x14] = 2;
        block[0x15] = u8::try_from(SECTORS.len()).unwrap();
        block[0x16] = 82;
        block[0x17] = 0xE5;
        for (index, sector) in SECTORS.iter().enumerate() {
            let at = 0x18 + 8 * index;
            block[at..at + 8].copy_from_slice(&[track, 0, *sector, 2, 0, 0, 0x00, 0x02]);
        }
        block.resize(track_length, 0xE5);
        disc.extend(block);
    }
    disc
}

#[test]
fn a_disc_goes_into_a_cpcs_drive_named_by_its_hash() {
    let roms = Roms::all();
    let disc = blank_data_disc();
    let path = roms.write("blank.dsk", &disc);
    let mut session = Session::start(&roms);
    let handle = session.open_with("cpc6128", json!({ "drives": { "B": { "heads": 2 } } }));
    session.run(&handle, json!({ "ticks": 100 }));
    let tick = session.run(&handle, json!({ "ticks": 1 }))["tick"].clone();
    for (drive, asked) in [("A", None), ("B", Some("B")), ("A", Some("A"))] {
        let mut arguments = json!({ "handle": handle, "path": path });
        if let Some(asked) = asked {
            arguments["drive"] = json!(asked);
        }
        assert_eq!(
            session.answer("disc_insert", arguments),
            json!({
                "handle": handle,
                "drive": drive,
                "tick": tick,
                "path": path,
                "sha256": sha256(&disc),
            })
        );
    }
    assert_eq!(fs::read(&path).unwrap(), disc);
}

// A disc put in write-protected is so to the disc controller, which answers
// SENSE DRIVE STATUS, &04, for unit 0 with ST3, whose bit 6, WP, gives "the
// status of the Write Protected signal from the FDD"; each byte goes through
// the data register once RQM, bit 7 of the main status register, says it "is
// ready to send or receive data" (µPD765A datasheet, NEC, as cpctech
// transcribes it,
// https://web.archive.org/web/20250528190912/https://cpctech.cpcwiki.de/docs/upd765a/necfdc.htm).
// A CPC reads the main status register at &FB7E and the data register at
// &FB7F ("Floppy disc controller and Floppy disc drives", cpctech,
// https://web.archive.org/web/20250703015258/https://cpctech.cpcwiki.de/docs/fdc.html).
#[test]
fn a_disc_put_in_write_protected_is_so_to_the_disc_controller() {
    let ready = [LD_C, 0x7E, IN_A_C[0], IN_A_C[1], AND_N, 0x80, JR_Z, 0xFA];
    let mut program = vec![DI, LD_BC, 0x7E, 0xFB];
    for byte in [0x04, 0x00] {
        program.extend(ready);
        program.extend([LD_C, 0x7F, LD_A, byte, OUT_C_A[0], OUT_C_A[1]]);
    }
    program.extend(ready);
    program.extend([LD_C, 0x7F, IN_A_C[0], IN_A_C[1], LD_TO_A, 0x00, 0x80, HALT]);
    let roms = Roms::programmed("cpc6128.rom", &program);
    let disc = roms.write("blank.dsk", &blank_data_disc());
    let mut session = Session::start(&roms);
    for (given, protected) in [(None, false), (Some(false), false), (Some(true), true)] {
        let handle = session.open("cpc6128");
        let mut arguments = json!({ "handle": handle, "path": disc });
        if let Some(given) = given {
            arguments["write_protected"] = json!(given);
        }
        session.answer("disc_insert", arguments.clone());
        assert_eq!(
            session.run(&handle, json!({ "frames": 1 }))["stopped"],
            "halted"
        );
        let st3 = u8::from_str_radix(&session.peek(&handle, json!("&8000"), 1), 16).unwrap();
        assert_eq!(st3 & 0x40 != 0, protected, "{given:?}");
        let journal = session.answer("journal", json!({ "handle": handle }));
        arguments.as_object_mut().unwrap().remove("handle");
        assert_eq!(journal["entries"][1]["arguments"], arguments);
    }
}

// A disc put in while the drive's motor turns is ready at the third index
// pulse after it goes in, 600 ms, which colophon-emulator's drive.h, at
// ddf77d2, takes for the CPC6128 service manual's "2 revolutions". SENSE
// DRIVE STATUS answers ST3, whose bit 5, RY, gives "the status of the Ready
// signal from the FDD" (the datasheet, as above), so a program asking it over
// and over finds RY low 29 frames after the disc goes in and high 31 frames
// after. The motor is "active" while bit 0 of &FA7E "is "1"" (cpctech, as
// above).
#[test]
fn a_disc_put_in_while_the_motor_turns_is_ready_600_ms_later() {
    let ready = [LD_C, 0x7E, IN_A_C[0], IN_A_C[1], AND_N, 0x80, JR_Z, 0xFA];
    let mut program = vec![
        DI, LD_BC, 0x7E, 0xFA, LD_A, 1, OUT_C_A[0], OUT_C_A[1], LD_B, 0xFB,
    ];
    let asking = program.len();
    for byte in [0x04, 0x00] {
        program.extend(ready);
        program.extend([LD_C, 0x7F, LD_A, byte, OUT_C_A[0], OUT_C_A[1]]);
    }
    program.extend(ready);
    program.extend([LD_C, 0x7F, IN_A_C[0], IN_A_C[1], LD_TO_A, 0x00, 0x80]);
    let back = i8::try_from(asking as isize - (program.len() + 2) as isize).unwrap();
    program.extend([JR, back.to_le_bytes()[0]]);
    let roms = Roms::programmed("cpc6128.rom", &program);
    let disc = roms.write("blank.dsk", &blank_data_disc());
    let mut session = Session::start(&roms);
    let handle = session.open("cpc6128");
    session.run(&handle, json!({ "frames": 1 }));
    session.answer("disc_insert", json!({ "handle": handle, "path": disc }));
    let st3 = |session: &mut Session| {
        u8::from_str_radix(&session.peek(&handle, json!("&8000"), 1), 16).unwrap()
    };
    session.run(&handle, json!({ "ticks": 29 * CPC_FRAME_TICKS }));
    assert_eq!(st3(&mut session) & 0x20, 0);
    session.run(&handle, json!({ "ticks": 2 * CPC_FRAME_TICKS }));
    assert_eq!(st3(&mut session) & 0x20, 0x20);
}

#[test]
fn a_disc_is_refused_where_it_cannot_go_with_what_would_take_it() {
    let roms = Roms::all();
    let not_a_disc = roms.write("not.dsk", &[0; 512]);
    let missing = roms.0.join("missing.dsk");
    let mut session = Session::start(&roms);
    let spectrum = session.open("spectrum48");
    let cpc464 = session.open("cpc464");
    let cpc6128 = session.open("cpc6128");
    let refusal = |session: &mut Session, handle: &str, path: &Path, drive: &str| {
        session.refusal(
            "disc_insert",
            json!({ "handle": handle, "path": path, "drive": drive }),
        )
    };
    assert_eq!(
        refusal(&mut session, &spectrum, &not_a_disc, "A"),
        "a spectrum48 has no disc drive; use a cpc664 or a cpc6128 for discs, and tape_insert for \
         a Spectrum's tapes"
    );
    assert_eq!(
        refusal(&mut session, &cpc464, &not_a_disc, "A"),
        "a cpc464 is built without a disc interface, as the emulator's command line builds one \
         given no disc or drive; use a cpc664 or a cpc6128 for discs, or tape_insert for its \
         tapes"
    );
    assert_eq!(
        refusal(&mut session, &cpc6128, &not_a_disc, "B"),
        format!(
            "{cpc6128} has no drive on B, only on A; a machine opened with \"drives\": \
             {{\"B\": {{\"heads\": 1}}}}, or 2 heads for a double-sided image, has one there"
        )
    );
    assert_eq!(
        refusal(&mut session, &cpc6128, &not_a_disc, "A"),
        format!(
            "{}: the image does not begin like a disc image; a disc is a DSK image, of the \
             original or the extended layout",
            not_a_disc.display()
        )
    );
    assert_eq!(
        refusal(&mut session, &cpc6128, &roms.0, "A"),
        format!(
            "{} is not a file of at most 16777216 bytes; a disc is a DSK image, of the original \
             or the extended layout",
            roms.0.display()
        )
    );
    let refused = refusal(&mut session, &cpc6128, &missing, "A");
    assert!(
        refused.starts_with(&format!("cannot read {}: ", missing.display()))
            && refused.ends_with(&format!(
                "; give a disc by its path on the server's file system, and a relative path \
                 starts from the server's working directory, {}",
                std::env::current_dir().unwrap().display()
            )),
        "{refused}"
    );
    let refused = refusal(&mut session, &cpc6128, &not_a_disc, "C");
    assert!(
        refused.contains("`A`") && refused.contains("`B`"),
        "{refused}"
    );
}

// A disc is saved as the emulator writes an image, in the extended layout,
// naming itself its creator, "Colophon", and recording where each sector
// lies after an "Offset-Info" tag (its dsk.c, at ddf77d2), so a disc nothing
// wrote to comes out other than the file it went in from, and comes out the
// same again once that image is put in.
#[test]
fn a_disc_is_saved_to_a_new_file_as_its_drive_holds_it() {
    let roms = Roms::all();
    let blank = roms.write("blank.dsk", &blank_data_disc());
    let mut session = Session::start(&roms);
    let handle = session.open_with("cpc6128", json!({ "drives": { "B": { "heads": 2 } } }));
    session.answer("disc_insert", json!({ "handle": handle, "path": blank }));
    let tick = session.run(&handle, json!({ "ticks": 100 }))["tick"].clone();
    let first = roms.0.join("first.dsk");
    let saved = session.answer("disc_save", json!({ "handle": handle, "path": first }));
    let image = fs::read(&first).unwrap();
    assert_eq!(
        saved,
        json!({
            "handle": handle,
            "drive": "A",
            "tick": tick,
            "path": first,
            "sha256": sha256(&image),
            "modified": false,
        })
    );
    assert!(image.starts_with(b"EXTENDED CPC DSK File\r\nDisk-Info\r\n"));
    assert_eq!(&image[0x22..0x2A], b"Colophon");
    assert!(image.windows(13).any(|tag| tag == b"Offset-Info\r\n"));
    assert_ne!(image, blank_data_disc());
    let into_b = json!({ "handle": handle, "path": first, "drive": "B" });
    session.answer("disc_insert", into_b);
    let second = roms.0.join("second.dsk");
    let again = json!({ "handle": handle, "path": second, "drive": "B" });
    assert_eq!(session.answer("disc_save", again)["modified"], false);
    assert_eq!(fs::read(&second).unwrap(), image);
}

#[test]
fn a_disc_is_saved_only_from_a_drive_that_holds_one_and_to_no_file_there_is() {
    let roms = Roms::all();
    let blank = roms.write("blank.dsk", &blank_data_disc());
    let taken = roms.write("taken.dsk", b"kept");
    let fresh = roms.0.join("fresh.dsk");
    let mut session = Session::start(&roms);
    let spectrum = session.open("spectrum48");
    let cpc464 = session.open("cpc464");
    let cpc6128 = session.open("cpc6128");
    let refusal = |session: &mut Session, handle: &str, path: &Path, drive: &str| {
        session.refusal(
            "disc_save",
            json!({ "handle": handle, "path": path, "drive": drive }),
        )
    };
    assert_eq!(
        refusal(&mut session, &spectrum, &fresh, "A"),
        "a spectrum48 has no disc drive; use a cpc664 or a cpc6128 for discs, and tape_insert for \
         a Spectrum's tapes"
    );
    assert_eq!(
        refusal(&mut session, &cpc464, &fresh, "A"),
        "a cpc464 is built without a disc interface, as the emulator's command line builds one \
         given no disc or drive; use a cpc664 or a cpc6128 for discs, or tape_insert for its \
         tapes"
    );
    session.answer("disc_insert", json!({ "handle": cpc6128, "path": blank }));
    assert_eq!(
        refusal(&mut session, &cpc6128, &fresh, "B"),
        format!(
            "{cpc6128} has no drive on B, only on A; a machine opened with \"drives\": \
             {{\"B\": {{\"heads\": 1}}}}, or 2 heads for a double-sided image, has one there"
        )
    );
    let two_drives = session.open_with("cpc6128", json!({ "drives": { "B": { "heads": 2 } } }));
    assert_eq!(
        refusal(&mut session, &two_drives, &fresh, "B"),
        format!("{two_drives}'s drive B holds no disc; put one in with disc_insert")
    );
    assert_eq!(
        refusal(&mut session, &cpc6128, &taken, "A"),
        format!(
            "{} already exists, and files are never overwritten; give a path that names nothing \
             yet",
            taken.display()
        )
    );
    let refused = refusal(&mut session, &cpc6128, &fresh, "C");
    assert!(
        refused.contains("`A`") && refused.contains("`B`"),
        "{refused}"
    );
    assert!(!fresh.exists());
    assert_eq!(fs::read(&taken).unwrap(), b"kept");
}

// A tape of one BASIC program, as the 48K's SAVE leaves it: "two blocks on
// tape: a 19 byte header block and a variable length data block", each
// with "a flag byte: this is 0x00 for header blocks and 0xff for data
// blocks", then "the actual data", then "a checksum byte, calculated such
// that XORing all the data bytes together (including the flag byte)
// produces 0x00"; the header's 17 bytes are "Type (0,1,2 or 3)", "Filename
// (padded with blanks)", "Length of data block", "Parameter 1" and
// "Parameter 2", the type 0 for "a PROGRAM", whose "parameter 1 holds the
// autostart line number" and "parameter 2 holds the start of the variable
// area relative to the start of the program" (16K/48K reference). In a .tap
// "all blocks start with two bytes specifying how many bytes will follow
// (not counting the two length bytes)" ("Emulator file formats", World of
// Spectrum FAQ, https://worldofspectrum.org/faq/reference/formats.htm).
fn program_tape(name: &[u8; 10], autostart: u16, program: &[u8]) -> Vec<u8> {
    let length = u16::try_from(program.len()).unwrap();
    let mut header = vec![0];
    header.extend(name);
    for word in [length, autostart, length] {
        header.extend(word.to_le_bytes());
    }
    [tape_block(0x00, &header), tape_block(0xFF, program)].concat()
}

fn tape_block(flag: u8, data: &[u8]) -> Vec<u8> {
    let mut block = vec![flag];
    block.extend(data);
    block.push(block.iter().fold(0, |checksum, byte| checksum ^ byte));
    let mut tap = u16::try_from(block.len()).unwrap().to_le_bytes().to_vec();
    tap.extend(block);
    tap
}

// Line 10, POKE 30000,42, as a 48K holds a line of BASIC: "the line number
// here is stored with its more significant byte first", then the length of
// what follows it, then its text and ENTER, and "a numerical constant in the
// program is followed by its binary form, using the character CHR$ 14
// followed by five bytes", of which for a whole number "the first byte is
// 0", "the second byte is 0 for a positive number", "the third and fourth
// bytes are the less and more significant bytes of the number" and "the
// fifth byte is 0" (ZX Spectrum BASIC programming, ch. 24,
// https://worldofspectrum.org/ZXBasicManual/zxmanchap24.html). POKE is
// character 244 (appendix A).
fn poking_program() -> Vec<u8> {
    let number = |digits: &[u8], value: u16| {
        let [low, high] = value.to_le_bytes();
        [digits, &[14, 0, 0, low, high, 0]].concat()
    };
    let text = [
        &[244][..],
        &number(b"30000", 30000),
        b",",
        &number(b"42", 42),
        &[0x0D],
    ]
    .concat();
    let mut line = vec![0x00, 10];
    line.extend(u16::try_from(text.len()).unwrap().to_le_bytes());
    line.extend(text);
    line
}

// Counts each change of the level the EAR socket hears, bit 6 of port &FE
// (16K/48K reference), into &8000: B at &FF selects no half-row of keys.
const COUNTING_EDGES: [u8; 23] = [
    DI, LD_HL, 0x00, 0x00, LD_E, 0x00, LD_BC, 0xFE, 0xFF, IN_A_C[0], IN_A_C[1], AND_N, 0x40, CP_E,
    JR_Z, 0xF9, LD_E_A, INC_HL, LD_HL_TO, 0x00, 0x80, JR, 0xF2,
];

// The cassette's leader tape, 5.7s of a 48K's 3500 ticks a millisecond
// (colophon-emulator's tzx.c, LEADER_MILLISECONDS, at 920e5d5). The reader
// plays it as silence before the image, less the silence the image keeps
// before its first edge (leader_still_wanted), of which a .tap's first pulse,
// low, is part; so an image that keeps less than this sounds its first edge
// this many ticks after PLAY. A +2's clock runs at 3546895 ticks a second,
// and the reader plays the leader and every pulse at the machine's clock, the
// format's timings being "according to a 3.5MHz clock" (tzx.h and tzx.c, at
// e2c7278), its ticks turned into the machine's and rounded down.
const LEADER_TICKS: u64 = 5700 * 3500;
const PLUS2_LEADER_TICKS: u64 = 5700 * 3_546_895 / 1000;

// The edges a counting program counts into &8000 over a run of these ticks,
// and the tick the run ends at.
fn edges(session: &mut Session, handle: &str, ticks: u64) -> (u16, u64) {
    let before = bytes_of(&session.peek(handle, json!("&8000"), 2));
    let ran = session.run(handle, json!({ "ticks": ticks }));
    let after = bytes_of(&session.peek(handle, json!("&8000"), 2));
    let counted = u16::from_le_bytes([after[0], after[1]])
        .wrapping_sub(u16::from_le_bytes([before[0], before[1]]));
    (counted, ran["tick"].as_u64().unwrap())
}

// The edges a counting program counts over the ticks within `half` of
// `centre`, reached by a run from `from`, the tick the machine stands at, and
// the tick the count ends at.
fn edges_around(
    session: &mut Session,
    handle: &str,
    from: u64,
    centre: u64,
    half: u64,
) -> (u16, u64) {
    session.run(handle, json!({ "ticks": centre - half - from }));
    edges(session, handle, 2 * half)
}

// A header block opens with "a leader consisting of 8063 (for header
// blocks) or 3223 (data blocks) pulses, each of which has a duration of
// 2168 tstates" (16K/48K reference), each pulse after the first an edge. The
// cassette's leader tape comes first, so ten frames from PLAY hear no edge,
// and the ten frames centred on the leader tape's end hear the tape's first
// edge and the 161 in the 349440 ticks after it, 162; on a +2, the 161 in
// the 354540 ticks of its five frames after it, each pulse 2197 of its own
// ticks; the program counts each well inside its pulse. The emulator's
// reader plays a .tap's blocks as the TZX format's standard block, ID 10,
// which is followed by a "Pause after this block (ms.) {1000}" ("TZX format"
// v1.20, https://worldofspectrum.net/TZXformat.html), so 265 frames past the
// leader tape, with the header's 250 frames of leader and its 19 bytes
// behind it, the tape is silent for ten frames, and a tape put in in its
// place plays from its own start.
#[test]
fn a_tape_plays_from_the_tick_it_goes_into_the_deck() {
    for (file, name, frame, leader) in [
        (
            "spectrum48.rom",
            "spectrum48",
            SPECTRUM_FRAME_TICKS,
            LEADER_TICKS,
        ),
        (
            "spectrumplus2-0.rom",
            "spectrumplus2",
            PLUS2_FRAME_TICKS,
            PLUS2_LEADER_TICKS,
        ),
    ] {
        let roms = Roms::programmed(file, &COUNTING_EDGES);
        let tape = program_tape(b"TEST      ", 10, &poking_program());
        let path = roms.write("program.tap", &tape);
        let mut session = Session::start(&roms);
        let handle = session.open(name);
        let (ten, half) = (10 * frame, 5 * frame);
        let (counted, inserted) = edges(&mut session, &handle, ten);
        assert_eq!(counted, 0, "{name}");
        assert_eq!(
            session.answer("tape_insert", json!({ "handle": handle, "path": path })),
            json!({ "handle": handle, "tick": inserted, "path": path, "sha256": sha256(&tape) })
        );
        let (counted, tick) = edges(&mut session, &handle, ten);
        assert_eq!(counted, 0, "{name}");
        let first_edge = inserted + leader;
        let (counted, tick) = edges_around(&mut session, &handle, tick, first_edge, half);
        assert_eq!(counted, 162, "{name}");
        let silent = first_edge + 270 * frame;
        let (counted, inserted) = edges_around(&mut session, &handle, tick, silent, half);
        assert_eq!(counted, 0, "{name}");
        session.answer("tape_insert", json!({ "handle": handle, "path": path }));
        let first_edge = inserted + leader;
        let (counted, _) = edges_around(&mut session, &handle, inserted, first_edge, half);
        assert_eq!(counted, 162, "{name}");
    }
}

// A tape's block &2A, after which "the tape will stop ONLY if the machine is
// an 48K Spectrum", for "multiloading games that load one level at a time in
// 48K mode, but load the entire tape at once if in 128K mode" ("TZX format"
// v1.20), between two standard blocks, ID 10, with no pause after them, each
// of a flag, a byte and its checksum: 3223 pulses of pilot, two of sync and
// 24 bits, some 101 frames. The emulator asks the machine as the tape reaches
// the block, and takes a +2 to be in 48K mode once its bank register is
// locked, as 48 BASIC locks it (its spectrum.h, spectrum_in_48k_mode). So 150
// frames past the leader tape, a 48K and a locked +2 hear nothing, and a +2
// in 128K mode the second block's pilot. A state file kept there opens, its
// tape played again to where it stood by the machine the file holds, locked
// or not, rather than by the machine it is read into.
#[test]
fn a_tape_stops_at_block_2a_only_in_48k_mode() {
    let block = |data: &[u8]| {
        let mut block = vec![0x10, 0, 0];
        block.extend(u16::try_from(data.len()).unwrap().to_le_bytes());
        block.extend(data);
        block
    };
    let tape = [
        b"ZXTape!\x1A\x01\x14".as_slice(),
        &block(&[0xFF, 0x00, 0xFF]),
        &[0x2A, 0, 0, 0, 0],
        &block(&[0xFF, 0x00, 0xFF]),
    ]
    .concat();
    for (file, name, locked, frame, leader, plays_on) in [
        (
            "spectrum48.rom",
            "spectrum48",
            false,
            SPECTRUM_FRAME_TICKS,
            LEADER_TICKS,
            false,
        ),
        (
            "spectrumplus2-0.rom",
            "spectrumplus2",
            false,
            PLUS2_FRAME_TICKS,
            PLUS2_LEADER_TICKS,
            true,
        ),
        (
            "spectrumplus2-0.rom",
            "spectrumplus2",
            true,
            PLUS2_FRAME_TICKS,
            PLUS2_LEADER_TICKS,
            false,
        ),
    ] {
        let roms = Roms::programmed(file, &COUNTING_EDGES);
        roms.write_at("spectrumplus2-1.rom", 0, &COUNTING_EDGES);
        let path = roms.write("stopping.tzx", &tape);
        let mut session = Session::start(&roms);
        let handle = session.open(name);
        if locked {
            session.set(&handle, json!({ "bank_register": 0x30 }));
        }
        let (_, inserted) = edges(&mut session, &handle, frame);
        session.answer("tape_insert", json!({ "handle": handle, "path": path }));
        let past = inserted + leader + 150 * frame;
        let (counted, _) = edges_around(&mut session, &handle, inserted, past, 5 * frame);
        assert_eq!(counted > 0, plays_on, "{name}, locked {locked}: {counted}");
        let state = keep(&mut session, &handle);
        let path = roms.0.join("past.state");
        save_state(&mut session, &handle, &state, &path);
        let opened = open_state(&mut session, name, &path);
        assert_eq!(opened["machine"], name, "{name}, locked {locked}: {opened}");
    }
}

// A record as a CPC's cassette manager writes it: "a leader", of "2048 one
// bits", a "Zero bit" and a "Sync byte", "#2C" for a header and "#16" for
// data; then segments of "256 data bytes", the last "padded out to 256 bytes
// with zeros", each followed by "the logical NOT of the CRC calculated for
// the 256 bytes in the segment", "the more significant byte" first, "with an
// initial seed of #FFFF", by the polynomial X^16+X^12+X^5+1, which the scan
// reads as X15; then "an extra 32 one bits". "A bit is written to the tape as
// a period of low level followed by an equal period of high level", a one's
// "twice as long" (SOFT 968, The Amstrad 6128 Firmware Manual, 8.2 and 8.3).
// It is written as a TZX block of ID 11, "Turbo speed data block", whose
// pilot is the leader's one bits, whose two syncs are its zero bit, and whose
// data is the rest ("TZX format" v1.20), every length in the Spectrum's
// T-states, 3.5 to the microsecond: "All timings are in Spectrum T-States"
// ("Tape-Image (.CDT) file format", Kevin Thacker's cpctech,
// https://web.archive.org/web/20260721052615/https://cpctech.cpcwiki.de/docs/cdtcpc.html).
// A zero's period is 1166 of them, 333µs, "The default half zero length"
// "(1000 baud)" (SOFT 968, CAS SET SPEED). The pause after a record stands for
// the gap the cassette manager leaves before the next, short after a header
// and long after a file, as colophon-emulator's test/cpc_firmware_test.c
// writes them; the firmware reads past the first, and the second ends the
// tape.
fn cassette_record(sync: u8, payload: &[u8], pause_milliseconds: u16) -> Vec<u8> {
    const ZERO: u16 = 1166;
    let mut data = vec![sync];
    for segment in payload.chunks(256) {
        let mut bytes = segment.to_vec();
        bytes.resize(256, 0);
        let mut crc: u16 = 0xFFFF;
        for byte in &bytes {
            crc ^= u16::from(*byte) << 8;
            for _ in 0..8 {
                crc = if crc & 0x8000 == 0 {
                    crc << 1
                } else {
                    crc << 1 ^ 0x1021
                };
            }
        }
        data.extend(bytes);
        data.extend((!crc).to_be_bytes());
    }
    data.extend([0xFF; 4]);
    let mut block = vec![0x11];
    for word in [2 * ZERO, ZERO, ZERO, ZERO, 2 * ZERO, 2 * 2048] {
        block.extend(word.to_le_bytes());
    }
    block.push(8);
    block.extend(pause_milliseconds.to_le_bytes());
    block.extend(&u32::try_from(data.len()).unwrap().to_le_bytes()[..3]);
    block.extend(data);
    block
}

// A CPC's tape of one file of one block, a binary program to be loaded at
// `address` and run from there: its header record, then its data record. The
// header lays out SOFT 968's fields (8.4): the "Filename", "Padded to 16
// bytes with nulls"; "Block number" 1; "Last block" and "First block", each
// "A non-zero value"; the "File type", whose bits 1 to 3 give "File
// contents", "1 = Binary"; the "Data length", the "Data location", the
// "Logical length" and the "Entry address". The tape opens with the TZX
// signature, "ZXTape!", &1A, and the version, 1.20 ("TZX format" v1.20).
fn binary_tape(name: &[u8], address: u16, program: &[u8]) -> Vec<u8> {
    let length = u16::try_from(program.len()).unwrap().to_le_bytes();
    let mut header = vec![0; 64];
    header[..name.len()].copy_from_slice(name);
    header[16] = 1;
    header[17] = 0xFF;
    header[18] = 1 << 1;
    header[19..21].copy_from_slice(&length);
    header[21..23].copy_from_slice(&address.to_le_bytes());
    header[23] = 0xFF;
    header[24..26].copy_from_slice(&length);
    header[26..28].copy_from_slice(&address.to_le_bytes());
    [
        b"ZXTape!\x1A\x01\x14".as_slice(),
        &cassette_record(0x2C, &header, 15),
        &cassette_record(0x16, program, 2000),
    ]
    .concat()
}

// LD A,&2A; LD (&4100),A; JR $: loaded at &4000, it writes a byte it holds.
const WRITING_A_BYTE: [u8; 7] = [LD_A, 0x2A, LD_TO_A, 0x00, 0x41, JR, 0xFE];

// Counts each change of the PPI's port B's bit 7, &F5xx, "Cassette read
// data", into &8000, once it has written the PPI the mode word &82, as
// WRITING_THROUGH_THE_PPI does. A mode word clears port C (OKI's datasheet,
// as cited there), and with it bit 4, "Cassette Motor Control", "set bit to
// "1" for motor on" ("8255 PPI", Kevin Thacker's cpctech,
// https://web.archive.org/web/20260721051759/https://cpctech.cpcwiki.de/docs/8255cpc.html).
const COUNTING_CPC_EDGES: [u8; 27] = [
    DI, LD_BC, 0x82, 0xF7, OUT_C_C[0], OUT_C_C[1], LD_HL, 0x00, 0x00, LD_E, 0x00, LD_B, 0xF5,
    IN_A_C[0], IN_A_C[1], AND_N, 0x80, CP_E, JR_Z, 0xF9, LD_E_A, INC_HL, LD_HL_TO, 0x00, 0x80, JR,
    0xF2,
];

// A CPC's reel follows its motor line 50ms late, from rest when a tape goes
// in, at 4000 ticks a millisecond (colophon-emulator's cpc.c, REEL_LAG_TICKS,
// at ddf77d2).
const REEL_LAG_TICKS: u64 = 50 * 4000;

// The cassette's leader tape, as LEADER_TICKS, at a CPC's 4000 ticks a
// millisecond.
const CPC_LEADER_TICKS: u64 = 5700 * 4000;

// A CPC's tape stands while bit 4 of port C, the motor, is 0, for longer
// than the cassette's leader tape and its first record. Once the test writes
// the bit with `set`, the tape's first edge comes the reel's lag and the leader
// tape after, and the record's leader follows in pulses of 2332 T-states at
// 3.5MHz, 2665.1 of the CPC's ticks, so the ten frames centred on the first
// edge hear it and the 149 that follow within 399360 ticks: 150.
#[test]
fn a_cpcs_tape_moves_only_while_its_motor_turns() {
    let roms = Roms::programmed("cpc464.rom", &COUNTING_CPC_EDGES);
    let tape = binary_tape(b"WRITING", 0x4000, &WRITING_A_BYTE);
    let path = roms.write("program.cdt", &tape);
    let mut session = Session::start(&roms);
    let handle = session.open("cpc464");
    assert_eq!(
        session.answer("tape_insert", json!({ "handle": handle, "path": path })),
        json!({ "handle": handle, "tick": 0, "path": path, "sha256": sha256(&tape) })
    );
    let standing = REEL_LAG_TICKS + CPC_LEADER_TICKS + 300 * CPC_FRAME_TICKS;
    let (counted, tick) = edges(&mut session, &handle, standing);
    assert_eq!(counted, 0);
    session.set(&handle, json!({ "ppi.output[2]": 0x10 }));
    let first_edge = tick + REEL_LAG_TICKS + CPC_LEADER_TICKS;
    let half = 5 * CPC_FRAME_TICKS;
    let (counted, _) = edges_around(&mut session, &handle, tick, first_edge, half);
    assert_eq!(counted, 150);
}

#[test]
fn a_tape_is_refused_where_it_cannot_go_with_what_would_take_it() {
    let roms = Roms::all();
    let not_a_tape = roms.write("not.tap", &[5, 0, 0xFF, 1]);
    let bare_tap = roms.write("program.tap", &program_tape(b"TEST      ", 10, &[]));
    let mut session = Session::start(&roms);
    let cpc = session.open("cpc6128");
    let spectrum = session.open("spectrum48");
    assert_eq!(
        session.refusal("tape_insert", json!({ "handle": cpc, "path": bare_tap })),
        format!(
            "{} carries no .cdt signature, and a bare .tap is a Spectrum's alone; a CPC's tape is \
             a .cdt or a .tzx",
            bare_tap.display()
        )
    );
    let refused = session.refusal(
        "tape_insert",
        json!({ "handle": spectrum, "path": not_a_tape }),
    );
    assert!(
        refused.starts_with(&format!("{} ", not_a_tape.display()))
            && refused.ends_with(
                "; a Spectrum's tape is a .tap of bare blocks at the ROM's own timings, or a .tzx"
            ),
        "{refused}"
    );
}

#[test]
fn a_snapshot_saved_is_what_a_machine_read_from_it_saves_again() {
    let roms = Roms::all();
    let snapshot = spectrum_snapshot();
    let from = roms.write("spectrum.sna", &snapshot);
    let to = roms.0.join("spectrum-saved.sna");
    let mut session = Session::start(&roms);
    let handle = session.open_from("spectrum48", &from);
    assert_eq!(
        session.answer("snapshot_save", json!({ "handle": handle, "path": to })),
        json!({ "handle": handle, "tick": 0, "path": to, "sha256": sha256(&snapshot) })
    );
    assert_eq!(fs::read(&to).unwrap(), snapshot);
    // A CPC's, saved after a stretch of running, holds what a machine read
    // from it saves again.
    for (machine, kilobytes) in [("cpc464", 64), ("cpc6128", 128)] {
        let from = roms.write("cpc.sna", &cpc_snapshot(kilobytes, 1));
        let opened = session.open_from(machine, &from);
        session.run(&opened, json!({ "ticks": 1000 }));
        let saved = roms.0.join(format!("{machine}-saved.sna"));
        let answer = session.answer("snapshot_save", json!({ "handle": opened, "path": saved }));
        let saved = fs::read(&saved).unwrap();
        assert_eq!(answer["sha256"], sha256(&saved));
        let reopened = session.open_from(machine, &roms.write("reopened.sna", &saved));
        let again = roms.0.join(format!("{machine}-again.sna"));
        session.answer(
            "snapshot_save",
            json!({ "handle": reopened, "path": again }),
        );
        assert_eq!(fs::read(&again).unwrap(), saved, "{machine}");
    }
}

// A snapshot holds the machine's RAM whole: a CPC's "memory dump" from
// &100, after its header ("Snapshot (.SNA) file format", Kevin Thacker's
// cpctech, https://web.archive.org/web/20260721051400/https://cpctech.cpcwiki.de/docs/snapshot.html), 64K or 128K by
// peek's RAM addresses, and a Spectrum's 48K after its 27 bytes ("Emulator
// file formats", World of Spectrum FAQ,
// https://worldofspectrum.org/faq/reference/formats.htm), the RAM from
// &4000, save the two bytes below the stack pointer, where the format keeps
// the program counter.
#[test]
fn a_snapshot_holds_the_machines_ram_as_a_memory_image() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    for (machine, kilobytes) in [("cpc6128", 128), ("cpc464", 64)] {
        let cpc = session.open(machine);
        let image = varied(0x10000);
        session.fill(&cpc, 0x0000, &image[..0x8000]);
        session.fill(&cpc, 0x8000, &image[0x8000..]);
        if kilobytes == 128 {
            session.set(&cpc, json!({ "mmr": "&C4" }));
            session.fill(&cpc, 0x4000, &varied(0x4000)[0x100..]);
        }
        let path = roms.0.join(format!("{machine}.sna"));
        session.answer("snapshot_save", json!({ "handle": cpc, "path": path }));
        let saved = fs::read(&path).unwrap();
        let ram: Vec<u8> = (0..kilobytes * 1024)
            .step_by(4096)
            .flat_map(|ram| {
                let peeked = session.answer(
                    "peek",
                    json!({ "handle": cpc, "address": format!("ram &{ram:04X}"), "length": 4096 }),
                );
                bytes_of(peeked["bytes"].as_str().unwrap())
            })
            .collect();
        assert_eq!(saved.len(), 0x100 + kilobytes * 1024, "{machine}");
        assert!(saved[0x100..] == ram[..], "{machine}");
    }
    let spectrum = session.open("spectrum48");
    session.fill(&spectrum, 0x4000, &varied(0xC000));
    session.set(&spectrum, json!({ "cpu.sp": "&8000", "cpu.pc": "&1234" }));
    let path = roms.0.join("spectrum.sna");
    session.answer("snapshot_save", json!({ "handle": spectrum, "path": path }));
    let saved = fs::read(&path).unwrap();
    let mut ram = bytes_of(&session.peek(&spectrum, json!("&4000"), 4096));
    for address in (0x5000..0x10000).step_by(4096) {
        ram.extend(bytes_of(&session.peek(&spectrum, json!(address), 4096)));
    }
    assert_eq!(saved.len(), 27 + 0xC000);
    assert_eq!(saved[27 + 0x3FFE..27 + 0x4000], [0x34, 0x12]);
    ram[0x3FFE..0x4000].copy_from_slice(&[0x34, 0x12]);
    assert!(saved[27..] == ram[..]);
}

#[test]
fn a_snapshot_is_written_only_where_no_file_is_and_only_between_instructions() {
    let roms = Roms::programmed("spectrum48.rom", &[PREFIX_DD; 0x4000]);
    let taken = roms.write("taken.sna", b"kept");
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    assert_eq!(
        session.refusal("snapshot_save", json!({ "handle": handle, "path": taken })),
        format!(
            "{} already exists, and files are never overwritten; give a path that names nothing \
             yet",
            taken.display()
        )
    );
    assert_eq!(fs::read(&taken).unwrap(), b"kept");
    let nowhere = roms.0.join("nowhere").join("saved.sna");
    let refused = session.refusal(
        "snapshot_save",
        json!({ "handle": handle, "path": nowhere }),
    );
    assert!(
        refused.starts_with(&format!("cannot write {}: ", nowhere.display()))
            && refused.ends_with(&format!(
                "; give a path on the server's file system, in a directory that exists, and a \
                 relative path starts from the server's working directory, {}",
                std::env::current_dir().unwrap().display()
            )),
        "{refused}"
    );
    let unsettled = roms.0.join("unsettled.sna");
    session.step(&handle, 1);
    assert_eq!(
        session.refusal(
            "snapshot_save",
            json!({ "handle": handle, "path": unsettled })
        ),
        format!(
            "{handle} is inside an instruction, where a run or a step can leave it in a chain of \
             prefixes, and a snapshot cannot hold a half-run instruction; step to the \
             instruction's end first"
        )
    );
    assert!(!unsettled.exists());
    let twin = session.open("spectrum48");
    session.set(&twin, json!({ "cpu.sp": 0x3000 }));
    assert_eq!(
        session.refusal(
            "snapshot_save",
            json!({ "handle": twin, "path": unsettled })
        ),
        format!(
            "{twin} has its stack where the program counter cannot be pushed whole into the RAM; \
             a 48K snapshot stores the program counter in the 2 bytes below the stack pointer, \
             so cpu.sp must be &4002 to &FFFF, or 0"
        )
    );
    assert!(!unsettled.exists());
    // A stack pointer of 0 pushes to the top of the RAM.
    session.set(&twin, json!({ "cpu.sp": 0 }));
    session.answer(
        "snapshot_save",
        json!({ "handle": twin, "path": unsettled }),
    );
    assert!(unsettled.exists());
}

// The picture an answer carries beside its JSON.
fn picture_data(result: &Value) -> Value {
    assert_eq!(result["isError"], false, "{result}");
    let data = result["content"][1]["data"].clone();
    assert!(data.is_string(), "{result}");
    data
}

// Everything a client reads of a machine: every field, the memory as the
// processor reads it, the picture on its monitor, and on a CPC the whole of
// its RAM, read as a screen of one bit to a pixel, 64K at a time.
fn everything(session: &mut Session, handle: &str) -> Vec<Value> {
    let mut seen = vec![
        session.inspect(handle, ""),
        json!(memory_from(session, handle, 0)),
        picture_data(&session.call("monitor", json!({ "handle": handle }))),
    ];
    if handle.starts_with("cpc") {
        let ram_size = session.inspect(handle, "ram_size").as_u64().unwrap();
        for base in (0..ram_size).step_by(0x10000) {
            let read = session.call(
                "screen",
                json!({
                    "handle": handle, "reading": "linear", "base": format!("ram &{base:04X}"),
                    "width": 128, "height": 512, "mode": 2,
                }),
            );
            seen.push(picture_data(&read));
        }
    }
    seen
}

fn keep(session: &mut Session, handle: &str) -> String {
    let kept = session.answer("state_keep", json!({ "handle": handle }));
    kept["state"].as_str().expect("a state").to_owned()
}

fn restore(session: &mut Session, handle: &str, state: &str) -> Value {
    session.answer("state_restore", json!({ "handle": handle, "state": state }))
}

// From HL on, round again incrementing the byte at HL and HL itself: on a
// Spectrum from 16384, the first byte of the screen (16K/48K reference). On a
// 6128, once its screen is standard, the same from &4000 in RAM configuration
// 2, which puts the second 64K's blocks 4 to 7 in the processor's four
// quarters, and from &C000, the screen, with IX in configuration 0 ("Ram
// management", cpctech), by turns.
fn spectrum_counting_on_its_screen() -> Vec<u8> {
    [&[DI, LD_HL, 0x00, 0x40][..], &COUNTING_LOOP].concat()
}

fn cpc_counting_in_both_64ks() -> Vec<u8> {
    let mut program = cpc_screen_program();
    program.pop();
    program.extend([LD_HL, 0x00, 0x40, PREFIX_DD, LD_HL, 0x00, 0xC0]);
    program.extend([LD_BC, 0xC2, 0x7F, OUT_C_C[0], OUT_C_C[1], INC_AT_HL, INC_HL]);
    program.extend([LD_BC, 0xC0, 0x7F, OUT_C_C[0], OUT_C_C[1]]);
    program.extend([PREFIX_DD, INC_AT_HL, 0x00, PREFIX_DD, INC_HL, JR, 0xED]);
    program
}

// A machine restored stands as it was kept, though it ran on since, and runs
// on as it ran on from there: a Spectrum writing its screen, and a 6128
// writing its screen and its second 64K.
#[test]
fn a_machine_restored_stands_as_kept_and_runs_on_as_it_ran_on() {
    let roms = Roms::programmed("spectrum48.rom", &spectrum_counting_on_its_screen());
    roms.write_at("cpc6128.rom", 0, &cpc_counting_in_both_64ks());
    let mut session = Session::start(&roms);
    for machine in ["spectrum48", "cpc6128"] {
        let handle = session.open(machine);
        session.run(&handle, json!({ "frames": 3 }));
        let state = keep(&mut session, &handle);
        let kept = everything(&mut session, &handle);
        let stretch = json!({ "frames": 2 });
        session.run(&handle, stretch.clone());
        let ran_on = everything(&mut session, &handle);
        assert!(ran_on != kept, "{machine}");
        let restored = restore(&mut session, &handle, &state);
        assert_eq!(restored["state"], state.as_str());
        assert!(everything(&mut session, &handle) == kept, "{machine}");
        session.run(&handle, stretch);
        assert!(everything(&mut session, &handle) == ran_on, "{machine}");
    }
}

// Kept inside a chain of prefixes, a machine is kept inside its instruction,
// where a snapshot has no place to keep it, and runs on from there alike.
#[test]
fn a_machine_kept_inside_an_instruction_runs_on_from_inside_it() {
    let roms = Roms::programmed("spectrum48.rom", &[PREFIX_DD; 0x4000]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.fill(&handle, 0x4000, &[PREFIX_DD; 0xC000]);
    let ran = session.run(&handle, json!({ "ticks": 100 }));
    assert_eq!(ran["settled"], false, "{ran}");
    let state = keep(&mut session, &handle);
    let kept = everything(&mut session, &handle);
    session.run(&handle, json!({ "ticks": 20000 }));
    let ran_on = everything(&mut session, &handle);
    let restored = restore(&mut session, &handle, &state);
    assert_eq!(
        (&restored["tick"], &restored["pc"]),
        (&ran["tick"], &ran["pc"])
    );
    assert!(everything(&mut session, &handle) == kept);
    session.run(&handle, json!({ "ticks": 20000 }));
    assert!(everything(&mut session, &handle) == ran_on);
}

// What a stretch does, gathered and counted again from a state kept before
// it, is what was gathered and counted as it ran.
#[test]
fn a_stretch_gathered_again_from_a_state_is_the_stretch_gathered_live() {
    let roms = Roms::programmed("spectrum48.rom", &COUNTING_FROM_9000);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "ticks": 3000 }));
    let state = keep(&mut session, &handle);
    let stretch = json!({
        "ticks": 20000,
        "gather": [{ "write": "&9000", "to": "&9FFF" }],
        "count": [{ "execute": "&0000", "to": "&3FFF" }],
    });
    let live = session.run(&handle, stretch.clone());
    restore(&mut session, &handle, &state);
    assert_eq!(session.run(&handle, stretch), live);
}

// Each state is a branch to come back to, and restoring one disturbs no
// other; the journal is the branch's.
#[test]
fn branches_kept_from_one_machine_stand_apart() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    let base = keep(&mut session, &handle);
    session.poke(&handle, json!("&8000"), "11");
    let first = keep(&mut session, &handle);
    restore(&mut session, &handle, &base);
    session.poke(&handle, json!("&8000"), "22");
    session.poke(&handle, json!("&8001"), "33");
    let second = keep(&mut session, &handle);
    let journal = |session: &mut Session| -> Vec<Value> {
        let journal = session.answer("journal", json!({ "handle": handle }));
        journal["entries"]
            .as_array()
            .unwrap()
            .iter()
            .skip(1)
            .map(|entry| entry["arguments"].clone())
            .collect()
    };
    for (state, memory, arguments) in [
        (
            &first,
            "1100",
            vec![json!({ "address": "&8000", "bytes": "11" })],
        ),
        (
            &second,
            "2233",
            vec![
                json!({ "address": "&8000", "bytes": "22" }),
                json!({ "address": "&8001", "bytes": "33" }),
            ],
        ),
        (&base, "0000", vec![]),
        (
            &first,
            "1100",
            vec![json!({ "address": "&8000", "bytes": "11" })],
        ),
    ] {
        restore(&mut session, &handle, state);
        assert_eq!(session.peek(&handle, json!("&8000"), 2), memory, "{state}");
        assert_eq!(journal(&mut session), arguments, "{state}");
    }
}

// A tape put in after a state was kept is taken out again by the restore,
// and the tape that was in plays on from where it stood then. 265 frames past
// the cassette's leader tape it is silent, between its header and its
// program (a_tape_plays_from_the_tick_it_goes_into_the_deck), and for ten
// frames after; 60 frames past the state it plays its program's leader, of
// whose edges the ten frames from there hear 698880 / 2168, 322.4, so 322 or
// 323 as the frames fall among them. A tape left where it stood as the other
// went in would be playing that leader in the first ten frames, and one
// played from its start, the tape put in since among them, or none, would be
// silent in the second.
#[test]
fn a_tape_comes_back_with_a_state_where_it_had_played_to() {
    let roms = Roms::programmed("spectrum48.rom", &COUNTING_EDGES);
    let path = roms.write(
        "program.tap",
        &program_tape(b"TEST      ", 10, &poking_program()),
    );
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.answer("tape_insert", json!({ "handle": handle, "path": path }));
    let ticks = LEADER_TICKS + 265 * SPECTRUM_FRAME_TICKS;
    let kept_at = session.run(&handle, json!({ "ticks": ticks }))["tick"]
        .as_u64()
        .unwrap();
    let state = keep(&mut session, &handle);
    session.run(&handle, json!({ "ticks": 60 * SPECTRUM_FRAME_TICKS }));
    session.answer("tape_insert", json!({ "handle": handle, "path": path }));
    restore(&mut session, &handle, &state);
    let (counted, tick) = edges(&mut session, &handle, 10 * SPECTRUM_FRAME_TICKS);
    assert_eq!(counted, 0);
    let program = kept_at + 65 * SPECTRUM_FRAME_TICKS;
    let half = 5 * SPECTRUM_FRAME_TICKS;
    let (counted, _) = edges_around(&mut session, &handle, tick, program, half);
    assert!([322, 323].contains(&counted), "{counted}");
}

#[test]
fn a_state_is_named_kept_from_its_machine_and_refused_elsewhere() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let spectrum = session.open("spectrum48");
    let cpc = session.open("cpc6128");
    assert_eq!(
        session.refusal(
            "state_restore",
            json!({ "handle": spectrum, "state": "state-1" })
        ),
        format!(
            "no state is named state-1; there are no states kept from {spectrum}; state_keep keeps \
             one"
        )
    );
    session.run(&spectrum, json!({ "ticks": 500 }));
    let first = keep(&mut session, &spectrum);
    let second = keep(&mut session, &spectrum);
    let cpcs = keep(&mut session, &cpc);
    assert_eq!(
        session.answer("machine_list", json!({}))["machines"],
        json!([
            {
                "handle": spectrum,
                "machine": "spectrum48",
                "states": [{ "state": first, "tick": 500 }, { "state": second, "tick": 500 }],
            },
            { "handle": cpc, "machine": "cpc6128", "states": [{ "state": cpcs, "tick": 0 }] },
        ])
    );
    assert_eq!(
        session.refusal("state_restore", json!({ "handle": cpc, "state": first })),
        format!(
            "{first} was kept from {spectrum}; restore, save, drop or compare with it through \
             that machine's handle"
        )
    );
    session.answer("state_drop", json!({ "handle": spectrum, "state": first }));
    assert_eq!(
        session.refusal(
            "state_restore",
            json!({ "handle": spectrum, "state": first })
        ),
        format!("no state is named {first}; states kept from {spectrum}: {second}")
    );
    let mut names = BTreeSet::from([first.clone(), second.clone(), cpcs.clone()]);
    for _ in 1..64 {
        assert!(names.insert(keep(&mut session, &spectrum)));
    }
    let refused = session.refusal("state_keep", json!({ "handle": spectrum }));
    assert!(
        refused.starts_with(&format!(
            "{spectrum} already has 64 states, the most a machine keeps; drop one with \
             state_drop: {second}, "
        )),
        "{refused}"
    );
    assert!(names.insert(keep(&mut session, &cpc)));
    session.answer("machine_close", json!({ "handle": spectrum }));
    let reopened = session.open("spectrum48");
    assert_eq!(
        session.refusal(
            "state_restore",
            json!({ "handle": reopened, "state": second })
        ),
        format!(
            "no state is named {second}; there are no states kept from {reopened}; state_keep \
             keeps one"
        )
    );
    assert!(names.insert(keep(&mut session, &reopened)));
}

fn save_state(session: &mut Session, handle: &str, state: &str, path: &Path) -> Value {
    session.answer(
        "state_save",
        json!({ "handle": handle, "state": state, "path": path }),
    )
}

fn open_state(session: &mut Session, machine: &str, path: &Path) -> Value {
    session.answer("machine_open", json!({ "machine": machine, "state": path }))
}

// A state file's first line, as JSON, and the bytes after it.
fn state_file(path: &Path) -> (Value, Vec<u8>) {
    let contents = fs::read(path).expect("a state file");
    let line = contents
        .iter()
        .position(|byte| *byte == b'\n')
        .expect("a line");
    let heading = serde_json::from_slice(&contents[..line]).expect("a line of JSON");
    (heading, contents[line + 1..].to_vec())
}

// A state file written from a first line and the bytes after it.
fn state_file_written(path: &Path, heading: &Value, bytes: &[u8]) {
    let mut contents = serde_json::to_vec(heading).unwrap();
    contents.push(b'\n');
    contents.extend_from_slice(bytes);
    fs::write(path, contents).expect("a state file is written");
}

// A machine stood up from a state file by another server stands as the state
// kept it, with its tick and its journal, and runs on as the machine the
// state was kept from runs on: a Spectrum writing its screen, read from a
// snapshot, and a 6128 writing its screen and its second 64K. The answer
// names the firmware and the state file; the journal, the files the machine
// was built from.
#[test]
fn a_machine_stood_up_from_its_state_file_stands_as_kept_and_runs_on_alike() {
    let roms = Roms::programmed("spectrum48.rom", &spectrum_counting_on_its_screen());
    roms.write_at("cpc6128.rom", 0, &cpc_counting_in_both_64ks());
    let snapshot = roms.write("spectrum.sna", &spectrum_snapshot());
    let mut session = Session::start(&roms);
    let mut another = Session::start(&roms);
    let spectrum = session.open_from("spectrum48", &snapshot);
    session.set(&spectrum, json!({ "cpu.pc": 0 }));
    let opened = session.answer(
        "machine_open",
        json!({ "machine": "cpc6128", "drives": { "B": { "heads": 2 } } }),
    );
    assert_eq!(opened["tick"], 0);
    let cpc = opened["handle"].as_str().unwrap().to_owned();
    let two_drives = json!([{ "name": "A", "heads": 1 }, { "name": "B", "heads": 2 }]);
    for (machine, handle, drives) in [
        ("spectrum48", spectrum, json!([])),
        ("cpc6128", cpc, two_drives),
    ] {
        session.poke(&handle, json!("&9000"), "AA");
        let ran = session.run(&handle, json!({ "frames": 3 }));
        let state = keep(&mut session, &handle);
        let kept = everything(&mut session, &handle);
        let journal = session.answer("journal", json!({ "handle": handle }));
        let path = roms.0.join(format!("{machine}.state"));
        let saved = save_state(&mut session, &handle, &state, &path);
        assert_eq!(
            saved,
            json!({
                "handle": handle, "state": state, "tick": ran["tick"], "path": path,
                "sha256": sha256(&fs::read(&path).unwrap()),
            })
        );
        let stretch = json!({ "frames": 2 });
        session.run(&handle, stretch.clone());
        let ran_on = everything(&mut session, &handle);
        let opened = open_state(&mut another, machine, &path);
        let read = opened["handle"].as_str().unwrap().to_owned();
        let mut files: Vec<Value> = journal["files"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|file| file["path"].as_str().unwrap().ends_with(".rom"))
            .cloned()
            .collect();
        files.push(json!({ "path": path, "sha256": saved["sha256"] }));
        assert_eq!(opened["tick"], ran["tick"]);
        assert_eq!(opened["files"], json!(files));
        assert_eq!(opened["drives"], drives, "{machine}");
        assert!(everything(&mut another, &read) == kept, "{machine}");
        let read_journal = another.answer("journal", json!({ "handle": read }));
        for part in ["build", "files", "count", "entries"] {
            assert_eq!(read_journal[part], journal[part], "{machine}: {part}");
        }
        another.run(&read, stretch);
        assert!(everything(&mut another, &read) == ran_on, "{machine}");
    }
}

// Kept inside a chain of prefixes, a machine is written to its state file
// inside its instruction, and stood up from it there.
#[test]
fn a_machine_kept_inside_an_instruction_is_stood_up_from_its_state_file_inside_it() {
    let roms = Roms::programmed("spectrum48.rom", &[PREFIX_DD; 0x4000]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.fill(&handle, 0x4000, &[PREFIX_DD; 0xC000]);
    let ran = session.run(&handle, json!({ "ticks": 100 }));
    assert_eq!(ran["settled"], false, "{ran}");
    let state = keep(&mut session, &handle);
    let kept = everything(&mut session, &handle);
    let path = roms.0.join("inside.state");
    save_state(&mut session, &handle, &state, &path);
    session.run(&handle, json!({ "ticks": 20000 }));
    let ran_on = everything(&mut session, &handle);
    let read = open_state(&mut session, "spectrum48", &path)["handle"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(everything(&mut session, &read) == kept);
    session.run(&read, json!({ "ticks": 20000 }));
    assert!(everything(&mut session, &read) == ran_on);
}

// A state file opens with the 6845 its machine was built with, as the
// journal in it says, its line-end rooms holding the type a line end left
// there; one holding a type no CPC here is built with is refused.
#[test]
fn a_state_file_opens_with_the_6845_its_machine_was_built_with() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let opened = session.answer(
        "machine_open",
        json!({ "machine": "cpc6128", "crtc_type": 2 }),
    );
    let handle = opened["handle"].as_str().unwrap().to_owned();
    session.run(&handle, json!({ "frames": 2 }));
    assert_eq!(session.inspect(&handle, "crtc_line_end_rooms[0].type"), 2);
    let state = keep(&mut session, &handle);
    let path = roms.0.join("type 2.state");
    save_state(&mut session, &handle, &state, &path);
    let reopened = open_state(&mut session, "cpc6128", &path);
    assert_eq!(reopened["crtc_type"], 2, "{reopened}");
    let reopened = reopened["handle"].as_str().unwrap().to_owned();
    assert_eq!(session.inspect(&reopened, "crtc.type"), 2);
    let journal = session.answer("journal", json!({ "handle": reopened }));
    assert_eq!(journal["entries"][0]["arguments"]["crtc_type"], 2);
    assert!(everything(&mut session, &reopened) == everything(&mut session, &handle));
    let (mut heading, bytes) = state_file(&path);
    heading["hardware"]["cpc_t"]["crtc"]["type"] = json!(5);
    let changed = roms.0.join("type 5.state");
    state_file_written(&changed, &heading, &bytes);
    assert_eq!(
        session.refusal(
            "machine_open",
            json!({ "machine": "cpc6128", "state": changed })
        ),
        format!(
            "{} holds no crtc.type from 0 to 4; give a file that state_save wrote",
            changed.display()
        )
    );
}

// A state file is written only of a state kept, through its machine's
// handle, where no file is, and opened only as the machine it holds, on the
// build that wrote it and the firmware it was kept on, whole and as it was
// written.
#[test]
fn a_state_file_opens_only_as_written_by_this_build_on_its_firmware() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let spectrum = session.open("spectrum48");
    let cpc = session.open("cpc6128");
    let state = keep(&mut session, &spectrum);
    let path = roms.0.join("spectrum.state");
    let save =
        |handle: &str, state: &str| json!({ "handle": handle, "state": state, "path": path });
    assert_eq!(
        session.refusal("state_save", save(&spectrum, "state-9")),
        format!("no state is named state-9; states kept from {spectrum}: {state}")
    );
    assert_eq!(
        session.refusal("state_save", save(&cpc, &state)),
        format!(
            "{state} was kept from {spectrum}; restore, save, drop or compare with it through \
             that machine's handle"
        )
    );
    save_state(&mut session, &spectrum, &state, &path);
    assert_eq!(
        session.refusal("state_save", save(&spectrum, &state)),
        format!(
            "{} already exists, and files are never overwritten; give a path that names nothing \
             yet",
            path.display()
        )
    );
    let state_files = "give a file that state_save wrote";
    let opening = |machine: &str, path: &Path| json!({ "machine": machine, "state": path });
    assert_eq!(
        session.refusal(
            "machine_open",
            json!({ "machine": "spectrum48", "state": path, "snapshot": path }),
        ),
        "give snapshot or state, not both: a snapshot is loaded into a machine at power-on, and a \
         state file replaces the whole machine"
    );
    assert_eq!(
        session.refusal("machine_open", opening("cpc664", &path)),
        format!(
            "{} holds a spectrum48; open it with machine spectrum48",
            path.display()
        )
    );
    let text = roms.write("text.state", b"a line\nand another\n");
    let refused = session.refusal("machine_open", opening("spectrum48", &text));
    assert!(
        refused.starts_with(&format!(
            "{} does not begin with a state file's line of JSON: ",
            text.display()
        )) && refused.ends_with(&format!("; {state_files}")),
        "{refused}"
    );
    let unbroken = roms.write("unbroken.state", b"{}");
    assert_eq!(
        session.refusal("machine_open", opening("spectrum48", &unbroken)),
        format!(
            "{} has no line break, or a first line longer than the 33554432 bytes a state file's \
             first line holds; {state_files}",
            unbroken.display()
        )
    );
    // A first line of 32MB is read, and one a byte longer is not.
    let longest = roms.write(
        "longest.state",
        &[&[b' '; 32 * 1024 * 1024 - 2][..], b"{}\n"].concat(),
    );
    assert_eq!(
        session.refusal("machine_open", opening("spectrum48", &longest)),
        format!(
            "{} does not begin with a state file's line of JSON: missing field `format` at line \
             1 column 33554432; {state_files}",
            longest.display()
        )
    );
    let longer = roms.write(
        "longer.state",
        &[&[b' '; 32 * 1024 * 1024 - 1][..], b"{}\n"].concat(),
    );
    assert_eq!(
        session.refusal("machine_open", opening("spectrum48", &longer)),
        format!(
            "{} has no line break, or a first line longer than the 33554432 bytes a state file's \
             first line holds; {state_files}",
            longer.display()
        )
    );
    assert_eq!(
        session.refusal("machine_open", opening("spectrum48", &roms.0)),
        format!(
            "{} is not a file of at most 134217728 bytes; {state_files}",
            roms.0.display()
        )
    );
    let (heading, bytes) = state_file(&path);
    let changed = roms.0.join("changed.state");
    let changing = |session: &mut Session, change: &dyn Fn(&mut Value), tail: &[u8]| {
        let mut changed_heading = heading.clone();
        change(&mut changed_heading);
        state_file_written(&changed, &changed_heading, tail);
        session.refusal("machine_open", opening("spectrum48", &changed))
    };
    assert_eq!(
        changing(
            &mut session,
            &|heading| heading["format"] = json!("a list"),
            &bytes
        ),
        format!(
            "{} has the format \"a list\", not \"colophon-mcp state\"; {state_files}",
            changed.display()
        )
    );
    let build = session.answer("journal", json!({ "handle": spectrum }))["build"].clone();
    assert_eq!(heading["build"], build);
    assert_eq!(
        changing(
            &mut session,
            &|heading| heading["build"] = json!("0.0.0+other"),
            &bytes
        ),
        format!(
            "{} was written by build 0.0.0+other, not by this server's build {}; a state file \
             opens only on the build that wrote it, so on this build make the requests in its \
             journal again, from the files the journal names; the journal is in the file's \
             first line, as JSON",
            changed.display(),
            build.as_str().unwrap()
        )
    );
    let unhold = |problem: &str| {
        format!(
            "{} does not hold a machine this server can build: {problem}; make the machine again \
             from the requests in the journal in its first line",
            changed.display()
        )
    };
    let picture = 448 * 312;
    assert_eq!(
        changing(&mut session, &|_| {}, &bytes[..bytes.len() - 10]),
        unhold(&format!(
            "ends {} bytes into the picture, which is {picture} bytes",
            picture - 10
        ))
    );
    assert_eq!(
        changing(&mut session, &|_| {}, &[&bytes[..], &[0; 3]].concat()),
        format!(
            "{} holds 3 bytes past the buffers its first line names; {state_files}",
            changed.display()
        )
    );
    assert_eq!(
        changing(
            &mut session,
            &|heading| {
                heading["hardware"]["spectrum_t"]["cpu"]
                    .as_object_mut()
                    .unwrap()
                    .remove("pc");
            },
            &bytes
        ),
        unhold(
            "spectrum_t does not read back as given, and must hold every field of its struct in \
             the form state_save writes it"
        )
    );
    assert_eq!(
        changing(
            &mut session,
            &|heading| heading["hardware"]["spectrum_t"]["ram_size"] = json!(0x4000),
            &bytes
        ),
        unhold("ram_size is the size of the machine's RAM and cannot change; write it as it reads")
    );
    let firmware = heading["files"][0].clone();
    assert_eq!(
        changing(
            &mut session,
            &|heading| heading["files"] = json!([firmware, firmware, firmware]),
            &bytes,
        ),
        format!(
            "{} names 3 files the machine was built from, where a state of this machine names 1 or \
             2: its firmware, and at most 1 snapshot; {state_files}",
            changed.display()
        )
    );
    assert_eq!(
        changing(
            &mut session,
            &|heading| heading["tick"] = json!((1u64 << 62) + 1),
            &bytes
        ),
        format!(
            "{} holds a tick of 4611686018427387905, larger than the 4611686018427387904 a state \
             file holds; {state_files}",
            changed.display()
        )
    );
    let disc = roms.write("blank.dsk", &blank_data_disc());
    session.answer("disc_insert", json!({ "handle": cpc, "path": disc }));
    let cpcs = keep(&mut session, &cpc);
    let cpc_path = roms.0.join("cpc.state");
    save_state(&mut session, &cpc, &cpcs, &cpc_path);
    let (cpc_heading, cpc_bytes) = state_file(&cpc_path);
    // A disc is given room past its image to format every track again, a
    // revolution of 6250 bytes for each of 102 cylinders of 2 sides
    // (floppy.h), and an image of at most 16MB.
    let room = 16 * 1024 * 1024 + 102 * 2 * 6250;
    for (change, problem) in [
        (
            &(|heading: &mut Value| heading["hardware"]["cpc_t"]["gate_array"]["pen"] = json!(17))
                as &dyn Fn(&mut Value),
            "gate_array.pen selects one of the 17 inks; write 0 to 16".to_owned(),
        ),
        (
            &|heading: &mut Value| heading["hardware"]["fdc.drive"] = json!(2),
            "fdc.drive is 2, where a state file gives whether a command has chosen its drive, \
             true or false"
                .to_owned(),
        ),
        (
            &|heading: &mut Value| {
                heading["hardware"]["discs"].as_array_mut().unwrap().pop();
            },
            "discs is not an array of 2".to_owned(),
        ),
        (
            &|heading: &mut Value| {
                heading["hardware"]["discs"][0]["tracks"][0][0]["sector_count"] = json!(30)
            },
            "discs[0]: floppy_t: a formatted track's sector_count is above 29, the most sectors a \
             track holds"
                .to_owned(),
        ),
        (
            &|heading: &mut Value| {
                heading["hardware"]["discs"][0]["image_capacity"] = json!(room + 1)
            },
            format!(
                "discs[0]: floppy_t: image_capacity is {}, larger than the {room} bytes a disc's \
                 image is given",
                room + 1
            ),
        ),
    ] {
        let mut changed_heading = cpc_heading.clone();
        change(&mut changed_heading);
        state_file_written(&changed, &changed_heading, &cpc_bytes);
        assert_eq!(
            session.refusal("machine_open", opening("cpc6128", &changed)),
            unhold(&problem)
        );
    }
    let other = Roms::all();
    other.write_at("spectrum48.rom", 0x100, &[0xFF]);
    let refused = Session::start(&other).refusal("machine_open", opening("spectrum48", &path));
    let sha = |roms: &Roms| sha256(&fs::read(roms.0.join("spectrum48.rom")).unwrap());
    assert_eq!(
        refused,
        format!(
            "{} was kept on other firmware: the state's is {} ({}), and this server's is {} ({}); \
             start the server with --roms naming a directory that holds the state's firmware",
            path.display(),
            roms.0.join("spectrum48.rom").display(),
            sha(&roms),
            other.0.join("spectrum48.rom").display(),
            sha(&other)
        )
    );
}

// A page of the journal holds as many entries as fit in 8192 characters,
// each as the answer writes it, and at least one while any remain, however
// long: a poke of 4096 bytes is some 8200 characters on its own.
#[test]
fn the_journal_is_answered_a_page_at_a_time() {
    let roms = Roms::all();
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    // Entries of many lengths, so that some page's next entry would have
    // fitted a budget even a little larger than the page's.
    let lengths = [
        vec![4096; 2],
        (1..=150).collect(),
        vec![4096],
        (1..=150).rev().collect(),
    ];
    for bytes in lengths.concat() {
        session.poke(&handle, json!("&8000"), &"00".repeat(bytes));
    }
    let mut entries = Vec::new();
    let mut from = 0;
    loop {
        let journal = session.answer("journal", json!({ "handle": handle, "from": from }));
        let page: Vec<Value> = journal["entries"].as_array().unwrap().clone();
        let lengths: Vec<usize> = page
            .iter()
            .map(|entry| serde_json::to_string(entry).unwrap().chars().count())
            .collect();
        let fits = lengths.iter().sum::<usize>() <= 8192 || page.len() == 1;
        assert!(fits && !page.is_empty(), "from {from}: {lengths:?}");
        entries.extend(page);
        if journal["next"].is_null() {
            assert_eq!(journal["count"], entries.len());
            break;
        }
        let next = journal["next"].as_u64().unwrap() as usize;
        assert_eq!(next, entries.len());
        let following = session.answer("journal", json!({ "handle": handle, "from": next }));
        let first = serde_json::to_string(&following["entries"][0])
            .unwrap()
            .chars()
            .count();
        assert!(lengths.iter().sum::<usize>() + first > 8192, "from {from}");
        from = next;
    }
    assert_eq!(entries.len(), 304);
    let count = entries.len();
    let end = session.answer("journal", json!({ "handle": handle, "from": count }));
    assert_eq!(
        (end["entries"].clone(), end["next"].clone()),
        (json!([]), Value::Null)
    );
    assert_eq!(
        session.refusal("journal", json!({ "handle": handle, "from": count + 1 })),
        format!(
            "from is {}; give 0 to {count}, the number of entries in the journal of {handle}",
            count + 1
        )
    );
}

// The journal names the build and the files a machine was built from, and
// lists what stood it up and changed it, each with its arguments, addresses
// after & and paths absolute, and the tick it began at; a request refused is
// not entered. The same requests made in its order, the first of them its
// machine_open, make a machine that stands as the first stands, a branch
// abandoned by a restore left out.
#[test]
fn the_journal_made_again_makes_the_machine_again() {
    let roms = routine("cpc6128.rom", &COUNTING_FROM_9000);
    let disc = roms.write("blank.dsk", &blank_data_disc());
    let not_a_disc = roms.write("not.dsk", &[0; 512]);
    let mut session = Session::start(&roms);
    let opened = session.answer(
        "machine_open",
        json!({ "machine": "cpc6128", "crtc_type": 1, "drives": { "B": { "heads": 2 } } }),
    );
    let handle = opened["handle"].as_str().unwrap().to_owned();
    let ask = |session: &mut Session, handle: &str, tool: &str, arguments: &Value| {
        let mut arguments = arguments.clone();
        arguments["handle"] = json!(handle);
        session.answer(tool, arguments)
    };
    let mut asked = vec![(
        json!("machine_open"),
        json!({
            "machine": "cpc6128",
            "crtc_type": 1,
            "drives": { "A": { "heads": 1 }, "B": { "heads": 2 } },
        }),
        json!(0),
    )];
    let mut now = json!(0);
    for (tool, arguments) in [
        ("set", json!({ "values": { "cpu.b": 7 } })),
        ("poke", json!({ "address": "&9800", "bytes": "AABB" })),
        ("poke", json!({ "address": "ram &1C000", "bytes": "CCDD" })),
        (
            "run",
            json!({
                "ticks": 5000,
                "keys": ["Q", "(FIRE 2)"],
                "until": [{
                    "write": "&9000",
                    "to": "&90FF",
                    "when": { "address": "&9050", "bytes": "01" },
                }],
                "gather": [{
                    "write": "ram &9000",
                    "capture": { "memory": [{ "address": "ram &1C000", "length": 2 }] },
                }],
            }),
        ),
        ("disc_insert", json!({ "path": disc, "drive": "B" })),
        ("type", json!({ "text": "a\n" })),
        (
            "call",
            json!({ "address": "&0100", "values": { "cpu.a": 1, "cpu.sp": 0xC000 } }),
        ),
        ("step", json!({ "instructions": 10 })),
        (
            "run",
            json!({
                "frames": 2,
                "until": [{ "write": "&9100" }],
                "gather": [{ "write": "&9000", "to": "&9010" }],
                "gather_last": true,
                "count": [{ "write": "&9000", "to": "&90FF" }],
                "count_by": "pc",
            }),
        ),
        (
            "run",
            json!({
                "ticks": 20000,
                "gather": [{
                    "write": "&9000",
                    "to": "&9FFF",
                    "capture": { "values": ["cpu.l"], "memory": [{ "address": "&9000", "length": 4 }] },
                }],
                "count": [{ "execute": "&0000", "to": "&3FFF" }],
                "path": roms.0.join("written.jsonl"),
            }),
        ),
    ] {
        asked.push((json!(tool), arguments.clone(), now.clone()));
        let answer = ask(&mut session, &handle, tool, &arguments);
        if !answer["tick"].is_null() {
            now = answer["tick"].clone();
        }
    }
    let state = keep(&mut session, &handle);
    ask(
        &mut session,
        &handle,
        "poke",
        &json!({ "address": "&9900", "bytes": "CC" }),
    );
    restore(&mut session, &handle, &state);
    let count = session.answer("journal", json!({ "handle": handle }))["count"].clone();
    for (tool, arguments) in [
        ("set", json!({ "values": { "cpu.pc": 65536 } })),
        ("disc_insert", json!({ "path": not_a_disc })),
        (
            "call",
            json!({ "address": "&0100", "values": { "cpu.sp": 2 } }),
        ),
        ("type", json!({ "text": "£" })),
    ] {
        let mut arguments = arguments;
        arguments["handle"] = json!(handle);
        session.refusal(tool, arguments);
    }
    assert_eq!(
        session.answer("journal", json!({ "handle": handle }))["count"],
        count
    );
    asked.push((json!("run"), json!({ "ticks": 300 }), now));
    ask(&mut session, &handle, "run", &json!({ "ticks": 300 }));
    let journal = session.answer("journal", json!({ "handle": handle }));
    assert_eq!(journal["files"], opened["files"]);
    let named = session.call("machine_list", json!({}));
    assert_eq!(
        journal["build"],
        named["_meta"]["io.modelcontextprotocol/serverInfo"]["version"]
    );
    let entries = journal["entries"].as_array().unwrap().clone();
    assert_eq!(
        entries
            .iter()
            .map(|entry| (
                entry["tool"].clone(),
                entry["arguments"].clone(),
                entry["tick"].clone()
            ))
            .collect::<Vec<_>>(),
        asked
    );
    assert_eq!(entries[5]["file"]["sha256"], sha256(&blank_data_disc()));
    let again = session.answer("machine_open", entries[0]["arguments"].clone())["handle"]
        .as_str()
        .unwrap()
        .to_owned();
    // A file is written only where none is, so the request that wrote one
    // is made again at a path of its own, and writes what the first held.
    for entry in &entries[1..] {
        let mut arguments = entry["arguments"].clone();
        if !entry["written"].is_null() {
            arguments["path"] = json!(roms.0.join("written again.jsonl"));
        }
        let answer = ask(
            &mut session,
            &again,
            entry["tool"].as_str().unwrap(),
            &arguments,
        );
        if !entry["written"].is_null() {
            assert_eq!(answer["written"]["sha256"], entry["written"]["sha256"]);
        }
    }
    assert!(entries.iter().any(|entry| !entry["written"].is_null()));
    assert_eq!(
        session.run(&again, json!({ "ticks": 1 }))["tick"],
        session.run(&handle, json!({ "ticks": 1 }))["tick"]
    );
    assert!(everything(&mut session, &again) == everything(&mut session, &handle));
}

// A Spectrum's journal names the snapshot it was opened from and the tape it
// was given, each by its hash.
#[test]
fn the_journal_names_the_snapshot_and_the_tape_by_their_hashes() {
    let roms = Roms::all();
    let snapshot = spectrum_snapshot();
    let from = roms.write("spectrum.sna", &snapshot);
    let tape = program_tape(b"TEST      ", 10, &poking_program());
    let path = roms.write("program.tap", &tape);
    let mut session = Session::start(&roms);
    let handle = session.open_from("spectrum48", &from);
    session.answer("tape_insert", json!({ "handle": handle, "path": path }));
    let journal = session.answer("journal", json!({ "handle": handle }));
    assert_eq!(
        journal["entries"],
        json!([
            {
                "tick": 0,
                "tool": "machine_open",
                "arguments": { "machine": "spectrum48", "snapshot": from },
                "file": { "path": from, "sha256": sha256(&snapshot) },
            },
            {
                "tick": 0,
                "tool": "tape_insert",
                "arguments": { "path": path },
                "file": { "path": path, "sha256": sha256(&tape) },
            },
        ])
    );
}

// The journal writes every address after &, and every location as its
// memory's name and its offset after &, whatever form a request gave it in,
// so that a finding reads alike however it was asked for; a range of one
// address is that address, a port keeps its mask, and a span captured its
// length. Values set, and values captured, are kept as given.
#[test]
fn the_journal_writes_addresses_after_an_ampersand() {
    let roms = routine("spectrum48.rom", &[DI, HALT]);
    let mut session = Session::start(&roms);
    let handle = session.open("spectrum48");
    session.poke(&handle, json!(32768), "11");
    let poked = session.answer(
        "poke",
        json!({ "handle": handle, "address": "0x8001", "bytes": "22" }),
    );
    assert_eq!(poked, json!({ "address": "&8001", "length": 1 }));
    session.answer(
        "poke",
        json!({ "handle": handle, "address": "RAM #4002", "bytes": "33" }),
    );
    let capture = json!({
        "values": ["cpu.sp", "cpu.ixh"],
        "memory": [
            { "address": "#9000" },
            { "address": "cpu.sp", "length": 2 },
            { "address": "ram 0x5000" },
        ],
    });
    let ran = json!({
        "ticks": 100,
        "until": [{ "execute": "ROM #1000", "to": "rom 0x1FFF", "capture": capture }],
        "gather": [{ "write": "$9000", "to": "&9000" }, { "out": 254, "mask": 1 }],
        "gather_last": true,
        "count": [{ "in": "#FE", "mask": "0x1" }],
        "count_by": "pc",
    });
    session.run(&handle, ran);
    session.answer(
        "call",
        json!({
            "handle": handle,
            "address": 256,
            "values": { "cpu.sp": "&8000", "cpu.b": 2 },
            "count": [{ "read": "0X7FFE", "to": 32767 }],
        }),
    );
    let journal = session.answer("journal", json!({ "handle": handle }));
    let arguments: Vec<Value> = journal["entries"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|entry| entry["arguments"].clone())
        .collect();
    assert_eq!(
        arguments,
        [
            json!({ "address": "&8000", "bytes": "11" }),
            json!({ "address": "&8001", "bytes": "22" }),
            json!({ "address": "ram &4002", "bytes": "33" }),
            json!({
                "ticks": 100,
                "until": [{
                    "execute": "rom &1000",
                    "to": "rom &1FFF",
                    "capture": {
                        "values": ["cpu.sp", "cpu.ixh"],
                        "memory": [
                            { "address": "&9000", "length": 1 },
                            { "address": "cpu.sp", "length": 2 },
                            { "address": "ram &5000", "length": 1 },
                        ],
                    },
                }],
                "gather": [{ "write": "&9000" }, { "out": "&00FE", "mask": "&0001" }],
                "gather_last": true,
                "count": [{ "in": "&00FE", "mask": "&0001" }],
                "count_by": "pc",
            }),
            json!({
                "address": "&0100",
                "values": { "cpu.sp": "&8000", "cpu.b": 2 },
                "count": [{ "read": "&7FFE", "to": "&7FFF" }],
            }),
        ]
    );
}

// A relative path is taken from the server's working directory, and the
// answers and the journal name each file by its absolute path, so that a
// journal is made again from anywhere.
#[test]
fn a_relative_path_is_taken_from_the_working_directory_and_answered_absolute() {
    let roms = Roms::all();
    roms.write("spectrum.sna", &spectrum_snapshot());
    roms.write(
        "program.tap",
        &program_tape(b"TEST      ", 10, &poking_program()),
    );
    roms.write("blank.dsk", &blank_data_disc());
    let directory = roms.working_directory_of_a_server_beside();
    let mut session = Session::beside(&roms);
    let opened = session.answer(
        "machine_open",
        json!({ "machine": "spectrum48", "snapshot": "spectrum.sna" }),
    );
    let handle = opened["handle"].as_str().unwrap().to_owned();
    assert_eq!(
        (&opened["files"][0]["path"], &opened["files"][1]["path"]),
        (
            &json!(directory.join("spectrum48.rom")),
            &json!(directory.join("spectrum.sna"))
        )
    );
    let inserted = session.answer(
        "tape_insert",
        json!({ "handle": handle, "path": "program.tap" }),
    );
    assert_eq!(inserted["path"], json!(directory.join("program.tap")));
    let saved = session.answer(
        "snapshot_save",
        json!({ "handle": handle, "path": "saved.sna" }),
    );
    assert_eq!(saved["path"], json!(directory.join("saved.sna")));
    assert!(directory.join("saved.sna").is_file());
    let journal = session.answer("journal", json!({ "handle": handle }));
    assert_eq!(
        (
            &journal["entries"][0]["arguments"]["snapshot"],
            &journal["entries"][1]["arguments"]["path"]
        ),
        (
            &json!(directory.join("spectrum.sna")),
            &json!(directory.join("program.tap"))
        )
    );
    let cpc = session.open("cpc6128");
    let inserted = session.answer("disc_insert", json!({ "handle": cpc, "path": "blank.dsk" }));
    assert_eq!(inserted["path"], json!(directory.join("blank.dsk")));
    let journal = session.answer("journal", json!({ "handle": cpc }));
    assert_eq!(
        journal["entries"][1]["arguments"]["path"],
        json!(directory.join("blank.dsk"))
    );
    let refused = session.refusal(
        "machine_open",
        json!({ "machine": "spectrum48", "snapshot": "missing.sna" }),
    );
    assert!(
        refused.starts_with(&format!(
            "cannot read {}: ",
            directory.join("missing.sna").display()
        )) && refused.ends_with(&format!(
            "; give a snapshot by its path on the server's file system, and a relative path \
             starts from the server's working directory, {}",
            directory.display()
        )),
        "{refused}"
    );
}

// The firmware tier: the emulator's own fetched firmware and its command line,
// which `make test-firmware` asks for.

fn emulator() -> PathBuf {
    PathBuf::from(env!("COLOPHON_MCP_EMULATOR_DIR"))
}

fn firmware() -> PathBuf {
    let roms = emulator().join("roms");
    assert!(
        roms.join("cpc6128.rom").exists(),
        "no firmware in {}: run `make roms` in the emulator",
        roms.display()
    );
    roms
}

// The emulator's command line, run on its own firmware, which must succeed.
fn command_line<S: AsRef<OsStr>>(arguments: impl IntoIterator<Item = S>) {
    let command_line = emulator().join(format!("build/emulator{EXE_SUFFIX}"));
    assert!(
        command_line.exists(),
        "no command line at {}: run `make` in the emulator",
        command_line.display()
    );
    let output = Command::new(command_line)
        .args(arguments)
        .arg("--roms")
        .arg(firmware())
        .output()
        .expect("the command line runs");
    assert!(output.status.success(), "{output:?}");
}

// The emulator's command line runs a snapshot by its frames, which are its
// standard frames' ticks, and saves the machine as it then stands.
fn command_line_run(machine: &str, snapshot: &Path, frames: u32, saved: &Path) {
    let frames = frames.to_string();
    command_line([
        OsStr::new("run"),
        snapshot.as_os_str(),
        OsStr::new("--machine"),
        OsStr::new(machine),
        OsStr::new("--frames"),
        OsStr::new(&frames),
        OsStr::new("--save"),
        saved.as_os_str(),
    ]);
}

// Bytes as poke takes them, in pairs of hexadecimal digits.
fn digit_pairs(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02X}")).collect()
}

fn bytes_of(hexadecimal: &str) -> Vec<u8> {
    hexadecimal
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            u8::from_str_radix(std::str::from_utf8(pair).expect("ASCII"), 16).expect("a byte")
        })
        .collect()
}

// From an address to &FFFF, as the processor sees it.
fn memory_from(session: &mut Session, handle: &str, from: u32) -> Vec<u8> {
    let mut memory = Vec::new();
    for address in (from..0x10000).step_by(4096) {
        let length = u16::try_from((0x10000 - address).min(4096)).unwrap();
        memory.extend(bytes_of(&session.peek(handle, json!(address), length)));
    }
    memory
}

// The hashes the emulator's tools/fetch-roms.sh pins the firmware to, checked
// there by shasum or sha256sum, each as the server names the file.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn every_firmware_file_is_named_by_the_hash_the_emulator_pins_it_to() {
    let script = fs::read_to_string(emulator().join("tools/fetch-roms.sh")).expect("the script");
    let pins: Vec<(String, String)> = script
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let (file, hash) = (words.next()?, words.next()?);
            let pinned = file.ends_with(".rom") && hash.len() == 64;
            pinned.then(|| (file.to_owned(), hash.to_owned()))
        })
        .collect();
    assert_eq!(pins.len(), 7, "{pins:?}");
    let roms = firmware();
    let mut session = Session::reading(&roms);
    for machine in MACHINES {
        let opened = session.answer("machine_open", json!({ "machine": machine.name }));
        for file in opened["files"].as_array().expect("a list") {
            let path = PathBuf::from(file["path"].as_str().expect("a path"));
            let name = path.file_name().unwrap().to_str().unwrap();
            let (_, pinned) = pins
                .iter()
                .find(|(file, _)| file == name)
                .unwrap_or_else(|| panic!("{name} is pinned"));
            assert_eq!(file["sha256"], pinned.as_str(), "{name}");
        }
    }
}

// The firmware's own table of the 6845's registers for a 50Hz screen is what
// the 6845 holds once the firmware has started. "The Amstrad CPC CRTC
// Compendium" v1.11, ch. 4.1, https://shaker.logonsystem.eu/ACCC1.11-EN.pdf,
// gives the table's address as &5C5, which is where the 6128's ROM holds it;
// the 464's and the 664's hold it a little earlier. R14 and R15 are the
// cursor's, and kept to the widths the 6845 has.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_cpc_starts_on_the_firmwares_own_screen() {
    let roms = firmware();
    let table =
        fs::read(roms.join("cpc6128.rom")).expect("the firmware")[0x05C5..0x05C5 + 14].to_vec();
    let mut session = Session::reading(&roms);
    let handle = session.open("cpc6128");
    session.run(&handle, json!({ "frames": 100 }));
    let registers = session.inspect(&handle, "crtc.registers");
    assert_eq!(
        registers.as_array().unwrap()[..14],
        json!(table).as_array().unwrap()[..]
    );
}

// P-RAMT is the "Address of last byte of physical RAM", and FRAMES is
// "Incremented every 20ms", once a frame: ZX Spectrum BASIC programming,
// ch. 25, https://worldofspectrum.org/ZXBasicManual/zxmanchap25.html, where
// P-RAMT is at 23732 and FRAMES, three bytes with the least significant
// first, at 23672.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_spectrum_starts_with_its_system_variables_as_its_manual_gives_them() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "frames": 150 }));
    assert_eq!(session.peek(&handle, json!(23732), 2), "FFFF");
    let frames = |session: &mut Session| {
        let bytes = bytes_of(&session.peek(&handle, json!(23672), 3));
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])
    };
    let before = frames(&mut session);
    session.run(&handle, json!({ "frames": 50 }));
    assert_eq!(frames(&mut session), before + 50);
}

// A program the test writes counts through memory from &8000, through a run
// of ten frames on the server and on the emulator's command line, which must
// leave the same machine. The command line's frames are its standard frames'
// ticks, so the server runs by ticks. Every field of version 1 is held
// against it, at the places "Snapshot (.SNA) file format" gives them.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_cpc_run_from_a_snapshot_stands_where_the_command_line_leaves_it() {
    let scratch = Roms::new(&[]);
    let mut snapshot = cpc_snapshot(128, 1);
    snapshot[0x23..0x25].copy_from_slice(&0x4000u16.to_le_bytes());
    let program = [&[LD_HL, 0x00, 0x80][..], &COUNTING_LOOP].concat();
    snapshot[0x100 + 0x4000..0x100 + 0x4000 + program.len()].copy_from_slice(&program);
    let path = scratch.write("program.sna", &snapshot);
    let saved = scratch.0.join("saved.sna");
    command_line_run("cpc6128", &path, 10, &saved);
    let saved = fs::read(saved).expect("the command line's snapshot");
    let mut session = Session::reading(&firmware());
    let handle = session.open_from("cpc6128", &path);
    session.run(&handle, json!({ "ticks": 10 * CPC_FRAME_TICKS }));
    let cpu = session.inspect(&handle, "cpu");
    let byte = |at: usize| json!(saved[at]);
    let word = |at: usize| json!(u16::from_le_bytes([saved[at], saved[at + 1]]));
    for (name, value) in [
        ("f", byte(0x11)),
        ("a", byte(0x12)),
        ("c", byte(0x13)),
        ("b", byte(0x14)),
        ("e", byte(0x15)),
        ("d", byte(0x16)),
        ("l", byte(0x17)),
        ("h", byte(0x18)),
        ("r", byte(0x19)),
        ("i", byte(0x1A)),
        ("ixl", byte(0x1D)),
        ("ixh", byte(0x1E)),
        ("iyl", byte(0x1F)),
        ("iyh", byte(0x20)),
        ("sp", word(0x21)),
        ("pc", word(0x23)),
        ("im", byte(0x25)),
        ("af_", word(0x26)),
        ("bc_", word(0x28)),
        ("de_", word(0x2A)),
        ("hl_", word(0x2C)),
    ] {
        assert_eq!(cpu[name], value, "{name}");
    }
    assert_eq!(cpu["iff1"], json!(saved[0x1B] & 1 == 1));
    assert_eq!(cpu["iff2"], json!(saved[0x1C] & 1 == 1));
    let gate_array = session.inspect(&handle, "gate_array");
    assert_eq!(gate_array["pen"], byte(0x2E));
    assert_eq!(gate_array["inks"], json!(saved[0x2F..0x40]));
    assert_eq!(gate_array["mode"], json!(saved[0x40] & 0x03));
    assert_eq!(
        gate_array["lower_rom_enabled"],
        json!(saved[0x40] & 0x04 == 0)
    );
    assert_eq!(
        gate_array["upper_rom_enabled"],
        json!(saved[0x40] & 0x08 == 0)
    );
    let ppi = session.inspect(&handle, "ppi");
    assert_eq!(
        (
            &ppi["input"][0],
            &ppi["input"][1],
            &ppi["output"][2],
            &ppi["control"]
        ),
        (&byte(0x56), &byte(0x57), &byte(0x58), &byte(0x59))
    );
    assert_eq!(
        session.inspect(&handle, "crtc.address_register"),
        byte(0x42)
    );
    assert_eq!(
        session.inspect(&handle, "crtc.registers"),
        json!(saved[0x43..0x55])
    );
    assert_eq!(session.inspect(&handle, "upper_rom_number"), byte(0x55));
    assert_eq!(session.inspect(&handle, "psg.selected"), byte(0x5A));
    assert_eq!(
        session.inspect(&handle, "psg.registers"),
        json!(saved[0x5B..0x6B])
    );
    assert_eq!(session.inspect(&handle, "mmr"), json!(0xC0 | saved[0x41]));
    assert_eq!(memory_from(&mut session, &handle, 0), saved[0x100..0x10100]);
    // RAM configuration 2 puts the second 64K's four blocks in order.
    session.set(&handle, json!({ "mmr": 0xC2 }));
    assert_eq!(
        memory_from(&mut session, &handle, 0),
        saved[0x10100..0x20100]
    );
}

// The same on a Spectrum, from its 48K snapshot, whose program counter the
// command line pushes on the stack as it saves: "2 bytes of memory are
// overwritten" ("Emulator file formats"). Interrupts are on, so the ROM's
// handler runs too.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_spectrum_run_from_a_snapshot_stands_where_the_command_line_leaves_it() {
    let scratch = Roms::new(&[]);
    let mut snapshot = spectrum_snapshot();
    // Interrupt mode 1, so that the ROM's handler is the one called.
    snapshot[25] = 1;
    let program = [&[LD_HL, 0x00, 0xC0][..], &COUNTING_LOOP].concat();
    snapshot[27 + 0x8000 - 0x4000..27 + 0x8000 - 0x4000 + program.len()].copy_from_slice(&program);
    let path = scratch.write("program.sna", &snapshot);
    let saved = scratch.0.join("saved.sna");
    command_line_run("spectrum48", &path, 10, &saved);
    let saved = fs::read(saved).expect("the command line's snapshot");
    let mut session = Session::reading(&firmware());
    let handle = session.open_from("spectrum48", &path);
    session.run(&handle, json!({ "ticks": 10 * SPECTRUM_FRAME_TICKS }));
    let cpu = session.inspect(&handle, "cpu");
    let word = |at: usize| u16::from_le_bytes([saved[at], saved[at + 1]]);
    let stacked = usize::from(word(23));
    let pushed = 27 + stacked - 0x4000;
    assert_eq!(cpu["sp"], json!(stacked + 2));
    assert_eq!(cpu["pc"], json!(word(pushed)));
    for (name, value) in [
        ("hl_", word(1)),
        ("de_", word(3)),
        ("bc_", word(5)),
        ("af_", word(7)),
        ("iyl", u16::from(saved[15])),
        ("iyh", u16::from(saved[16])),
        ("ixl", u16::from(saved[17])),
        ("ixh", u16::from(saved[18])),
        ("i", u16::from(saved[0])),
        ("r", u16::from(saved[20])),
        ("im", u16::from(saved[25])),
        ("l", u16::from(saved[9])),
        ("h", u16::from(saved[10])),
        ("e", u16::from(saved[11])),
        ("d", u16::from(saved[12])),
        ("c", u16::from(saved[13])),
        ("b", u16::from(saved[14])),
        ("f", u16::from(saved[21])),
        ("a", u16::from(saved[22])),
    ] {
        assert_eq!(cpu[name], json!(value), "{name}");
    }
    assert_eq!(cpu["iff2"], json!(saved[19] & 0b100 != 0));
    assert_eq!(session.inspect(&handle, "ula.border"), json!(saved[26]));
    let mut memory = memory_from(&mut session, &handle, 0x4000);
    let mut expected = saved[27..].to_vec();
    for at in [pushed - 27, pushed - 26] {
        memory[at] = 0;
        expected[at] = 0;
    }
    assert_eq!(memory, expected);
}

// A .z80 and a .szx, which neither the server nor the command line writes,
// are opened by each and run, and each saves the machine alike: Mark
// Woodmass's IFF2 Bug as a 48K's .z80, and Richard and Tim Butler's 128K
// timing tests as a .szx a +2 opens, both as the emulator's programs tier
// fetches them (its tools/fetch-programs.sh). The command line runs a
// Spectrum's frame as its ULA's frame's ticks (its cli/main.c,
// spectrum_run_frames).
#[test]
#[ignore = "needs the emulator's fetched firmware and programs and its command line: make test-firmware"]
fn a_z80_and_a_szx_run_to_where_the_command_line_runs_them() {
    let scratch = Roms::new(&[]);
    let mut session = Session::reading(&firmware());
    for (machine, file, frame) in [
        ("spectrum48", "iff2bug.z80", SPECTRUM_FRAME_TICKS),
        ("spectrumplus2", "butler128.szx", PLUS2_FRAME_TICKS),
    ] {
        let path = emulator().join("test/data/programs").join(file);
        let theirs = scratch.0.join(format!("{machine}-command-line.sna"));
        command_line_run(machine, &path, 10, &theirs);
        let handle = session.open_from(machine, &path);
        session.run(&handle, json!({ "ticks": 10 * frame }));
        let ours = scratch.0.join(format!("{machine}-server.sna"));
        session.answer("snapshot_save", json!({ "handle": handle, "path": ours }));
        let saved = fs::read(&ours).expect("the server's snapshot");
        assert!(saved[27..].iter().any(|byte| *byte != 0), "{machine}");
        assert!(
            saved == fs::read(&theirs).expect("the command line's"),
            "{machine}"
        );
    }
}

// MASK-INT, the 48K ROM's handler of the frame's interrupt, counts the frames
// with LD ($5C78),HL at &003E, whose instruction ends at &0041: "The lower
// two bytes of the frame counter (FRAMES) are incremented every 20 ms" (The
// Complete Spectrum ROM Disassembly, as SkoolKit gives it,
// https://skoolkid.github.io/rom/asm/0038.html).
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn the_spectrums_frame_count_is_written_by_its_interrupt_handler() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "frames": 150 }));
    let frames = json!([{ "write": "&5C78", "to": "&5C79" }]);
    let gathered = session.run(&handle, json!({ "frames": 2, "gather": frames }));
    let writes: Vec<_> = seen(&gathered["gathered"])
        .into_iter()
        .map(|(kind, address, _, pc)| (kind, address, pc))
        .collect();
    let handler = Some(0x003E);
    assert_eq!(
        writes,
        [
            ("write", 0x5C78, handler),
            ("write", 0x5C79, handler),
            ("write", 0x5C78, handler),
            ("write", 0x5C79, handler),
        ],
        "{gathered}"
    );
    let stopped = session.run(&handle, json!({ "frames": 2, "until": frames }));
    assert_eq!(
        (&stopped["stopped"], &stopped["pc"]),
        (&json!("matched"), &ampersand(0x0041)),
        "{stopped}"
    );
}

// The frame's interrupt is answered at &0038 once a frame, and MASK-INT
// writes FRAMES from &003E once each time; FRAMES is "incremented every 20
// ms" (The Complete Spectrum ROM Disassembly, 0038). Counted over fifty
// frames, both are fifty, and FRAMES is fifty on. Between the first of each,
// PUSH AF, PUSH HL, LD HL,(nn) and INC HL take 11, 11, 16 and 6 T-states
// (UM0080): fetched from the ROM, and reading FRAMES a few dozen T-states
// after the interrupt, long before "cycle 14335", the first at which the ULA
// delays the processor, since "when the border is being drawn ... no delays
// occur" (comp.sys.sinclair FAQ, 16K/48K reference). The two instructions
// counted are PUSH AF and LD (nn),HL.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn the_spectrums_interrupt_handler_is_counted_once_a_frame() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "frames": 150 }));
    let frames = |session: &mut Session| {
        u16::from_str_radix(&session.peek(&handle, json!("&5C78"), 2), 16)
            .map(u16::swap_bytes)
            .expect("FRAMES")
    };
    let before = frames(&mut session);
    let ran = session.run(
        &handle,
        json!({ "frames": 50, "count": [{ "execute": "&0038" }, { "execute": "&003E" }] }),
    );
    let first = ran["counted"][0]["tick"].as_u64().unwrap();
    assert_eq!(
        ran["counted"],
        json!([
            { "tick": first, "execute": "&0038", "bytes": "F5", "count": 50 },
            { "tick": first + 11 + 11 + 16 + 6, "execute": "&003E", "bytes": "22785C", "count": 50 },
        ]),
        "{ran}"
    );
    assert_eq!(frames(&mut session), before.wrapping_add(50));
}

// The Gate Array raises an interrupt each time R52 has counted 52 HSYNCs
// ("The Amstrad CPC CRTC Compendium" v1.11, ch. 27.3.1,
// https://shaker.logonsystem.eu/ACCC1.11-EN.pdf), and the firmware's standard
// frame is 312 lines (ch. 4.1), so it holds six; in interrupt mode 1 the
// processor takes each at &0038 (UM0080).
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_cpc_takes_six_interrupts_a_frame() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("cpc6128");
    session.run(&handle, json!({ "frames": 100 }));
    let gathered = session.run(
        &handle,
        json!({ "frames": 10, "gather": [{ "execute": "&0038" }] }),
    );
    assert_eq!(gathered["stopped"], "frames", "{gathered}");
    assert_eq!(seen(&gathered["gathered"]).len(), 60, "{gathered}");
}

// What the firmware writes to the 6845 first, as it starts, is its own table
// for a 50Hz screen at &05C5 (Compendium ch. 4.1), all sixteen registers of it,
// "starting with register 15, then down to 0", each with the OUT (C),A at
// &05BC: "write data to selected CRTC register" (Machine.asm, &05B4 to &05C0,
// in Bread80's unassembly of the 6128's firmware,
// https://github.com/Bread80/CPC6128-Firmware-Source). The 464's and the
// 664's firmware load the same table the same way, from an OUT (C),A of their
// own.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn the_firmware_writes_the_6845_its_own_table() {
    let roms = firmware();
    let table: Vec<u64> = fs::read(roms.join("cpc6128.rom")).expect("the firmware")
        [0x05C5..0x05C5 + 16]
        .iter()
        .map(|&value| u64::from(value))
        .collect();
    let mut session = Session::reading(&roms);
    for machine in ["cpc464", "cpc664", "cpc6128"] {
        let handle = session.open(machine);
        let ran = session.run(
            &handle,
            json!({ "ticks": CPC_FRAME_TICKS, "gather": [{ "crtc": 0, "to": 31 }] }),
        );
        let written = crtc_writes(&ran["gathered"]);
        assert!(written.len() >= 16, "{machine}: {ran}");
        let pc = written[0].2;
        let loaded: Vec<(u64, u64, u64)> = (0..16)
            .rev()
            .map(|register| (register, table[register as usize], pc))
            .collect();
        assert_eq!(written[..16], loaded, "{machine}");
        if machine == "cpc6128" {
            assert_eq!(pc, 0x05BC);
        }
        assert_eq!(session.peek(&handle, json!(pc), 2), "ED79", "{machine}");
    }
}

// PIXEL-ADD, at &22AA in the 48K ROM, "is entered with the co-ordinates of a
// pixel in the BC register pair and returns with HL holding the address of
// the display file byte which contains that pixel and A pointing to the
// position of the pixel within the byte": B is the y, C the x, and A "C mod
// 8" (The Complete Spectrum ROM Disassembly, as SkoolKit gives it,
// https://skoolkid.github.io/rom/asm/22AA.html). Its first instructions
// take B from 175, so y 175 is the picture's top line, whose first byte is
// "the first byte of the screen (16384)" (comp.sys.sinclair FAQ, 16K/48K
// reference); from &22BC to &22C6 it makes L from that line and C divided
// by 8, so x 13 lies in the line's second byte.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_spectrum_rom_routine_called_returns_what_its_disassembly_says() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "frames": 150 }));
    let before = session.inspect(&handle, "cpu");
    let called = session.answer(
        "call",
        json!({
            "handle": handle,
            "address": "&22AA",
            "values": { "cpu.b": 175, "cpu.c": 13 },
        }),
    );
    let pc = u16::try_from(before["pc"].as_u64().unwrap()).unwrap();
    assert_eq!(
        (&called["stopped"], &called["pc"]),
        (&json!("returned"), &ampersand(pc)),
        "{called}"
    );
    let cpu = session.inspect(&handle, "cpu");
    assert_eq!(
        (&cpu["h"], &cpu["l"], &cpu["a"]),
        (&json!(0x40), &json!(0x01), &json!(5))
    );
    assert_eq!(cpu["sp"], before["sp"]);
}

// CL-LINE, at &0E44 in the 48K ROM, "will clear the bottom B lines of the
// display", and CL-ALL calls it with B &18 to "'clear' the 24 lines of the
// display" (The Complete Spectrum ROM Disassembly, as SkoolKit gives it,
// https://skoolkid.github.io/rom/asm/0E44.html and
// https://skoolkid.github.io/rom/asm/0DAF.html), the 6912 bytes the ULA
// reads to display the screen (comp.sys.sinclair FAQ, 16K/48K reference,
// https://worldofspectrum.org/faq/reference/48kreference.htm). For each of
// the eight pixel lines and each of the three thirds, LD (HL),$00 at &0E59
// clears "the first character", from &4000, where CL-ADDR at &0E9B puts the
// top line, and LDIR at &0E5C "all the other characters", 255 more of the
// 256 "for a 'third'", 6144 bytes; CL-ATTR at &0E88 finds the first
// attribute at &5800 and thirty-two to a line, 768, and LD (HL),A at &0E80
// sets the first and LDIR at &0E82 "all the attribute bytes" after it.
// Counted by pc, the writes to the screen are those four instructions, each
// first writing where the disassembly says. Each instruction counted keeps
// the bytes the ROM holds there, BIT 0,(IY+$02) among them, its opcode after
// its displacement, and the routine ends with POP BC, LD C,$21 and RET.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_count_by_pc_names_the_instructions_that_clear_the_spectrums_screen() {
    let roms = firmware();
    let rom = fs::read(roms.join("spectrum48.rom")).expect("the firmware");
    let mut session = Session::reading(&roms);
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "frames": 150 }));
    let routine = json!([{ "execute": "&0E44", "to": "&0E87" }]);
    let called = session.answer(
        "call",
        json!({
            "handle": handle,
            "address": "&0E44",
            "values": { "cpu.b": 24 },
            "count": [{ "execute": "&0E44", "to": "&0E87" }, { "write": "&4000", "to": "&5AFF" }],
            "count_by": "pc",
            "gather": routine,
            "gather_last": true,
        }),
    );
    assert_eq!(called["stopped"], "returned", "{called}");
    let counted = told(&called["counted"]);
    let writes: Vec<(u64, Option<u64>, u64)> = counted
        .iter()
        .filter(|told| KINDS[told.kind] == "write")
        .map(|told| (told.address, told.pc, told.count))
        .collect();
    assert_eq!(
        writes,
        [
            (0x4000, Some(0x0E59), 24),
            (0x4001, Some(0x0E5C), 6120),
            (0x5800, Some(0x0E80), 1),
            (0x5801, Some(0x0E82), 767),
        ],
        "{called}"
    );
    let instructions: BTreeMap<u64, &str> = called["counted"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|counted| {
            let address = after_ampersand(counted.get("execute")?, 4);
            Some((address, counted["bytes"].as_str().unwrap()))
        })
        .collect();
    for (&address, &bytes) in &instructions {
        let start = usize::try_from(address).unwrap();
        let held = &rom[start..start + bytes.len() / 2];
        assert_eq!(bytes_of(bytes), held, "&{address:04X}");
    }
    for (address, bytes) in [
        (0x0E44, "C5"),
        (0x0E45, "CD9B0E"),
        (0x0E59, "3600"),
        (0x0E5C, "EDB0"),
        (0x0E74, "3A8D5C"),
        (0x0E77, "FDCB0246"),
    ] {
        assert_eq!(instructions.get(&address), Some(&bytes), "&{address:04X}");
    }
    let gathered = seen(&called["gathered"]);
    assert_eq!(gathered.len(), 128, "{called}");
    let ending: Vec<u64> = gathered[125..].iter().map(|seen| seen.1).collect();
    assert_eq!(ending, [0x0E84, 0x0E85, 0x0E87], "{called}");
}

// CL-LINE, at &0E44 in the 48K ROM, is followed by the two routines it calls,
// CL-ATTR at &0E88 and CL-ADDR at &0E9B, whose RET is at &0EAB; CL-LINE's JR
// Z at &0E7B, after BIT 0,(IY+$02), jumps over LD A,($5C48) at &0E7D to &0E80
// "if handling the main part of the screen (bit 0 of TV-FLAG reset)" (The
// Complete Spectrum ROM Disassembly, as SkoolKit gives it,
// https://skoolkid.github.io/rom/asm/0E44.html). Its source,
// https://github.com/skoolkid/rom/blob/20261111/sources/rom.skool, puts
// TV-FLAG at &5C3C and lists thirty-seven instructions from &0E44 to &0E7B
// and thirty-seven from &0E80 to &0EAB. Called with B 24 and that bit reset,
// the routine runs each of them, so a count by range finds the two runs of
// instructions, and the 6912 bytes it clears, those the ULA reads to display
// the screen (comp.sys.sinclair FAQ, 16K/48K reference,
// https://worldofspectrum.org/faq/reference/48kreference.htm), each written
// once.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_count_by_range_finds_the_stretches_of_code_that_clear_the_spectrums_screen() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "frames": 150 }));
    let tv_flag = bytes_of(&session.peek(&handle, json!("&5C3C"), 1))[0] & !1;
    session.poke(&handle, json!("&5C3C"), &format!("{tv_flag:02X}"));
    let called = session.answer(
        "call",
        json!({
            "handle": handle,
            "address": "&0E44",
            "values": { "cpu.b": 24 },
            "count": [{ "execute": "&0E44", "to": "&0EAB" }, { "write": "&4000", "to": "&5AFF" }],
            "count_by": "range",
        }),
    );
    assert_eq!(called["stopped"], "returned", "{called}");
    let mut ranges = called["ranges"].clone();
    for range in ranges.as_array_mut().unwrap() {
        if range.get("execute").is_some() {
            range.as_object_mut().unwrap().remove("count");
        }
    }
    assert_eq!(
        ranges,
        json!([
            { "execute": "&0E44", "to": "&0E7B", "places": 37 },
            { "execute": "&0E80", "to": "&0EAB", "places": 37 },
            { "write": "&4000", "to": "&5AFF", "places": 6912, "count": 6912 },
        ]),
        "{called}"
    );
}

// The Complete Spectrum ROM Disassembly (rom.skool, as SkoolKit's author
// keeps it, https://github.com/skoolkid/rom/blob/20261111/sources/rom.skool)
// gives three routines of the 48K ROM and every place that names each:
// STACK_BC, at &2D2B, called at &2601, jumped to at &2CB5, &34E4 and &3677,
// and loaded by LD HL at &34B6; e_to_fp, at &2D4F, jumped to at &2D18,
// called at &2E36 and &2E6A, and entered in the calculator's table at &334F;
// and COPY_BUFF, at &0ECD, jumped to by JP NZ at &0A53 and called at &0B8E
// and by CALL NZ at &130C. Each address's two bytes, low first, are found
// after each opcode and at the table's entry, and nowhere else in the ROM.
// The ROM ends its keywords and its messages with bit 7 set, RANDOMIZE at
// &01E4 and NEXT without FOR at &1394 among them, and the 6128's cassette
// manager each word of its messages, "Press", the first, at &2935
// (Cassette.asm, in Bread80's unassembly of the firmware,
// https://github.com/Bread80/CPC6128-Firmware-Source).
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn find_finds_what_the_firmwares_listings_say_is_there() {
    let mut session = Session::reading(&firmware());
    let spectrum = session.open("spectrum48");
    let cpc = session.open("cpc6128");
    let mut find = |handle: &str, sought: Value| {
        let mut arguments = sought;
        arguments["handle"] = json!(handle);
        arguments["to"] = json!("&3FFF");
        let found = session.answer("find", arguments);
        assert_eq!(found["count"], found["addresses"].as_array().unwrap().len());
        found["addresses"].clone()
    };
    for (bytes, operands) in [
        ("2B 2D", vec![0x2602, 0x2CB6, 0x34B7, 0x34E5, 0x3678]),
        ("4F 2D", vec![0x2D19, 0x2E37, 0x2E6B, 0x334F]),
        ("CD 0E", vec![0x0A54, 0x0B8F, 0x130D]),
    ] {
        let operands: Vec<Value> = operands.into_iter().map(ampersand).collect();
        assert_eq!(find(&spectrum, json!({ "bytes": bytes })), json!(operands));
    }
    assert_eq!(
        find(&spectrum, json!({ "text": "RANDOMIZE" })),
        json!(["&01E4"])
    );
    assert_eq!(
        find(&spectrum, json!({ "text": "NEXT without FOR" })),
        json!(["&1394"])
    );
    assert_eq!(find(&cpc, json!({ "text": "Press" })), json!(["&2935"]));
}

// A foreground pixel is "set to the pen ink" and, "In the default mode,
// opaque mode, background pixels are set to the paper ink" (SOFT 968,
// section 4.6). TXT CUR DISABLE, &BB7E, keeps the cursor blob off the screen,
// TXT SET PEN, &BB90, and TXT SET PAPER, &BB96, set pen 1 and paper 0, TXT
// SET CURSOR, &BB75, takes "the required logical column" 21 and "the required
// logical row" 13, where "Row 1, column 1 is the top left corner of the
// window", the whole screen here, and TXT WR CHAR, &BB5D, prints "at the
// cursor position of the currently selected stream" (their entries, section
// 15). With an A's matrix found as cpc_font finds it, and the screen as
// cpc_text reads it, R12 &30 and R13 0, the A's lines start at &C3E8,
// 12 * 80 + 20 * 2 past &C000, each &800 below the last, and pen 1 is a
// mode 1 pixel's low bit, so a line's left four pixels are bits 7 to 4 of
// its first byte and its right four those of the next. A second machine
// made alike, but not written to, holds what the first held before.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn compare_lists_the_bytes_a_character_written_on_the_screen_changes() {
    let rom = fs::read(firmware().join("cpc6128.rom")).expect("the firmware");
    let mut session = Session::reading(&firmware());
    let ready = |session: &mut Session| {
        let handle = session.open("cpc6128");
        session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
        for (address, values) in [
            ("&BB7E", json!({})),
            ("&BB90", json!({ "cpu.a": 1 })),
            ("&BB96", json!({ "cpu.a": 0 })),
            ("&BB75", json!({ "cpu.h": 21, "cpu.l": 13 })),
            ("&BBA5", json!({ "cpu.a": 0x41 })),
        ] {
            let called = session.answer(
                "call",
                json!({ "handle": handle, "address": address, "values": values }),
            );
            assert_eq!(called["stopped"], "returned", "{address}: {called}");
        }
        handle
    };
    let written = ready(&mut session);
    let unwritten = ready(&mut session);
    assert_eq!(session.inspect(&written, "gate_array.mode"), 1);
    let registers = session.inspect(&written, "crtc.registers");
    assert_eq!([&registers[12], &registers[13]], [&json!(0x30), &json!(0)]);
    let cpu = session.inspect(&written, "cpu");
    assert_eq!(
        cpu["f"].as_u64().unwrap() & 1,
        0,
        "the matrix is in the ROM"
    );
    let matrix =
        usize::try_from(cpu["h"].as_u64().unwrap() * 256 + cpu["l"].as_u64().unwrap()).unwrap();
    let before = keep(&mut session, &written);
    let called = session.answer(
        "call",
        json!({ "handle": written, "address": "&BB5D", "values": { "cpu.a": 0x41 } }),
    );
    assert_eq!(called["stopped"], "returned", "{called}");
    let mut runs: Vec<(u16, Vec<u8>)> = Vec::new();
    for (line, row) in (0..).zip(&rom[matrix..matrix + 8]) {
        for (offset, byte) in (0..).zip([row & 0xF0, (row & 0x0F) << 4]) {
            let address = 0xC3E8 + 0x800 * line + offset;
            match runs.last_mut() {
                _ if byte == 0 => {}
                Some((start, bytes)) if *start + bytes.len() as u16 == address => bytes.push(byte),
                _ => runs.push((address, vec![byte])),
            }
        }
    }
    let count: usize = runs.iter().map(|(_, bytes)| bytes.len()).sum();
    assert!(count > 0, "an A has pixels");
    let differences: Vec<Value> = runs
        .iter()
        .map(|(ram, bytes)| {
            json!({
                "location": format!("ram &{ram:04X}"),
                "bytes": bytes.iter().map(|byte| format!("{byte:02X}")).collect::<String>(),
                "against": "00".repeat(bytes.len()),
            })
        })
        .collect();
    let screen = json!({ "differences": differences, "count": count });
    assert_eq!(
        compare(
            &mut session,
            &written,
            json!({ "state": before, "location": "ram &C000", "to": "ram &FFFF" })
        ),
        screen
    );
    assert_eq!(
        compare(
            &mut session,
            &written,
            json!({ "other": unwritten, "location": "ram &C000", "to": "ram &FFFF" })
        ),
        screen
    );
    let whole = compare(&mut session, &written, json!({ "state": before }));
    assert!(whole["count"].as_u64().unwrap() > count as u64, "{whole}");
    assert_eq!(
        compare(&mut session, &written, json!({ "other": unwritten })),
        whole
    );
}

// The restarts of the firmware's extended jumps and calls (SOFT 968, 18).
const LOW_JUMP: u8 = 0xCF;
const FAR_CALL: u8 = 0xDF;
const FIRM_JUMP: u8 = 0xEF;

// A listing names the jumpblock entries each CPC's firmware sets up, as the
// machine holds them once started (SOFT 968, 14):
// - The main jumpblock, from &BB00, holds a LOW JUMP at each entry, or a FAR
//   CALL where AMSDOS has patched one, until a FIRM JUMP begins the maths
//   entries. Every one is named but the last, the line editor's, which
//   SOFT 968 does not list: EDIT, entry 202 at &BD5E, in the 6128's
//   (JumpRestore.asm, in Bread80's unassembly of the firmware,
//   https://github.com/Bread80/CPC6128-Firmware-Source).
// - The indirections, from &BDCD, each hold a JP, and every one is named.
// - The high kernel jumpblock's entries "are not all jump instructions, some
//   entries are the start of routines": its first eleven hold a JP, KL POLL
//   SYNCHRONOUS begins a routine at &B921, and KL SCAN NEEDED is named where
//   an instruction begins at &B92A as the listing reads on from &B921.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_listing_names_the_jumpblock_entries_each_cpcs_firmware_sets_up() {
    let mut session = Session::reading(&firmware());
    for machine in ["cpc464", "cpc664", "cpc6128"] {
        let handle = session.open(machine);
        session.run(&handle, json!({ "frames": 100 }));
        let jumpblocks = bytes_of(&session.peek(&handle, json!("&B900"), 0x500));
        let at = |address: u16| jumpblocks[usize::from(address - 0xB900)];
        let mut entries: BTreeSet<u16> = (0xB900..0xB921)
            .step_by(3)
            .filter(|address| at(*address) == JP)
            .collect();
        entries.insert(0xB921);
        let polling = session.answer(
            "disassemble",
            json!({ "handle": handle, "address": "&B921", "instructions": 8 }),
        );
        if polling["instructions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|instruction| instruction["address"] == "&B92A")
        {
            entries.insert(0xB92A);
        }
        let main: Vec<u16> = (0xBB00..)
            .step_by(3)
            .take_while(|address| matches!(at(*address), LOW_JUMP | FAR_CALL))
            .collect();
        let after = main.last().unwrap() + 3;
        assert_eq!(at(after), FIRM_JUMP, "{machine}: &{after:04X}");
        entries.extend(&main[..main.len() - 1]);
        entries.extend(
            (0xBDCD..0xBE00)
                .step_by(3)
                .take_while(|address| at(*address) == JP),
        );
        let calls: String = (0xB900..0xBE00)
            .map(|address: u16| digit_pairs(&[&[CALL][..], &address.to_le_bytes()].concat()))
            .collect();
        session.poke(&handle, json!("&4000"), &calls);
        let mut named = BTreeSet::new();
        for page in 0..5 {
            let listed = session.answer(
                "disassemble",
                json!({ "handle": handle, "address": 0x4000 + 768 * page, "instructions": 256 }),
            );
            for instruction in listed["instructions"].as_array().unwrap() {
                if instruction.get("firmware").is_some() {
                    named.insert(
                        0xB900 + (after_ampersand(&instruction["address"], 4) - 0x4000) / 3,
                    );
                }
            }
        }
        let entries: BTreeSet<u64> = entries.into_iter().map(u64::from).collect();
        assert_eq!(named, entries, "{machine}");
    }
}

// Each CPC's main jumpblock is a run of LOW JUMPs and FAR CALLs three bytes
// apart, as the test above finds it, and the firmware's restarts stand in the
// RAM beneath the lower ROM as in the ROM, so a listing of as many
// instructions as the jumpblock has entries keeps to them all, through the
// ROM and beneath it alike: each restart, then the word after it.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_listing_keeps_to_the_entries_of_each_cpcs_main_jumpblock() {
    let mut session = Session::reading(&firmware());
    for machine in ["cpc464", "cpc664", "cpc6128"] {
        let handle = session.open(machine);
        session.run(&handle, json!({ "frames": 100 }));
        let jumpblock = bytes_of(&session.peek(&handle, json!("&BB00"), 0x300));
        let entries = jumpblock
            .iter()
            .step_by(3)
            .take_while(|restart| matches!(**restart, LOW_JUMP | FAR_CALL))
            .count();
        for (lower_rom_enabled, form, from) in [
            (true, "address", "&BB00"),
            (false, "address", "&BB00"),
            (true, "location", "ram &BB00"),
        ] {
            session.set(
                &handle,
                json!({ "gate_array.lower_rom_enabled": lower_rom_enabled }),
            );
            let arguments = json!({ "handle": handle, "address": from, "instructions": entries });
            let listed = session.answer("disassemble", arguments);
            let listed = listed["instructions"].as_array().unwrap();
            assert_eq!(listed.len(), 2 * entries, "{machine}");
            for (number, instruction) in listed.iter().enumerate() {
                let entry = number / 2 * 3;
                let (offset, text) = match (number % 2, jumpblock[entry]) {
                    (0, LOW_JUMP) => (entry, "RST &08".to_owned()),
                    (0, FAR_CALL) => (entry, "RST &18".to_owned()),
                    (0, restart) => panic!("{machine}: &{restart:02X} at &BB{entry:02X}"),
                    _ => {
                        let word = u16::from_le_bytes([jumpblock[entry + 1], jumpblock[entry + 2]]);
                        (entry + 1, format!("DEFW &{word:04X}"))
                    }
                };
                let at = format!("&{:04X}", 0xBB00 + offset);
                let at = if form == "location" {
                    format!("ram {at}")
                } else {
                    at
                };
                assert_eq!(
                    (&instruction[form], &instruction["text"]),
                    (&json!(at), &json!(text)),
                    "{machine}, lower ROM enabled {lower_rom_enabled}, {form}"
                );
            }
        }
    }
}

// MC SOUND REGISTER, at &BD34, takes "the sound chip register number" in A
// and "the data to send" in C (SOFT 968, The Amstrad 6128 Firmware Manual,
// https://archive.org/details/SOFT968TheAmstrad6128FirmwareManual, entry
// 188), and writes it with an OUT (C),A after OR &80, at &087D in the 6128's
// firmware: "PSG will write the data at PPI port A into the currently
// selected register" (Bread80's unassembly of it, Machine.asm,
// https://github.com/Bread80/CPC6128-Firmware-Source). R1, the coarse tune,
// "stores the most significant 4 bits of the period" (SOFT 968, Appendix
// IX).
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_cpc_writes_its_psg_where_its_firmware_writes() {
    let mut session = Session::reading(&firmware());
    for machine in ["cpc464", "cpc664", "cpc6128"] {
        let handle = session.open(machine);
        session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
        let called = session.answer(
            "call",
            json!({
                "handle": handle,
                "address": "&BD34",
                "values": { "cpu.a": 1, "cpu.c": 255 },
                "gather": [{ "psg": 0, "to": 15 }],
            }),
        );
        assert_eq!(called["stopped"], "returned", "{machine}: {called}");
        let written = psg_writes(&called["gathered"]);
        let [(1, 0xFF, pc)] = written[..] else {
            panic!("{machine}: {called}");
        };
        if machine == "cpc6128" {
            assert_eq!(pc, 0x087D);
        }
        assert_eq!(
            session.peek(&handle, json!(pc - 2), 4),
            "F680ED79",
            "{machine}"
        );
        assert_eq!(
            session.inspect(&handle, "psg.registers[1]"),
            0x0F,
            "{machine}"
        );
    }
}

// MC SCREEN OFFSET, at &BD1F, takes "the new screen base" in A and "the new
// screen offset" in HL (SOFT 968, The Amstrad 6128 Firmware Manual,
// https://archive.org/details/SOFT968TheAmstrad6128FirmwareManual, entry
// 181). At &07C0 the 6128's firmware makes R12 of the base's top two bits,
// RRCA twice and AND &30, and H's bits 2 and 1, RRA and AND &03, and writes it
// at &07D1; and R13 of H's bit 0 above L's top seven, RRA from H into RRA of
// L, and writes it at &07DC (Machine.asm, in Bread80's unassembly of it,
// https://github.com/Bread80/CPC6128-Firmware-Source).
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn mc_screen_offset_writes_the_6845s_start_address() {
    let mut session = Session::reading(&firmware());
    for machine in ["cpc464", "cpc664", "cpc6128"] {
        let handle = session.open(machine);
        session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
        for (base, offset, written) in [(0xC0, 0x07FE, [0x33, 0xFF]), (0x40, 0x0050, [0x10, 0x28])]
        {
            let called = session.answer(
                "call",
                json!({
                    "handle": handle,
                    "address": "&BD1F",
                    "values": { "cpu.a": base, "cpu.h": offset >> 8, "cpu.l": offset & 0xFF },
                    "gather": [{ "crtc": 0, "to": 31 }],
                }),
            );
            assert_eq!(called["stopped"], "returned", "{machine}: {called}");
            let registers: Vec<(u64, u64)> = crtc_writes(&called["gathered"])
                .iter()
                .map(|(register, value, _)| (*register, *value))
                .collect();
            assert_eq!(registers, [(12, written[0]), (13, written[1])], "{machine}");
            if machine == "cpc6128" {
                let pcs: Vec<u64> = crtc_writes(&called["gathered"])
                    .iter()
                    .map(|(_, _, pc)| *pc)
                    .collect();
                assert_eq!(pcs, [0x07D1, 0x07DC]);
            }
            assert_eq!(session.inspect(&handle, "crtc.registers[12]"), written[0]);
            assert_eq!(session.inspect(&handle, "crtc.registers[13]"), written[1]);
        }
    }
}

// TXT OUTPUT, the firmware's entry for a character or a control code to the
// screen, is at &13FE of the 6128's lower ROM and hands A on to IND: TXT OUT
// ACTION, which takes it with LD C,A (Text.asm, &13FE to &140A, in Bread80's
// unassembly of the firmware, https://github.com/Bread80/CPC6128-Firmware-Source).
// A PRINT entered with RETURN passes it, one call at a time, the carriage
// return and line feed that end the line typed, each character the PRINT
// prints and the two that end its line, and BASIC's Ready, which a capture
// of A at each call reads back.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn basic_prints_through_txt_output_a_character_at_a_time() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("cpc6128");
    session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
    session.answer(
        "type",
        json!({ "handle": handle, "text": "PRINT \"COLOPHON\"" }),
    );
    let ran = session.run(
        &handle,
        json!({
            "frames": 10,
            "keys": ["RETURN"],
            "gather": [{ "execute": "lower rom &13FE", "capture": { "values": ["cpu.a"] } }],
        }),
    );
    let printed: String = ran["gathered"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seen| char::from(seen["captured"]["values"]["cpu.a"].as_u64().unwrap() as u8))
        .collect();
    assert_eq!(printed, "\r\nCOLOPHON\r\nReady\r\n", "{ran}");
}

// The 6128's firmware starts BASIC at &C006 of ROM 0, "execution address
// for BASIC" (Kernel.asm, &007D, in Bread80's unassembly of it,
// https://github.com/Bread80/CPC6128-Firmware-Source), and KL ROM WALK
// selects each ROM from 15 down, "get ROM class" at &C000 (&033C), and calls
// &C006 of each background ROM (&0346), passing by the foreground ROM, 0;
// "if no ROM at this address then we'll get ROM 0 (BASIC)". AMSDOS, ROM 7,
// has &01 at &C000 and its init at &C006, JP &C1BC (Kevin Thacker's AMSDOS
// disassembly, https://web.archive.org/web/20260721051000/https://cpctech.cpcwiki.de/docs/amsdos.asm). Counted, &C006
// is a place in each ROM.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_6128s_firmware_walks_its_roms_where_its_listing_does() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("cpc6128");
    let ran = session.run(
        &handle,
        json!({
            "frames": 150,
            "gather": [{ "execute": "&C006" }, { "read": "&C000" }],
            "count": [{ "execute": "&C006" }],
        }),
    );
    let gathered = timeless(&ran["gathered"]);
    let started: Vec<&Value> = gathered
        .iter()
        .filter(|seen| seen.get("execute").is_some())
        .collect();
    assert_eq!(
        started,
        [
            &json!({ "execute": "&C006", "location": "upper rom 0 &0006" }),
            &json!({ "execute": "&C006", "location": "upper rom 7 &0006" }),
        ],
        "{ran}"
    );
    let classes: Vec<(Value, Option<Value>)> = gathered
        .iter()
        .filter(|seen| seen["pc"] == "&033C")
        .map(|seen| {
            assert_eq!(seen["pc_location"], "lower rom &033C", "{seen}");
            let amsdos = seen["location"] == "upper rom 7 &0000";
            (
                seen["location"].clone(),
                amsdos.then(|| seen["value"].clone()),
            )
        })
        .collect();
    let walked: Vec<(Value, Option<Value>)> = (1..=15)
        .rev()
        .map(|number| {
            if number == 7 {
                (json!("upper rom 7 &0000"), Some(json!("&01")))
            } else {
                (json!("upper rom 0 &0000"), None)
            }
        })
        .collect();
    assert_eq!(classes, walked, "{ran}");
    let places: Vec<(&Value, &Value)> = ran["counted"]
        .as_array()
        .expect("a count")
        .iter()
        .map(|place| (&place["location"], &place["count"]))
        .collect();
    assert_eq!(
        places,
        [
            (&json!("upper rom 0 &0006"), &json!(1)),
            (&json!("upper rom 7 &0006"), &json!(1))
        ],
        "{ran}"
    );
    assert_eq!(ran["counted"][1]["bytes"], "C3BCC1", "{ran}");
}

// The firmware does as Kernel.asm says at &0044, in Bread80's unassembly,
// "copy first &40 bytes of this rom to &0000", in RAM, so the interrupt entry
// at &0038, JP &B941 (LowJumpblock.asm), stands in the lower ROM and in the
// RAM beneath it, and is run from the ROM while the Gate Array enables it,
// and from the RAM while not ("The Gate Array", Grim). A condition on the
// RAM's stops only where the lower ROM is disabled, and one on the ROM's
// only where it is enabled.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_6128s_interrupt_entry_runs_from_its_rom_and_from_its_copy_in_ram() {
    let mut session = Session::reading(&firmware());
    for (memory, enabled) in [("ram", false), ("lower rom", true)] {
        let handle = session.open("cpc6128");
        let location = format!("{memory} &0038");
        let ran = session.run(
            &handle,
            json!({ "frames": 100, "until": [{ "execute": location }] }),
        );
        let entry = json!({ "execute": "&0038", "location": location });
        assert_eq!(timeless(&ran["matched"]), [entry], "{ran}");
        assert_eq!(
            session.inspect(&handle, "gate_array.lower_rom_enabled"),
            enabled,
            "{memory}"
        );
    }
    let handle = session.open("cpc6128");
    let ran = session.run(
        &handle,
        json!({ "frames": 100, "count": [{ "execute": "&0038" }] }),
    );
    let places: Vec<(&Value, &Value)> = ran["counted"]
        .as_array()
        .expect("a count")
        .iter()
        .map(|place| (&place["location"], &place["bytes"]))
        .collect();
    assert_eq!(
        places,
        [
            (&json!("ram &0038"), &json!("C341B9")),
            (&json!("lower rom &0038"), &json!("C341B9"))
        ],
        "{ran}"
    );
}

// The firmware copies its restarts as Kernel.asm says at &0044, in Bread80's
// unassembly, "copy first &40 bytes of this rom to &0000", each by its
// "write byte to ram" at &0049, with the lower ROM enabled under RAM
// configuration 0, as Machine.asm leaves them ("select ram configuration 0",
// &062D; "select mode 1, lower rom on, upper rom off", &0644); a write
// reaches the RAM beneath an enabled ROM ("The Gate Array", Grim), so each
// gives the RAM's byte at its own address. Then &004E writes &C7 over the
// USER RESTART at &0030.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_6128s_firmware_copies_its_restarts_into_the_ram_beneath_its_rom() {
    let rom = fs::read(firmware().join("cpc6128.rom")).expect("the firmware");
    let mut session = Session::reading(&firmware());
    let handle = session.open("cpc6128");
    let ran = session.run(
        &handle,
        json!({ "ticks": 2 * CPC_FRAME_TICKS, "gather": [{ "write": 0, "to": "&003F" }] }),
    );
    let mut copied: Vec<Value> = (0..0x40u16)
        .rev()
        .map(|address| {
            let value = format!("&{:02X}", rom[usize::from(address)]);
            json!({
                "write": ampersand(address),
                "location": format!("ram &{address:04X}"),
                "value": value,
                "pc": "&0049",
                "pc_location": "lower rom &0049",
            })
        })
        .collect();
    copied.push(json!({
        "write": "&0030", "location": "ram &0030", "value": "&C7", "pc": "&004E",
        "pc_location": "lower rom &004E",
    }));
    assert_eq!(timeless(&ran["gathered"]), copied, "{ran}");
}

// SOUND QUEUE, at &BCAA, takes in HL "a sound program", whose bytes are the
// channels, bit 0 for channel A, the amplitude envelope, the tone envelope,
// the tone period, the noise period, the initial amplitude and the duration
// in hundredths of a second; envelope 0 means "simply hold the initial
// amplitude", and the program "must lie in the central 32K of RAM" (SOFT
// 968, entry 142). The chip takes the period's low eight bits in R0 and its
// top four in R1; R7's bits 0 to 5 run from "Channel A tone disable" to
// "Channel C noise disable", and bit 6, for the keyboard, "is always set to
// zero"; R8 holds channel A's amplitude in bits 0 to 3 (Appendix IX). The
// sound manager writes the tone, then silences the channel before it writes
// the mixer, then sets the volume: set_tone_and_get_tone_envelope,
// update_mixer_for_channel and write_volume_ in Bread80's Sound.asm. Where an
// envelope's step is 0, the 664's and the 6128's add the amplitude to it, and
// the 464's V1.0 firmware ORs the amplitude in and then adds it as well, its
// OR (IX+&0F) and JP P running on into ADD A,(IX+&0F) (&21CF to &21D5 of its
// ROM). The amplitude is kept with bit 7 set, &8C for 12 (set_initial_values),
// so the 464 writes the low four bits of &8C + &8C, R8 &08, which SOFT 968
// does not mention.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_sound_queued_writes_the_psg_as_the_sound_manager_does() {
    let mut session = Session::reading(&firmware());
    for (machine, amplitude) in [("cpc464", 0x08), ("cpc664", 0x0C), ("cpc6128", 0x0C)] {
        let handle = session.open(machine);
        session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
        session.poke(&handle, json!("&8000"), "010000DE01000C6400");
        let called = session.answer(
            "call",
            json!({
                "handle": handle,
                "address": "&BCAA",
                "values": { "cpu.h": "&80", "cpu.l": 0 },
                "gather": [{ "psg": 0, "to": 15 }],
            }),
        );
        assert_eq!(called["stopped"], "returned", "{machine}: {called}");
        assert_eq!(
            session.inspect(&handle, "cpu.f").as_u64().unwrap() & 1,
            1,
            "{machine}: queued"
        );
        let written: Vec<(u64, u64)> = psg_writes(&called["gathered"])
            .into_iter()
            .map(|(register, value, _)| (register, value))
            .collect();
        assert_eq!(
            written,
            [(0, 0xDE), (1, 0x01), (8, 0x00), (7, 0x3E), (8, amplitude)],
            "{machine}: {called}"
        );
    }
}

// The emulator's command line boots a machine for as many of its frames, its
// standard frames' ticks, and writes its picture, which the png crate reads
// back as colours.
fn command_line_screenshot(machine: &str, frames: u64, path: &Path) -> (usize, usize, Vec<u32>) {
    let command_line = emulator().join(format!("build/emulator{EXE_SUFFIX}"));
    let output = Command::new(command_line)
        .arg("boot")
        .args(["--machine", machine, "--frames", &frames.to_string()])
        .arg("--roms")
        .arg(firmware())
        .arg("--screenshot")
        .arg(path)
        .output()
        .expect("the command line runs");
    assert!(output.status.success(), "{output:?}");
    let file = fs::File::open(path).expect("the screenshot");
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .expect("a PNG");
    let mut pixels = vec![0; reader.output_buffer_size().expect("a size")];
    let frame = reader.next_frame(&mut pixels).expect("its pixels");
    assert_eq!(
        (frame.color_type, frame.bit_depth),
        (png::ColorType::Rgb, png::BitDepth::Eight)
    );
    let colours = pixels
        .chunks(3)
        .map(|rgb| u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]))
        .collect();
    (frame.width as usize, frame.height as usize, colours)
}

// Each machine booted on its own firmware shows on its monitor what the
// command line's screenshot shows after as many frames, pixel for pixel. The
// server runs on to the end of the instruction standing there, a few ticks
// past the command line, which paints nothing new where the picture stands
// still.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn each_machines_monitor_shows_what_the_command_lines_screenshot_does() {
    let scratch = Roms::new(&[]);
    let mut session = Session::reading(&firmware());
    for machine in MACHINES {
        let name = machine.name;
        let path = scratch.0.join(format!("{name}.png"));
        let (width, height, colours) = command_line_screenshot(name, 100, &path);
        let handle = session.open(name);
        let frame = match name {
            "spectrum48" => SPECTRUM_FRAME_TICKS,
            "spectrumplus2" => PLUS2_FRAME_TICKS,
            _ => CPC_FRAME_TICKS,
        };
        session.run(&handle, json!({ "ticks": 100 * frame }));
        let (_, monitor) = session.pictured("monitor", json!({ "handle": handle }));
        assert_eq!((monitor.width, monitor.height), (width, height), "{name}");
        let shown: Vec<u32> = monitor
            .indices
            .iter()
            .map(|index| monitor.palette[usize::from(*index)])
            .collect();
        let differing = shown
            .iter()
            .zip(&colours)
            .filter(|(shown, written)| shown != written)
            .count();
        assert_eq!(differing, 0, "{name}");
    }
}

// The firmware's screen, read by screen with nothing asked, is the monitor's
// picture where the display falls: the start the firmware writes into R12
// and R13, its mode 1 and its inks.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn the_firmwares_screen_is_the_6845s_reading_of_its_memory() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("cpc6128");
    session.run(&handle, json!({ "frames": 100 }));
    let (_, monitor) = session.pictured("monitor", json!({ "handle": handle }));
    let (drawn, screen) = session.pictured("screen", json!({ "handle": handle }));
    assert_eq!(
        (
            &drawn["base"],
            &drawn["mode"],
            &drawn["width"],
            &drawn["height"]
        ),
        (&json!("ram &C000"), &json!(1), &json!(80), &json!(200))
    );
    let inks: Vec<u8> = drawn["palette"]
        .as_array()
        .expect("a palette")
        .iter()
        .map(|code| code.as_u64().unwrap() as u8)
        .collect();
    let display = (272 - 208, (70 - 34) * 2);
    let mut lit = 0;
    for y in 0..screen.height {
        let shown = &monitor.indices[(display.1 + y) * monitor.width + display.0..][..640];
        let drawn: Vec<u8> = screen.indices[y * 640..][..640]
            .iter()
            .map(|pen| inks[usize::from(*pen)])
            .collect();
        assert_eq!(shown, drawn.as_slice(), "line {y}");
        lit += screen.indices[y * 640..][..640]
            .iter()
            .filter(|pen| **pen != 0)
            .count();
    }
    assert!(lit > 1000, "{lit} pixels of the firmware's text");
}

// A CPC's character matrices, as its firmware hands them out: TXT GET
// MATRIX, at &BBA5, takes "the character whose matrix is to be found" in A
// and returns with "HL contains the address of the matrix", and "Carry
// false" if "the matrix is in the lower ROM", which is the first 16K of the
// firmware's file; a matrix is "an 8 byte bit significant vector", whose
// "first byte describes the top line of the character" and in which "bit 7
// of a byte refers to the leftmost pixel" (SOFT 968, The Amstrad 6128
// Firmware Manual, https://archive.org/details/SOFT968TheAmstrad6128FirmwareManual).
fn cpc_font(session: &mut Session, handle: &str, machine: &str) -> BTreeMap<[u8; 8], char> {
    let rom = fs::read(firmware().join(format!("{machine}.rom"))).expect("the firmware");
    (b' '..=b'~')
        .map(|code| {
            session.answer(
                "call",
                json!({ "handle": handle, "address": "&BBA5", "values": { "cpu.a": code } }),
            );
            let cpu = session.inspect(handle, "cpu");
            assert_eq!(cpu["f"].as_u64().unwrap() & 1, 0, "{code} is in the ROM");
            let at = usize::try_from(cpu["h"].as_u64().unwrap() * 256 + cpu["l"].as_u64().unwrap())
                .unwrap();
            (rom[at..at + 8].try_into().unwrap(), char::from(code))
        })
        .collect()
}

// The text a CPC shows in mode 1, read from its RAM as a snapshot saved from
// it holds it, each character's matrix found in the font. "The screen memory
// is divided into 8 blocks, each 2K bytes long", "each line of pixels on the
// screen uses 80 consecutive bytes from a block", "the top line of the
// screen comes from block 0, the second line from block 1 and so on", and
// "a block wraps around from its last byte to its first byte"; in mode 1 the
// leftmost of a byte's four pixels is "Bits 3,7" and the rightmost "Bits
// 0,4", "the first bit given is most significant bit of the pixel" (SOFT
// 968, section 6). The 6845's start address, R12 and R13, places the first
// byte: its MA13 and MA12 reach A15 and A14, and MA9 to MA0 reach A10 to A1
// ("Screen memory addressess", Kevin Thacker's cpctech,
// https://web.archive.org/web/20260609083341/https://cpctech.cpcwiki.de/docs/scraddr.html). A pixel of any pen but the
// paper's, 0, is drawn; a cell no matrix matches reads as '?'.
fn cpc_text(
    session: &mut Session,
    handle: &str,
    scratch: &Roms,
    font: &BTreeMap<[u8; 8], char>,
) -> Vec<String> {
    static TAKEN: AtomicU32 = AtomicU32::new(0);
    let path = scratch.0.join(format!(
        "screen-{}.sna",
        TAKEN.fetch_add(1, Ordering::Relaxed)
    ));
    session.answer("snapshot_save", json!({ "handle": handle, "path": path }));
    let ram = fs::read(&path).expect("the snapshot")[0x100..].to_vec();
    assert_eq!(session.inspect(handle, "gate_array.mode"), 1);
    let registers = session.inspect(handle, "crtc.registers");
    let register = |number: usize| usize::try_from(registers[number].as_u64().unwrap()).unwrap();
    let start = (register(12) << 8 | register(13)) & 0x3FFF;
    let (base, offset) = ((start & 0x3000) << 2, (start & 0x3FF) << 1);
    let drawn = |byte: u8| -> u8 {
        (0..4).fold(0, |pixels, pixel| {
            let pen = (byte >> (3 - pixel) & 1) << 1 | (byte >> (7 - pixel) & 1);
            pixels << 1 | u8::from(pen != 0)
        })
    };
    (0..25)
        .map(|row| {
            (0..40)
                .map(|column| {
                    let matrix: [u8; 8] = std::array::from_fn(|line| {
                        let at = |byte: usize| {
                            ram[base
                                + line * 0x800
                                + ((offset + row * 80 + column * 2 + byte) & 0x7FF)]
                        };
                        drawn(at(0)) << 4 | drawn(at(1))
                    });
                    font.get(&matrix).copied().unwrap_or('?')
                })
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

// PRINT 2+2 and RETURN typed at each CPC's BASIC, and p2+2 and ENTER at a
// Spectrum's, whose K cursor makes the p PRINT, once the command line would
// type them, and ten frames run after: the screen's memory is what the
// command line's typing leaves there, byte for byte, as a snapshot of each
// keeps it, a CPC's 16K from &C000 and a Spectrum's 6912 bytes of pixels and
// attributes from 16384 (16K/48K reference). The rest of the machine is a
// few ticks on from the command line's, whose typing began as its frames
// ran out, where the server's began at the end of the instruction standing
// there. The firmware answers 4, which a CPC prints on the line after the
// sum, read in its own font, before Ready.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn text_typed_leaves_the_screen_the_command_lines_typing_leaves() {
    let scratch = Roms::new(&[]);
    let mut session = Session::reading(&firmware());
    for (machine, frames, text, frame, screen) in [
        (
            "cpc6128",
            78,
            "PRINT 2+2\n",
            CPC_FRAME_TICKS,
            0x100 + 0xC000..0x100 + 0x10000,
        ),
        (
            "cpc664",
            78,
            "PRINT 2+2\n",
            CPC_FRAME_TICKS,
            0x100 + 0xC000..0x100 + 0x10000,
        ),
        (
            "cpc464",
            78,
            "PRINT 2+2\n",
            CPC_FRAME_TICKS,
            0x100 + 0xC000..0x100 + 0x10000,
        ),
        (
            "spectrum48",
            128,
            "p2+2\n",
            SPECTRUM_FRAME_TICKS,
            27..27 + 6912,
        ),
    ] {
        let theirs = scratch.0.join(format!("{machine}-there.sna"));
        let typed = text.replace('\n', "\\n");
        command_line([
            "boot",
            "--machine",
            machine,
            "--frames",
            &frames.to_string(),
            "--type",
            &typed,
            "--wait",
            "10",
            "--save",
            theirs.to_str().unwrap(),
        ]);
        let handle = session.open(machine);
        session.run(&handle, json!({ "ticks": frames * frame }));
        session.answer("type", json!({ "handle": handle, "text": text }));
        session.run(&handle, json!({ "ticks": 10 * frame }));
        let ours = scratch.0.join(format!("{machine}-here.sna"));
        session.answer("snapshot_save", json!({ "handle": handle, "path": ours }));
        let (ours, theirs) = (fs::read(&ours).unwrap(), fs::read(&theirs).unwrap());
        assert!(ours[screen.clone()] == theirs[screen.clone()], "{machine}");
        if machine.starts_with("cpc") {
            let font = cpc_font(&mut session, &handle, machine);
            let text = cpc_text(&mut session, &handle, &scratch, &font);
            let sum = text
                .iter()
                .position(|line| line == "PRINT 2+2")
                .expect("the sum");
            assert_eq!(
                text[sum + 1..sum + 3],
                [" 4", "Ready"],
                "{machine}: {text:#?}"
            );
        }
    }
}

// What the instructions say a program prints is read where they say: a
// CPC's TXT OUTPUT takes "the character to send" in A (SOFT 968), and a
// Spectrum's PRINT-A-2 at &15F2 the character RST &10 hands it and the
// digits OUT-CODE hands it, which never pass through RST &10 (The Complete
// Spectrum ROM Disassembly). The instructions' own gathering is run, at
// each entry they name, and at RST &10. Each machine prints 7 and its prompt
// after PRINT 7 and RETURN or ENTER, the key held 3 frames as type holds
// one; a +2 in 128 BASIC, reached from its menu as type's description says,
// prints through its ROM 1, the 48K BASIC ROM.
#[test]
#[ignore = "needs the emulator's fetched firmware: make test-firmware"]
fn what_each_machine_prints_is_read_where_the_instructions_say() {
    let mut session = Session::reading(&firmware());
    let discovered = session.result("server/discover", json!({}));
    let instructions = discovered["instructions"].as_str().expect("instructions");
    for named in [
        "TXT OUTPUT (&BB5A)",
        "`\"rom &15F2\"` on a spectrum48",
        "`\"rom 1 &15F2\"` on a spectrumplus2",
    ] {
        assert!(instructions.contains(named), "{named}");
    }
    let example = instructions
        .split("`gather` `")
        .nth(1)
        .and_then(|after| after.split('`').next())
        .expect("a gathering");
    for (machine, text, key, entries) in [
        ("cpc6128", "PRINT 7", "RETURN", &["&BB5A"][..]),
        ("spectrum48", "p7", "ENTER", &["rom &15F2", "&0010"]),
        ("spectrumplus2", "print 7", "ENTER", &["rom 1 &15F2"]),
    ] {
        let handle = session.open(machine);
        match machine {
            "cpc6128" => session.run(&handle, json!({ "frames": 78 })),
            "spectrum48" => session.run(&handle, json!({ "frames": 128 })),
            _ => {
                session.run(&handle, json!({ "frames": 89 }));
                session.run(&handle, json!({ "frames": 3, "keys": ["CAPS", "6"] }));
                session.run(&handle, json!({ "frames": 6 }));
                session.answer("type", json!({ "handle": handle, "text": "\n" }));
                session.run(&handle, json!({ "frames": 18 }))
            }
        };
        session.answer("type", json!({ "handle": handle, "text": text }));
        let gather: Vec<Value> = entries
            .iter()
            .map(|entry| serde_json::from_str(&example.replace("&BB5A", entry)))
            .collect::<Result<Vec<Vec<Value>>, _>>()
            .expect("the gathering is JSON")
            .concat();
        let mut printed: BTreeMap<String, String> = BTreeMap::new();
        for run in 0..10 {
            let keys = if run == 0 { json!([key]) } else { json!([]) };
            let ran = session.run(
                &handle,
                json!({ "frames": 3, "keys": keys, "gather": gather }),
            );
            for matched in ran["gathered"].as_array().expect("the matches") {
                let code = matched["captured"]["values"]["cpu.a"].as_u64().expect("A");
                let entry = matched["execute"].as_str().expect("an entry");
                let character = char::from(u8::try_from(code).expect("a byte"));
                printed.entry(entry.to_owned()).or_default().push(character);
            }
        }
        let read = |entry: &str| printed.get(entry).cloned().unwrap_or_default();
        match machine {
            "cpc6128" => assert!(read("&BB5A").contains(" 7 \r\nReady"), "{printed:?}"),
            "spectrum48" => {
                assert!(read("&15F2").contains("7\r0 OK, 0:1"), "{printed:?}");
                assert!(read("&0010").contains(" OK, "), "{printed:?}");
                let digit = |character: char| character.is_ascii_digit();
                assert!(!read("&0010").contains(digit), "{printed:?}");
            }
            _ => assert_eq!(read("&15F2"), "7\r0 OK, 0:1", "{printed:?}"),
        }
    }
}

// The instructions name the main jumpblock's entries a program asks the
// firmware for a key through, as SOFT 968 names them, and say BASIC's INPUT
// and Ready prompt call none. On each CPC, each program, run from RETURN on,
// stops on entry to the one its keyword calls; and INPUT and the Ready
// prompt, each given a key while watched, so that it asks afresh, stop at
// none, the screen showing the key taken, the a it types beside the cursor.
#[test]
#[ignore = "needs the emulator's fetched firmware: make test-firmware"]
fn a_cpc_program_asking_for_a_key_stops_where_the_instructions_say() {
    let scratch = Roms::new(&[]);
    let mut session = Session::reading(&firmware());
    let discovered = session.result("server/discover", json!({}));
    let instructions = discovered["instructions"]
        .as_str()
        .expect("instructions")
        .to_owned();
    let entries = ["&BB06", "&BB09", "&BB18", "&BB1B", "&BB1E", "&BB24"];
    for entry in entries {
        assert!(instructions.contains(&format!("({entry})")), "{entry}");
    }
    let none = "BASIC's INPUT and Ready prompt call none of them";
    assert!(instructions.contains(none), "{instructions}");
    let until: Vec<Value> = entries
        .iter()
        .map(|entry| json!({ "execute": entry }))
        .collect();
    // A run of 3 frames holding the key, and if it stops at none, 20 more.
    let watched = |session: &mut Session, handle: &str, key: &str| {
        let ran = session.run(
            handle,
            json!({ "frames": 3, "keys": [key], "until": until }),
        );
        if ran["stopped"] == "matched" {
            return ran;
        }
        session.run(handle, json!({ "frames": 20, "until": until }))
    };
    for machine in ["cpc464", "cpc664", "cpc6128"] {
        let reader = session.open(machine);
        session.run(&reader, json!({ "frames": 78 }));
        let font = cpc_font(&mut session, &reader, machine);
        let handle = session.open(machine);
        session.run(&handle, json!({ "frames": 78 }));
        let ready = keep(&mut session, &handle);
        let ran = watched(&mut session, &handle, "A");
        assert_eq!(ran["stopped"], "frames", "{machine}: {ran}");
        let text = cpc_text(&mut session, &handle, &scratch, &font);
        let prompt = text
            .iter()
            .rposition(|line| line == "Ready")
            .expect("Ready");
        assert!(text[prompt + 1].starts_with('a'), "{machine}: {text:#?}");
        for (program, entry, then) in [
            ("10 INPUT A", None, "? a"),
            ("10 A$=INKEY$:GOTO 10", Some("&BB09"), ""),
            ("10 A=INKEY(47):GOTO 10", Some("&BB1E"), ""),
            ("10 A=JOY(0):GOTO 10", Some("&BB24"), ""),
        ] {
            restore(&mut session, &handle, &ready);
            let text = format!("{program}\nRUN");
            session.answer("type", json!({ "handle": handle, "text": text }));
            let ran = watched(&mut session, &handle, "RETURN");
            match entry {
                Some(entry) => {
                    assert_eq!(ran["stopped"], "matched", "{machine} {program}: {ran}");
                    assert_eq!(ran["pc"], entry, "{machine} {program}: {ran}");
                }
                None => {
                    assert_eq!(ran["stopped"], "frames", "{machine} {program}: {ran}");
                    let ran = watched(&mut session, &handle, "A");
                    assert_eq!(ran["stopped"], "frames", "{machine} {program}: {ran}");
                    let text = cpc_text(&mut session, &handle, &scratch, &font);
                    let run = text.iter().rposition(|line| line == "RUN").expect("RUN");
                    assert!(
                        text[run + 1].starts_with(then),
                        "{machine} {program}: {text:#?}"
                    );
                }
            }
        }
        session.answer("machine_close", json!({ "handle": handle }));
        session.answer("machine_close", json!({ "handle": reader }));
    }
}

// The Spectrum's answer, at the top left of its picture, in the ROM's own
// font: CHARS, at 23606, is "256 less than address of character set (which
// starts with space and carries on to the copyright symbol)" (ZX Spectrum
// BASIC programming, ch. 25), and PIXEL-ADD, at &22AA, finds the bytes of
// the top line's pixels from y 175 down
// (a_spectrum_rom_routine_called_returns_what_its_disassembly_says).
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_spectrum_typed_at_answers_in_its_own_font() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "ticks": 128 * SPECTRUM_FRAME_TICKS }));
    session.answer("type", json!({ "handle": handle, "text": "p2+2\n" }));
    session.run(&handle, json!({ "frames": 10 }));
    let chars = bytes_of(&session.peek(&handle, json!(23606), 2));
    let font = u16::from_le_bytes([chars[0], chars[1]]) + 256;
    let four = bytes_of(&session.peek(&handle, json!(font + 8 * u16::from(b'4' - b' ')), 8));
    let shown: Vec<u8> = (0..8)
        .map(|line| {
            session.answer(
                "call",
                json!({
                    "handle": handle,
                    "address": "&22AA",
                    "values": { "cpu.b": 175 - line, "cpu.c": 0 },
                }),
            );
            let cpu = session.inspect(&handle, "cpu");
            let at = cpu["h"].as_u64().unwrap() * 256 + cpu["l"].as_u64().unwrap();
            bytes_of(&session.peek(&handle, json!(at), 1))[0]
        })
        .collect();
    assert_eq!(shown, four);
}

// The same answer from a +2's 128 BASIC, reached from the menu it boots to:
// the menu "moves on the cursor keys and chooses on ENTER", and the command
// line's `\d\n` "moves down to 128 BASIC", typed after "89" frames, the +2's
// default, and 128 BASIC "reads the keyboard once a `--wait` of 12 frames has
// followed the `--type` that chose it", 18 in the command line's own example
// (the emulator's docs/command-line.en.md). `\d` is 6 held with CAPS SHIFT,
// as the legend over 6 reads (its cli/main.c), held and let go for the
// frames type takes. 128 BASIC leaves the command on the picture's top line
// and answers on the next, whose addresses are those a 48K's PIXEL-ADD finds
// from y 167 down, both ULAs reading the screen alike from &4000, and the
// font is ROM 1's, the 48K BASIC ROM, where CHARS points.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_plus2_typed_at_in_128_basic_answers_in_its_own_font() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("spectrumplus2");
    session.run(&handle, json!({ "frames": 89 }));
    session.run(&handle, json!({ "frames": 3, "keys": ["CAPS", "6"] }));
    session.run(&handle, json!({ "frames": 6 }));
    session.answer("type", json!({ "handle": handle, "text": "\n" }));
    session.run(&handle, json!({ "frames": 18 }));
    session.answer("type", json!({ "handle": handle, "text": "print 2+2\n" }));
    session.run(&handle, json!({ "frames": 10 }));
    let chars = bytes_of(&session.peek(&handle, json!(23606), 2));
    let font = usize::from(u16::from_le_bytes([chars[0], chars[1]])) + 256;
    let rom = fs::read(firmware().join("spectrumplus2-1.rom")).expect("ROM 1");
    let at = font + 8 * usize::from(b'4' - b' ');
    let four = rom[at..at + 8].to_vec();
    let forty_eight = session.open("spectrum48");
    let shown: Vec<u8> = (0..8)
        .map(|line| {
            session.answer(
                "call",
                json!({
                    "handle": forty_eight,
                    "address": "&22AA",
                    "values": { "cpu.b": 167 - line, "cpu.c": 0 },
                }),
            );
            let cpu = session.inspect(&forty_eight, "cpu");
            let at = cpu["h"].as_u64().unwrap() * 256 + cpu["l"].as_u64().unwrap();
            bytes_of(&session.peek(&handle, json!(at), 1))[0]
        })
        .collect();
    assert_eq!(shown, four);
}

// INKEY(47) asked again and again while keys are held: "the returned value
// of -1" when the key is up, 0 when it is down with SHIFT and CONTROL up,
// and 32 when it is down with SHIFT (CPC6128 User Instructions, ch. 3, INKEY,
// https://archive.org/details/amstrad-cpc-6128-user-manual), 47 being SPACE
// as the firmware numbers it. Each line printed while the last is printing
// is whole once the next has begun.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn keys_held_through_a_run_are_the_keys_basic_reads() {
    let scratch = Roms::new(&[]);
    let mut session = Session::reading(&firmware());
    let handle = session.open("cpc6128");
    session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
    session.answer(
        "type",
        json!({ "handle": handle, "text": "10 PRINT INKEY(47):GOTO 10\nRUN\n" }),
    );
    let font = {
        let reading = session.open("cpc6128");
        session.run(&reading, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
        cpc_font(&mut session, &reading, "cpc6128")
    };
    for (keys, read) in [
        (json!(["SPACE"]), "0"),
        (json!(["SPACE", "SHIFT"]), "32"),
        (json!([]), "-1"),
        (json!([47]), "0"),
    ] {
        session.run(&handle, json!({ "frames": 10, "keys": keys }));
        let text = cpc_text(&mut session, &handle, &scratch, &font);
        let printed: Vec<&String> = text.iter().filter(|line| !line.trim().is_empty()).collect();
        assert_eq!(printed[printed.len() - 2].trim(), read, "{keys}: {text:#?}");
    }
}

// "The key debouncing requires that a key should be released for two scans
// of the keyboard before it is marked as released in the key state map",
// which KM TEST KEY, &BB1E, reads, answering Zero false for a key pressed
// (SOFT 968, KM TEST KEY), and the scan "occurs automatically every fiftieth
// of a second" (section 3.1). SPACE, 47, let go at the end of a run still
// tests pressed there and a frame later, and released a frame after that.
// Each test is made from a state kept for it, so the machine runs on as if
// it had not been made.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_key_let_go_is_marked_released_at_the_second_scan_after() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("cpc6128");
    session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
    session.run(&handle, json!({ "frames": 10, "keys": ["SPACE"] }));
    let mut pressed = Vec::new();
    for _ in 0..3 {
        let state = keep(&mut session, &handle);
        let tested = session.answer(
            "call",
            json!({ "handle": handle, "address": "&BB1E", "values": { "cpu.a": 47 } }),
        );
        assert_eq!(tested["stopped"], "returned", "{tested}");
        pressed.push(session.inspect(&handle, "cpu.f").as_u64().unwrap() & 0x40 == 0);
        restore(&mut session, &handle, &state);
        session.run(&handle, json!({ "frames": 1 }));
    }
    assert_eq!(pressed, [true, true, false]);
}

// CAPS SHIFT with SPACE "acts as a BREAK" (ZX Spectrum BASIC programming,
// ch. 1), tested "after every statement", and "Report L - BREAK into program"
// is RST &08 followed by &14 (The Complete Spectrum ROM Disassembly,
// https://skoolkid.github.io/rom/asm/1B76.html), which ERR NR, at 23610,
// holds as "1 less than the report code" (ch. 25).
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_spectrum_held_at_break_breaks_into_its_program() {
    let mut session = Session::reading(&firmware());
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "ticks": 128 * SPECTRUM_FRAME_TICKS }));
    // 10, then GO TO in the K cursor's g, 10 and ENTER; then RUN, its r.
    session.answer("type", json!({ "handle": handle, "text": "10g10\nr\n" }));
    session.run(&handle, json!({ "frames": 10 }));
    assert_eq!(session.peek(&handle, json!(23610), 1), "FF");
    session.run(&handle, json!({ "frames": 10, "keys": ["CAPS", "SPACE"] }));
    assert_eq!(session.peek(&handle, json!(23610), 1), "14");
}

// A blank DATA disc in a drive, a one-line program SAVEd to it and the disc
// catalogued: AMSDOS shows what the CPC6128 User Instructions show, "Drive
// A: user 0", "EXAMPLE.BAS 1K", "177K free" (Foundation Course, ch. 1, p.
// 44), read here without its spaces, whose count the manual's scan does not keep.
// The 6128 reads drive A, and the 664 drive B, as |B makes it: "Set default
// drive to Drive B" (ch. 5), whose heading names B where the manual's names
// A. What was written is the machine's: an image the emulator cannot read is
// refused and the disc stays in the drive, the file given, put in again, is
// the blank disc it was, and the image disc_save wrote, put in after it, is
// the disc the program was saved to. AMSDOS leaves the motor turning after
// it reads, for its "motor off time in 20ms units", &FA, 5 seconds (Kevin
// Thacker's disassembly, at &C5D6), and a disc that goes in meanwhile is not
// ready until the third index pulse, 600 ms, which colophon-emulator's
// drive.h takes for the CPC6128 service manual's "2 revolutions"
// (a_disc_put_in_while_the_motor_turns_is_ready_600_ms_later), so the
// test waits that out before it asks.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn amsdos_catalogues_what_is_saved_to_a_disc_and_the_file_is_never_written() {
    let scratch = Roms::new(&[]);
    let blank = blank_data_disc();
    let path = scratch.write("blank.dsk", &blank);
    let not_a_disc = scratch.write("not.dsk", &[0; 512]);
    let mut session = Session::reading(&firmware());
    for (machine, drive) in [("cpc6128", "A"), ("cpc664", "B")] {
        let mut drives = json!({});
        drives[drive] = json!({ "heads": 1 });
        let handle = session.open_with(machine, json!({ "drives": drives }));
        session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
        let font = cpc_font(&mut session, &handle, machine);
        let given = |path: &Path| json!({ "handle": handle, "path": path, "drive": drive });
        session.answer("disc_insert", given(&path));
        if drive == "B" {
            session.answer("type", json!({ "handle": handle, "text": "|B\n" }));
            session.run(&handle, json!({ "frames": 50 }));
        }
        let catalogue = |session: &mut Session| {
            session.answer("type", json!({ "handle": handle, "text": "CAT\n" }));
            session.run(&handle, json!({ "frames": 250 }));
            let text = cpc_text(session, &handle, &scratch, &font);
            let typed = text.iter().rposition(|line| line == "CAT").expect("CAT");
            let mut shown: Vec<String> = text[typed + 1..]
                .iter()
                .map(|line| line.replace(' ', ""))
                .filter(|line| !line.is_empty())
                .collect();
            // The cursor, which no matrix draws, waits on the line after.
            shown.truncate(
                shown
                    .iter()
                    .position(|line| line == "Ready")
                    .expect("Ready")
                    + 1,
            );
            shown
        };
        session.answer(
            "type",
            json!({ "handle": handle, "text": "10 PRINT 2+2\nSAVE\"EXAMPLE\"\n" }),
        );
        session.run(&handle, json!({ "frames": 250 }));
        let heading = format!("Drive{drive}:user0");
        let saved = [heading.as_str(), "EXAMPLE.BAS1K", "177Kfree", "Ready"];
        assert_eq!(catalogue(&mut session), saved, "{machine}");
        let image = scratch.0.join(format!("{machine}.dsk"));
        let save = json!({ "handle": handle, "path": image, "drive": drive });
        assert_eq!(session.answer("disc_save", save)["modified"], true);
        session.refusal("disc_insert", given(&not_a_disc));
        assert_eq!(catalogue(&mut session), saved, "{machine}");
        let empty = [heading.as_str(), "178Kfree", "Ready"];
        for (disc, shown) in [(&path, &empty[..]), (&image, &saved[..])] {
            session.answer("disc_insert", given(disc));
            session.run(&handle, json!({ "frames": 31 }));
            assert_eq!(catalogue(&mut session), shown, "{machine}");
        }
        assert_eq!(fs::read(&path).unwrap(), blank);
    }
}

// A program saved to a disc leaves the image the emulator's command line
// writes with --save-disc after the same typing, on the same firmware.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_disc_saved_is_the_command_lines() {
    let scratch = Roms::new(&[]);
    let blank = scratch.write("blank.dsk", &blank_data_disc());
    let theirs = scratch.0.join("theirs.dsk");
    let text = "10 PRINT 2+2\nSAVE\"EXAMPLE\"\n";
    command_line([
        OsStr::new("boot"),
        OsStr::new("--machine"),
        OsStr::new("cpc6128"),
        OsStr::new("--disc"),
        blank.as_os_str(),
        OsStr::new("--frames"),
        OsStr::new("78"),
        OsStr::new("--type"),
        OsStr::new(&text.replace('\n', "\\n")),
        OsStr::new("--wait"),
        OsStr::new("250"),
        OsStr::new("--save-disc"),
        theirs.as_os_str(),
    ]);
    let mut session = Session::reading(&firmware());
    let handle = session.open("cpc6128");
    session.answer("disc_insert", json!({ "handle": handle, "path": blank }));
    session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
    session.answer("type", json!({ "handle": handle, "text": text }));
    session.run(&handle, json!({ "ticks": 250 * CPC_FRAME_TICKS }));
    let ours = scratch.0.join("ours.dsk");
    let saved = session.answer("disc_save", json!({ "handle": handle, "path": ours }));
    assert_eq!(saved["modified"], true);
    assert_eq!(fs::read(&ours).unwrap(), fs::read(&theirs).unwrap());
}

// Every type of 6845 powers on with its registers at 0 (colophon-emulator's
// crtc.h, crtc_init) and counts in its own way until the firmware sets them,
// so the firmware's interrupts at &0038 come at other ticks on types 0, 1 and
// 2 within its first two frames. On a type 0, 1 or 2's monitor a type 4's
// "image is shifted to the left because HSYNC occurs 1 µsec later", and a
// type 3's alike (Compendium ch. 15.1 and 27.6.1, as colophon-emulator's cpc.c
// quotes them at syncs_follow_the_display): BASIC's opening screen, sampled
// at "the Gate Array's 16MHz pixel clock" (cpc.h), stands 16 samples further
// left on either than on a type 0.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_6845s_type_moves_the_firmwares_timing_and_the_asics_the_picture() {
    let mut session = Session::reading(&firmware());
    let mut interrupted = Vec::new();
    let mut pictures = Vec::new();
    for crtc_type in 0..5 {
        let opened = session.answer(
            "machine_open",
            json!({ "machine": "cpc6128", "crtc_type": crtc_type }),
        );
        let handle = opened["handle"].as_str().unwrap().to_owned();
        let gathered = session.run(
            &handle,
            json!({ "ticks": 2 * CPC_FRAME_TICKS, "gather": [{ "execute": "&0038" }] }),
        );
        let ticks: Vec<Value> = gathered["gathered"]
            .as_array()
            .unwrap()
            .iter()
            .map(|seen| seen["tick"].clone())
            .collect();
        interrupted.push(ticks);
        session.run(&handle, json!({ "frames": 78 }));
        pictures.push(session.pictured("monitor", json!({ "handle": handle })).1);
    }
    for (one, other) in [(0, 1), (0, 2), (1, 2)] {
        assert_ne!(interrupted[one], interrupted[other], "{interrupted:?}");
    }
    let standard = &pictures[0];
    for asic in [3, 4] {
        let shown = &pictures[asic];
        let shifted = (0..standard.height).all(|line| {
            let row = line * standard.width;
            (0..standard.width - 16)
                .all(|x| shown.indices[row + x] == standard.indices[row + x + 16])
        });
        assert!(shifted, "type {asic}");
        assert_ne!(shown.indices, standard.indices, "type {asic}");
    }
}

// A program SAVEd to a disc put in write-protected is refused: AMSDOS takes the
// controller's "not writeable" flag in ST1 for a write-protected drive and
// shows its message &12, "Drive <drive>: disc " (message &18), "is ", "write"
// (message &1C), " protected", and asks "Retry, Ignore or Cancel?" (Kevin
// Thacker's "Disassembly of AMSDOS ROM",
// https://web.archive.org/web/20260721051000/https://cpctech.cpcwiki.de/docs/amsdos.asm,
// at &C90C to &C914, &CA7A and &CAB8, and in its message table). The file
// given is still blank.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn amsdos_says_a_write_protected_disc_is_write_protected() {
    let scratch = Roms::new(&[]);
    let blank = blank_data_disc();
    let path = scratch.write("blank.dsk", &blank);
    let mut session = Session::reading(&firmware());
    let handle = session.open("cpc6128");
    session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
    let font = cpc_font(&mut session, &handle, "cpc6128");
    session.answer(
        "disc_insert",
        json!({ "handle": handle, "path": path, "write_protected": true }),
    );
    session.answer(
        "type",
        json!({ "handle": handle, "text": "10 PRINT 2+2\nSAVE\"EXAMPLE\"\n" }),
    );
    session.run(&handle, json!({ "frames": 250 }));
    let text = cpc_text(&mut session, &handle, &scratch, &font);
    let typed = text
        .iter()
        .rposition(|line| line == "SAVE\"EXAMPLE\"")
        .expect("SAVE");
    let shown: Vec<&str> = text[typed + 1..]
        .iter()
        .map(String::as_str)
        .filter(|line| !line.is_empty())
        .collect();
    // The cursor, which no matrix draws, waits after the question.
    assert_eq!(
        shown,
        [
            "Drive A: disc is write protected",
            "Retry, Ignore or Cancel? ?"
        ]
    );
    assert_eq!(fs::read(&path).unwrap(), blank);
}

// As it starts, AMSDOS calls its "BIOS: SETUP DISC" with its "default BIOS:
// SETUP DISC parameters", which sends the "specify command", the last of
// whose bytes is &03, its "head load delay and dma flag" (Kevin Thacker's
// "Disassembly of AMSDOS ROM", https://web.archive.org/web/20260721051000/https://cpctech.cpcwiki.de/docs/amsdos.asm,
// at &C5EF, &C60D and &C5D4), the flag the emulator's specify() keeps as
// fdc.non_dma. The same parameters give &01, the "head unload delay", and
// &0C, the "step rate in 1ms units", which AMSDOS also waits out for each
// track a seek crosses, then &0F, its "head settle time in 1ms units",
// before it asks how the seek went (&C7C7): 27ms for one track, where the
// power-on step rate takes 32ms. A snapshot keeps no controller, so a
// machine read from one finds it as at power-on. SAVE writes &A00 bytes
// after AMSDOS's header of 128, three blocks of a data disc, the last of
// them crossing onto its second track.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_cpc_read_from_its_snapshot_finds_its_disc_controller_as_at_power_on() {
    let scratch = Roms::new(&[]);
    let disc = scratch.write("blank.dsk", &blank_data_disc());
    let mut session = Session::reading(&firmware());
    let live = session.open("cpc6128");
    session.run(&live, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
    let specified = json!({
        "fdc.non_dma": true,
        "fdc.step_time": 12000,
        "fdc.head_load_time": 4000,
        "fdc.head_unload_time": 32000,
    });
    for (path, value) in specified.as_object().unwrap() {
        assert_eq!(&session.inspect(&live, path), value, "{path}");
    }
    let snapshot = scratch.0.join("started.sna");
    session.answer("snapshot_save", json!({ "handle": live, "path": snapshot }));
    let read = session.open_from("cpc6128", &snapshot);
    assert_eq!(session.inspect(&read, "fdc.non_dma"), false);
    assert_eq!(session.inspect(&read, "fdc.step_time"), 32000);
    let reading = session.open_from("cpc6128", &snapshot);
    session.set(&reading, json!({ "fdc.non_dma": true }));
    let seeking = session.open_from("cpc6128", &snapshot);
    session.set(
        &seeking,
        json!({ "fdc.non_dma": true, "fdc.step_time": 12000 }),
    );
    let font = cpc_font(&mut session, &live, "cpc6128");
    let mut catalogued = Vec::new();
    let mut saved = Vec::new();
    for handle in [&live, &read, &reading, &seeking] {
        session.answer("disc_insert", json!({ "handle": handle, "path": disc }));
        let catalogues = |session: &mut Session, free: &str| {
            session.answer("type", json!({ "handle": handle, "text": "CAT\n" }));
            session.run(handle, json!({ "frames": 250 }));
            let text = cpc_text(session, handle, &scratch, &font);
            text.iter().any(|line| line.replace(' ', "") == free)
        };
        catalogued.push(catalogues(&mut session, "178Kfree"));
        let save = "SAVE\"THREE\",B,&4000,&A00\n";
        session.answer("type", json!({ "handle": handle, "text": save }));
        session.run(handle, json!({ "frames": 600 }));
        saved.push(catalogues(&mut session, "175Kfree"));
    }
    assert_eq!(catalogued, [true, false, true, true]);
    assert_eq!(saved, [true, false, false, true]);
}

// A run by frames ends just past the retrace, which comes inside the handler
// of the frame's interrupt on a CPC's and a 48K's firmware, IFF1 clear, and a
// routine called there runs with no interrupt, where one called with IFF1
// and IFF2 set has its handler, at &0038 (UM0080) in the interrupt mode 1
// both firmwares use, run within the call. The routine waits on DJNZ,
// sixty passes of 256 rounds of it, longer than a frame on either machine.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_run_by_frames_leaves_either_firmware_inside_its_interrupts_handler() {
    let waiting = [LD_C, 60, LD_B, 0, DJNZ, 0xFE, DEC_C, JR_NZ, 0xF9, RET];
    let waiting: String = waiting.iter().map(|byte| format!("{byte:02X}")).collect();
    let mut session = Session::reading(&firmware());
    for (machine, started) in [
        ("cpc6128", 78 * CPC_FRAME_TICKS),
        ("spectrum48", 128 * SPECTRUM_FRAME_TICKS),
    ] {
        let handle = session.open(machine);
        session.run(&handle, json!({ "ticks": started }));
        let ran = session.run(
            &handle,
            json!({ "frames": 1, "gather": [{ "execute": "&0038" }], "gather_last": true }),
        );
        let handled = ran["gathered"].as_array().unwrap().last().unwrap()["tick"].clone();
        assert!(
            ran["tick"].as_u64().unwrap() - handled.as_u64().unwrap() < 1000,
            "{machine}: {ran}"
        );
        assert_eq!(session.inspect(&handle, "cpu.iff1"), false, "{machine}");
        session.poke(&handle, json!("&9000"), &waiting);
        let state = keep(&mut session, &handle);
        let handled = |session: &mut Session, values: Value| {
            let called = session.answer(
                "call",
                json!({
                    "handle": handle,
                    "address": "&9000",
                    "values": values,
                    "count": [{ "execute": "&0038" }],
                }),
            );
            assert_eq!(called["stopped"], "returned", "{machine}: {called}");
            called["counted"].as_array().unwrap().len()
        };
        assert_eq!(handled(&mut session, json!({})), 0, "{machine}");
        restore(&mut session, &handle, &state);
        let enabled = json!({ "cpu.iff1": true, "cpu.iff2": true });
        assert_eq!(handled(&mut session, enabled), 1, "{machine}");
    }
}

// LOAD "", typed as the K cursor's j and two of SYM SHFT's P, reads a tape
// the test writes. LD-BYTES, at &0556, is called for the header, "LOAD
// seventeen bytes" (https://skoolkid.github.io/rom/asm/0605.html, LD_LOOK_H),
// as ENTER goes down, inside the typing, and once more, for the program,
// in the run after, longer by the cassette's leader tape; the program
// stands where PROG, at 23635, the "Address of BASIC program" (ZX Spectrum
// BASIC programming, ch. 25), points, and has run from its autostart line.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn load_reads_a_program_from_a_tape_and_runs_it() {
    let scratch = Roms::new(&[]);
    let program = poking_program();
    let path = scratch.write("program.tap", &program_tape(b"TEST      ", 10, &program));
    let mut session = Session::reading(&firmware());
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "ticks": 128 * SPECTRUM_FRAME_TICKS }));
    session.answer("tape_insert", json!({ "handle": handle, "path": path }));
    session.answer("type", json!({ "handle": handle, "text": "j\"\"\n" }));
    let ran = session.run(
        &handle,
        json!({
            "frames": 600 + LEADER_TICKS.div_ceil(SPECTRUM_FRAME_TICKS),
            "gather": [{ "execute": "&0556" }],
        }),
    );
    assert_eq!(ran["gathered"].as_array().unwrap().len(), 1, "{ran}");
    let prog = bytes_of(&session.peek(&handle, json!(23635), 2));
    let prog = u16::from_le_bytes([prog[0], prog[1]]);
    assert_eq!(
        bytes_of(&session.peek(&handle, json!(prog), u16::try_from(program.len()).unwrap())),
        program
    );
    assert_eq!(session.peek(&handle, json!(30000), 1), "2A");
}

// RUN" reads a tape on a cpc464 as it stands, and on a cpc664 or a cpc6128
// once |TAPE has redirected "cassette routines to cassette", as "V1.1
// machines" need (SOFT 968, 8, and 9.1's list of AMSDOS's commands). The
// cassette manager asks "Press PLAY then any key:" (8.11), a key goes down,
// and the binary it loads runs from its "Entry address" (8.4). The tape goes
// in at power-on and stands until the cassette manager runs the motor, so a
// wait longer than the cassette's leader tape and the header's record before
// RUN" leaves it where it went in (a_cpcs_tape_moves_only_while_its_motor_turns).
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn run_loads_a_binary_from_a_tape_on_every_cpc() {
    let scratch = Roms::new(&[]);
    let tape = binary_tape(b"WRITING", 0x4000, &WRITING_A_BYTE);
    let path = scratch.write("program.cdt", &tape);
    let mut session = Session::reading(&firmware());
    for (machine, redirect) in [
        ("cpc464", None),
        ("cpc664", Some("|TAPE\n")),
        ("cpc6128", Some("|TAPE\n")),
    ] {
        let handle = session.open(machine);
        session.answer("tape_insert", json!({ "handle": handle, "path": path }));
        let standing = REEL_LAG_TICKS + CPC_LEADER_TICKS + 300 * CPC_FRAME_TICKS;
        session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS + standing }));
        if let Some(redirect) = redirect {
            session.answer("type", json!({ "handle": handle, "text": redirect }));
            session.run(&handle, json!({ "frames": 50 }));
        }
        session.answer("type", json!({ "handle": handle, "text": "RUN\"\n" }));
        session.answer("type", json!({ "handle": handle, "text": " " }));
        let ran = session.run(
            &handle,
            json!({ "frames": 1500, "until": [{ "execute": "&4000" }] }),
        );
        assert_eq!(ran["stopped"], "matched", "{machine}: {ran}");
        assert_eq!(
            bytes_of(&session.peek(&handle, json!("&4000"), 7)),
            WRITING_A_BYTE,
            "{machine}"
        );
    }
}

// A CPC kept partway through RUN", its reel turning, runs on from a restore,
// and from its state file in another server, to the machine it ran on to,
// the program loaded and run (run_loads_a_binary_from_a_tape_on_every_cpc).
// It is kept a second past the reel's lag and the cassette's leader tape
// after the key goes down, which by the tape's timings falls inside the
// header's leader if the firmware starts the motor at the key.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_cpc_kept_while_it_loads_runs_on_from_a_restore_and_from_its_state_file_alike() {
    let scratch = Roms::new(&[]);
    let tape = binary_tape(b"WRITING", 0x4000, &WRITING_A_BYTE);
    let path = scratch.write("program.cdt", &tape);
    let mut session = Session::reading(&firmware());
    let handle = session.open("cpc464");
    session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
    session.answer("tape_insert", json!({ "handle": handle, "path": path }));
    session.answer("type", json!({ "handle": handle, "text": "RUN\"\n" }));
    session.answer("type", json!({ "handle": handle, "text": " " }));
    let into_the_leader = REEL_LAG_TICKS + CPC_LEADER_TICKS + 50 * CPC_FRAME_TICKS;
    session.run(&handle, json!({ "ticks": into_the_leader }));
    assert_eq!(session.inspect(&handle, "reel_turning"), true);
    let loading = keep(&mut session, &handle);
    let kept = everything(&mut session, &handle);
    let filed = scratch.0.join("loading.state");
    save_state(&mut session, &handle, &loading, &filed);
    session.run(&handle, json!({ "frames": 600 }));
    let loaded = everything(&mut session, &handle);
    assert_eq!(session.peek(&handle, json!("&4100"), 1), "2A");
    restore(&mut session, &handle, &loading);
    assert!(everything(&mut session, &handle) == kept);
    session.run(&handle, json!({ "frames": 600 }));
    assert!(everything(&mut session, &handle) == loaded);
    let mut another = Session::reading(&firmware());
    let read = open_state(&mut another, "cpc464", &filed)["handle"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(everything(&mut another, &read) == kept);
    another.run(&read, json!({ "frames": 600 }));
    assert!(everything(&mut another, &read) == loaded);
}

// A snapshot the server saves is the one the command line saves of the
// same machine, and one the command line runs on from stands where the
// server, opening it, runs on to.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_snapshot_saved_is_the_command_lines_and_runs_on_there() {
    let scratch = Roms::new(&[]);
    let mut session = Session::reading(&firmware());
    let mut cpc = cpc_snapshot(128, 1);
    cpc[0x23..0x25].copy_from_slice(&0x4000u16.to_le_bytes());
    let program = [&[LD_HL, 0x00, 0x80][..], &COUNTING_LOOP].concat();
    cpc[0x100 + 0x4000..0x100 + 0x4000 + program.len()].copy_from_slice(&program);
    let mut spectrum = spectrum_snapshot();
    spectrum[25] = 1;
    let program = [&[LD_HL, 0x00, 0xC0][..], &COUNTING_LOOP].concat();
    spectrum[27 + 0x4000..27 + 0x4000 + program.len()].copy_from_slice(&program);
    for (machine, snapshot, frame) in [
        ("cpc6128", cpc, CPC_FRAME_TICKS),
        ("spectrum48", spectrum, SPECTRUM_FRAME_TICKS),
    ] {
        let from = scratch.write(&format!("{machine}.sna"), &snapshot);
        let mut previous = from;
        for (round, frames) in [10, 5].into_iter().enumerate() {
            let theirs = scratch.0.join(format!("{machine}-{round}-there.sna"));
            command_line_run(machine, &previous, frames, &theirs);
            let handle = session.open_from(machine, &previous);
            session.run(&handle, json!({ "ticks": u64::from(frames) * frame }));
            let ours = scratch.0.join(format!("{machine}-{round}-here.sna"));
            session.answer("snapshot_save", json!({ "handle": handle, "path": ours }));
            assert_eq!(
                fs::read(&ours).unwrap(),
                fs::read(&theirs).unwrap(),
                "{machine}, round {round}"
            );
            previous = ours;
        }
    }
}

// A CPC kept while AMSDOS saves to its disc, its disc controller inside a
// command, runs on from a restore, and from its state file in another
// server, to the machine it ran on to, and catalogues the disc the same; a
// disc swapped in since, and the writes since, are undone by restoring a
// state kept before them, and the catalogue shows the disc as it was then
// (amsdos_catalogues_what_is_saved_to_a_disc_and_the_file_is_never_written).
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_cpc_kept_while_it_writes_its_disc_runs_on_from_a_restore_and_from_its_state_file_alike() {
    let scratch = Roms::new(&[]);
    let path = scratch.write("blank.dsk", &blank_data_disc());
    let mut session = Session::reading(&firmware());
    let handle = session.open("cpc6128");
    session.run(&handle, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
    let font = cpc_font(&mut session, &handle, "cpc6128");
    session.answer("disc_insert", json!({ "handle": handle, "path": path }));
    let blank = keep(&mut session, &handle);
    session.answer(
        "type",
        json!({ "handle": handle, "text": "10 PRINT 2+2\nSAVE\"EXAMPLE\"\n" }),
    );
    session.run(&handle, json!({ "frames": 100 }));
    assert_eq!(
        session.inspect(&handle, "fdc.phase"),
        "UPD765_PHASE_EXECUTION"
    );
    let writing = keep(&mut session, &handle);
    let kept = everything(&mut session, &handle);
    let filed = scratch.0.join("writing.state");
    save_state(&mut session, &handle, &writing, &filed);
    session.run(&handle, json!({ "frames": 250 }));
    let saved = everything(&mut session, &handle);
    restore(&mut session, &handle, &writing);
    assert!(everything(&mut session, &handle) == kept);
    session.run(&handle, json!({ "frames": 250 }));
    assert!(everything(&mut session, &handle) == saved);
    let mut another = Session::reading(&firmware());
    let read = open_state(&mut another, "cpc6128", &filed)["handle"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(everything(&mut another, &read) == kept);
    another.run(&read, json!({ "frames": 250 }));
    assert!(everything(&mut another, &read) == saved);
    let catalogue = |session: &mut Session| {
        session.answer("type", json!({ "handle": handle, "text": "CAT\n" }));
        session.run(&handle, json!({ "frames": 250 }));
        let text = cpc_text(session, &handle, &scratch, &font);
        let typed = text.iter().rposition(|line| line == "CAT").expect("CAT");
        text[typed + 1..]
            .iter()
            .map(|line| line.replace(' ', ""))
            .find(|line| line.ends_with("free"))
            .expect("a catalogue")
    };
    assert_eq!(catalogue(&mut session), "177Kfree");
    let saved = keep(&mut session, &handle);
    session.answer("disc_insert", json!({ "handle": handle, "path": path }));
    assert_eq!(catalogue(&mut session), "178Kfree");
    restore(&mut session, &handle, &saved);
    assert_eq!(catalogue(&mut session), "177Kfree");
    restore(&mut session, &handle, &blank);
    assert_eq!(catalogue(&mut session), "178Kfree");
}

// A Spectrum kept partway through LOAD "", inside the ROM's LD-BYTES, from
// &0556 to &0604 (The Complete Spectrum ROM Disassembly), its tape past the
// cassette's leader tape and playing the header's leader, runs on from a
// restore, and from its state file in another server, to the machine it ran
// on to, the program loaded and run
// (load_reads_a_program_from_a_tape_and_runs_it).
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_spectrum_kept_while_it_loads_runs_on_from_a_restore_and_from_its_state_file_alike() {
    let scratch = Roms::new(&[]);
    let path = scratch.write(
        "program.tap",
        &program_tape(b"TEST      ", 10, &poking_program()),
    );
    let mut session = Session::reading(&firmware());
    let handle = session.open("spectrum48");
    session.run(&handle, json!({ "ticks": 128 * SPECTRUM_FRAME_TICKS }));
    session.answer("tape_insert", json!({ "handle": handle, "path": path }));
    session.answer("type", json!({ "handle": handle, "text": "j\"\"\n" }));
    let ran = session.run(
        &handle,
        json!({ "frames": 200 + LEADER_TICKS.div_ceil(SPECTRUM_FRAME_TICKS) }),
    );
    assert!(
        (0x0556..0x0605).contains(&after_ampersand(&ran["pc"], 4)),
        "{ran}"
    );
    let loading = keep(&mut session, &handle);
    let kept = everything(&mut session, &handle);
    let filed = scratch.0.join("loading.state");
    save_state(&mut session, &handle, &loading, &filed);
    session.run(&handle, json!({ "frames": 400 }));
    let loaded = everything(&mut session, &handle);
    assert_eq!(session.peek(&handle, json!(30000), 1), "2A");
    restore(&mut session, &handle, &loading);
    assert!(everything(&mut session, &handle) == kept);
    session.run(&handle, json!({ "frames": 400 }));
    assert!(everything(&mut session, &handle) == loaded);
    let mut another = Session::reading(&firmware());
    let read = open_state(&mut another, "spectrum48", &filed)["handle"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(everything(&mut another, &read) == kept);
    another.run(&read, json!({ "frames": 400 }));
    assert!(everything(&mut another, &read) == loaded);
}

// A 6128 stood up from its state file finds its disc controller as AMSDOS
// set it up with SPECIFY as it started, which a snapshot does not keep
// (a_cpc_read_from_its_snapshot_finds_its_disc_controller_as_at_power_on),
// and catalogues its disc and saves to it across two tracks with nothing
// written in.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_cpc_stood_up_from_its_state_file_finds_its_disc_controller_as_amsdos_left_it() {
    let scratch = Roms::new(&[]);
    let disc = scratch.write("blank.dsk", &blank_data_disc());
    let mut session = Session::reading(&firmware());
    let live = session.open("cpc6128");
    session.run(&live, json!({ "ticks": 78 * CPC_FRAME_TICKS }));
    session.answer("disc_insert", json!({ "handle": live, "path": disc }));
    let state = keep(&mut session, &live);
    let path = scratch.0.join("started.state");
    save_state(&mut session, &live, &state, &path);
    let font = cpc_font(&mut session, &live, "cpc6128");
    let mut another = Session::reading(&firmware());
    let read = open_state(&mut another, "cpc6128", &path)["handle"]
        .as_str()
        .unwrap()
        .to_owned();
    for (field, value) in [
        ("fdc.non_dma", json!(true)),
        ("fdc.step_time", json!(12000)),
        ("fdc.head_load_time", json!(4000)),
        ("fdc.head_unload_time", json!(32000)),
    ] {
        assert_eq!(another.inspect(&read, field), value, "{field}");
    }
    let catalogues = |session: &mut Session, free: &str| {
        session.answer("type", json!({ "handle": read, "text": "CAT\n" }));
        session.run(&read, json!({ "frames": 250 }));
        let text = cpc_text(session, &read, &scratch, &font);
        text.iter().any(|line| line.replace(' ', "") == free)
    };
    assert!(catalogues(&mut another, "178Kfree"));
    let save = "SAVE\"THREE\",B,&4000,&A00\n";
    another.answer("type", json!({ "handle": read, "text": save }));
    another.run(&read, json!({ "frames": 600 }));
    assert!(catalogues(&mut another, "175Kfree"));
}

// A run by frames from a state file ends where it ends on the machine the
// state was kept from, a third of a frame on from a retrace: the 6845's
// counters and the Gate Array's interrupt counter are the machine's. A
// snapshot holds neither, so a run by frames from one ends at the retrace
// the 6845's first vertical sync brings from the top of its frame, as
// docs/index.en.md says.
#[test]
#[ignore = "needs the emulator's fetched firmware and its command line: make test-firmware"]
fn a_cpc_stood_up_from_its_state_file_keeps_its_place_in_the_frame() {
    let scratch = Roms::new(&[]);
    let mut session = Session::reading(&firmware());
    let live = session.open("cpc6128");
    session.run(&live, json!({ "frames": 78 }));
    session.run(&live, json!({ "ticks": CPC_FRAME_TICKS / 3 }));
    let state = keep(&mut session, &live);
    let path = scratch.0.join("partway.state");
    save_state(&mut session, &live, &state, &path);
    let snapshot = scratch.0.join("partway.sna");
    session.answer("snapshot_save", json!({ "handle": live, "path": snapshot }));
    let place = |session: &mut Session, handle: &str| {
        ["crtc.c4", "crtc.c9", "crtc.c0", "gate_array.r52"]
            .map(|field| session.inspect(handle, field))
    };
    let kept = place(&mut session, &live);
    let rest = session.run(&live, json!({ "frames": 1 }))["ticks"].clone();
    let mut another = Session::reading(&firmware());
    let read = open_state(&mut another, "cpc6128", &path)["handle"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(place(&mut another, &read), kept);
    assert_eq!(another.run(&read, json!({ "frames": 1 }))["ticks"], rest);
    let from_snapshot = another.open_from("cpc6128", &snapshot);
    assert!(place(&mut another, &from_snapshot) != kept);
    assert!(another.run(&from_snapshot, json!({ "frames": 1 }))["ticks"] != rest);
}
