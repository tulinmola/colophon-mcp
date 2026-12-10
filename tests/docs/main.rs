// The pages under docs/ held to the server. A page's example is a
// `tools/call`'s params, its tool's `name` and its `arguments`, and the fenced
// JSON after it, where there is one, is its answer with fields left out:
// every field shown must be in the server's answer, as shown, and an array
// shown must be its answer's, element for element, unless it ends in "…",
// when its other elements are some of the answer's, in order. Every request
// must succeed, and the PNGs after it are every image it answers, byte for
// byte. An SVG after it is a diagram, and must be what diagrams.rs draws
// there, byte for byte. Each page's examples run in order on a server of
// their own, on the firmware the emulator fetches, which `make test-firmware`
// asks for.

mod diagrams;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

// Long past anything a page asks of the server, so that a server that has
// stopped answering fails the test rather than hanging it.
const PATIENCE: Duration = Duration::from_secs(60);

const CUT_SHORT: &str = "…";

struct Example {
    line: usize,
    request: Value,
    answer: Option<Value>,
    pictures: Vec<PathBuf>,
    diagrams: Vec<PathBuf>,
}

fn files(directory: &Path, extension: &str, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("the docs folder reads") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            files(&path, extension, found);
        } else if path.extension().is_some_and(|other| other == extension) {
            found.push(path);
        }
    }
}

fn is_request(value: &Value) -> bool {
    value.as_object().is_some_and(|object| {
        object.get("name").is_some_and(Value::is_string)
            && object.keys().all(|key| key == "name" || key == "arguments")
    })
}

// Every JSON block on a page must parse. A page without a request, as
// install.en.md is, is not replayed; on any other, a JSON block or a picture
// must answer the request before it.
fn examples(page: &Path) -> Vec<Example> {
    let text = fs::read_to_string(page).expect("the page reads");
    let mut examples: Vec<Example> = Vec::new();
    let mut unanswered = None;
    let mut fence: Option<(usize, String)> = None;
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        match &mut fence {
            Some((start, body)) if line.trim_end() == "```" => {
                let value: Value = serde_json::from_str(body).unwrap_or_else(|problem| {
                    panic!(
                        "{}:{start}: the JSON does not parse: {problem}",
                        page.display()
                    )
                });
                if is_request(&value) {
                    examples.push(Example {
                        line: *start,
                        request: value,
                        answer: None,
                        pictures: Vec::new(),
                        diagrams: Vec::new(),
                    });
                } else if let Some(example) = examples.last_mut()
                    && example.answer.is_none()
                    && example.pictures.is_empty()
                    && example.diagrams.is_empty()
                {
                    example.answer = Some(value);
                } else {
                    unanswered.get_or_insert(*start);
                }
                fence = None;
            }
            Some((_, body)) => {
                body.push_str(line);
                body.push('\n');
            }
            None if line == "```json" => fence = Some((number, String::new())),
            None => {
                let Some(target) = line
                    .trim_end()
                    .strip_prefix("![")
                    .and_then(|rest| rest.split_once("]("))
                    .and_then(|(_, rest)| rest.strip_suffix(')'))
                    .and_then(|target| target.split(' ').next())
                else {
                    continue;
                };
                let picture = page.parent().expect("a folder").join(target);
                match examples.last_mut() {
                    Some(example) if target.ends_with(".svg") => example.diagrams.push(picture),
                    Some(example) => example.pictures.push(picture),
                    None => _ = unanswered.get_or_insert(number),
                }
            }
        }
    }
    if let Some((start, _)) = fence {
        panic!("{}:{start}: the JSON never closes", page.display());
    }
    if let Some(line) = unanswered
        && !examples.is_empty()
    {
        panic!(
            "{}:{line}: no request stands right before this answer or picture",
            page.display()
        );
    }
    examples
}

fn holds(shown: &Value, answered: &Value) -> bool {
    match (shown, answered) {
        (Value::Object(shown), Value::Object(answered)) => shown.iter().all(|(key, value)| {
            answered
                .get(key)
                .is_some_and(|answered| holds(value, answered))
        }),
        (Value::Array(shown), Value::Array(answered)) => match shown.split_last() {
            Some((last, some)) if last == CUT_SHORT => {
                let mut rest = answered.iter();
                some.iter()
                    .all(|value| rest.any(|answered| holds(value, answered)))
            }
            _ => {
                shown.len() == answered.len()
                    && shown
                        .iter()
                        .zip(answered)
                        .all(|(value, answered)| holds(value, answered))
            }
        },
        _ => shown == answered,
    }
}

struct Server {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
    directory: PathBuf,
    next_id: u64,
}

impl Server {
    fn start(roms: &Path, directory: PathBuf) -> Server {
        fs::create_dir_all(&directory).expect("a scratch directory");
        let mut child = Command::new(env!("CARGO_BIN_EXE_colophon-mcp"))
            .arg("--roms")
            .arg(roms)
            .current_dir(&directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap_or_else(|problem| {
                let _ = fs::remove_dir_all(&directory);
                panic!("the server does not start: {problem}")
            });
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().expect("its output"));
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in output.lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut server = Server {
            child,
            input,
            lines,
            directory,
            next_id: 0,
        };
        server.request(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "colophon-mcp-docs", "version": "0" },
            }),
        );
        server.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        server
    }

    fn send(&mut self, message: Value) {
        let input = self.input.as_mut().expect("the input is open");
        writeln!(input, "{message}").expect("the server reads its input");
        input.flush().expect("the line reaches the server");
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let line = self
            .lines
            .recv_timeout(PATIENCE)
            .expect("the server answers in time");
        let message: Value = serde_json::from_str(&line).expect("every line is JSON");
        assert_eq!(message["id"], id, "{message}");
        message
    }

    fn call(&mut self, place: &str, request: Value) -> Value {
        let mut response = self.request("tools/call", request);
        let result = response["result"].take();
        assert!(
            response["error"].is_null() && result["isError"] != true,
            "{place}: the server refused it: {response} {result}"
        );
        result
    }

    fn peek(&mut self, place: &str, handle: &str, address: &str) -> Value {
        let arguments = json!({"handle": handle, "address": address, "length": 1});
        let result = self.call(place, json!({"name": "peek", "arguments": arguments}));
        result["structuredContent"].clone()
    }

    fn finish(mut self) -> ExitStatus {
        drop(self.input.take());
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().expect("the server is waited for") {
                return status;
            }
            assert!(
                started.elapsed() < PATIENCE,
                "the server outlives its input"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn replay(page: &Path, examples: &[Example], roms: &Path, write_figures: bool) {
    let directory = std::env::temp_dir().join(format!("colophon-mcp-docs-{}", std::process::id()));
    let mut server = Server::start(roms, directory);
    let mut answers = Vec::new();
    for example in examples {
        let place = format!("{}:{}", page.display(), example.line);
        let result = server.call(&place, example.request.clone());
        if let Some(shown) = &example.answer {
            let answered = &result["structuredContent"];
            assert!(
                holds(shown, answered),
                "{place}: the page shows\n{shown}\nand the server answers\n{answered}"
            );
        }
        let images: Vec<Vec<u8>> = result["content"]
            .as_array()
            .unwrap_or_else(|| panic!("{place}: no content in {result}"))
            .iter()
            .filter(|content| content["type"] == "image")
            .map(|image| {
                let data = image["data"].as_str();
                let decoded = data.and_then(|data| STANDARD.decode(data).ok());
                decoded.unwrap_or_else(|| panic!("{place}: an image not in base64"))
            })
            .collect();
        assert_eq!(
            images.len(),
            example.pictures.len(),
            "{place}: images answered {}, pictures shown {}",
            images.len(),
            example.pictures.len()
        );
        for (image, picture) in images.iter().zip(&example.pictures) {
            if write_figures {
                fs::write(picture, image).expect("the picture is written");
                continue;
            }
            let shown = fs::read(picture).unwrap_or_else(|problem| {
                panic!("{place}: {} does not read: {problem}", picture.display())
            });
            assert!(
                &shown == image,
                "{place}: {} is not the picture the server answers; `make figures` writes it again",
                picture.display()
            );
        }
        answers.push(result["structuredContent"].clone());
        for diagram in &example.diagrams {
            let name = diagram.file_name().expect("a file").to_string_lossy();
            let drawn = diagrams::draw(&name, &answers, &mut |handle, address| {
                server.peek(&place, handle, address)
            });
            if write_figures {
                fs::write(diagram, &drawn).expect("the diagram is written");
                continue;
            }
            let shown = fs::read_to_string(diagram).unwrap_or_else(|problem| {
                panic!("{place}: {} does not read: {problem}", diagram.display())
            });
            assert!(
                shown == drawn,
                "{place}: {} is not what the server's answers draw; `make figures` draws it again",
                diagram.display()
            );
        }
    }
    let status = server.finish();
    assert!(
        status.success(),
        "{}: the server ended {status}",
        page.display()
    );
}

#[test]
#[ignore = "the firmware tier: make test-firmware"]
fn every_example_on_a_page_is_what_the_server_answers() {
    let roms = PathBuf::from(env!("COLOPHON_MCP_EMULATOR_DIR")).join("roms");
    assert!(
        roms.join("cpc6128.rom").exists(),
        "no firmware in {}: run `make roms` in the emulator",
        roms.display()
    );
    let write_figures = std::env::var_os("COLOPHON_MCP_WRITE_FIGURES").is_some();
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
    let mut found = Vec::new();
    files(&docs, "md", &mut found);
    found.sort();
    let mut replayed = 0;
    let mut drawn = Vec::new();
    for page in &found {
        let examples = examples(page);
        if !examples.is_empty() {
            replay(page, &examples, &roms, write_figures);
            replayed += 1;
            drawn.extend(examples.into_iter().flat_map(|example| example.diagrams));
        }
    }
    assert!(replayed > 0, "no page gives an example");
    let mut diagrams = Vec::new();
    files(&docs, "svg", &mut diagrams);
    diagrams.sort();
    drawn.sort();
    assert_eq!(
        drawn, diagrams,
        "every diagram is drawn after an example on its page"
    );
}
