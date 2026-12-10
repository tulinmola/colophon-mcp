// The diagrams the pages under docs/ show. Each is drawn from the server's
// answers to the examples before it on its page, and from what it reads of the
// machine then, so what a diagram tells of the machine is what the server gave;
// its scales are its own.

use std::fmt::Write;

use serde_json::Value;

const WIDTH: i64 = 720;

// The Colophon Project's palette (its src/css/tokens.css), light and then dark,
// in the classes of the emulator's tools/diagrams.c that these diagrams use: an
// SVG shown as an image cannot read the page's tokens, and follows the reader's
// scheme only through a query of its own.
const STYLE: &str = "<style>
text { font-family: ui-serif, Charter, \"Bitstream Charter\", \"Iowan Old Style\", Georgia, serif; font-size: 12px; fill: #221f1a }
.quiet { fill: #6d6555 }
.rule { stroke: #6d6555; stroke-width: 1; fill: none }
.trace { stroke: #221f1a; stroke-width: 1.5; fill: none }
.ink { fill: #221f1a }
.blue { fill: #00697f; fill-opacity: 0.45 }
.amber { fill: #9a5b00; fill-opacity: 0.45 }
.red { fill: #8a3324 }
.empty { fill: none; stroke: #6d6555; stroke-opacity: 0.6 }
.red-words { fill: #8a3324 }
@media (prefers-color-scheme: dark) {
  text { fill: #e6e1d7 }
  .quiet { fill: #9a9384 }
  .rule { stroke: #9a9384 }
  .trace { stroke: #e6e1d7 }
  .ink { fill: #e6e1d7 }
  .blue { fill: #55c8e0 }
  .amber { fill: #f0b055 }
  .red { fill: #d3866a }
  .empty { stroke: #9a9384 }
  .red-words { fill: #d3866a }
}
</style>
";

// A diagram reads the machine only through `peek`, given a handle and an
// address, so it changes nothing the page's next request finds.
pub fn draw(name: &str, answers: &[Value], peek: &mut dyn FnMut(&str, &str) -> Value) -> String {
    match name {
        "addresses-at-the-prompt.svg" | "addresses-in-basic.svg" => addresses(answers, peek),
        "gathered.svg" => gathered(answers),
        "ranges.svg" => ranges(answers),
        "branches.svg" => branches(answers),
        _ => panic!("no diagram is drawn as {name}"),
    }
}

struct Drawing {
    text: String,
}

impl Drawing {
    fn new(height: i64) -> Drawing {
        let mut text = String::new();
        let _ = writeln!(
            text,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{WIDTH}\" height=\"{height}\" viewBox=\"0 0 {WIDTH} {height}\">"
        );
        text.push_str(STYLE);
        Drawing { text }
    }

    fn rectangle(&mut self, class: &str, x: i64, y: i64, width: i64, height: i64) {
        let _ = writeln!(
            self.text,
            "<rect class=\"{class}\" x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{height}\"/>"
        );
    }

    fn line(&mut self, class: &str, from: (i64, i64), to: (i64, i64)) {
        let _ = writeln!(
            self.text,
            "<line class=\"{class}\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/>",
            from.0, from.1, to.0, to.1
        );
    }

    fn dot(&mut self, x: i64, y: i64) {
        let _ = writeln!(
            self.text,
            "<circle class=\"ink\" cx=\"{x}\" cy=\"{y}\" r=\"4\"/>"
        );
    }

    // Words are placed by their anchor, never by a measured width: the reader's
    // system chooses the font.
    fn words(&mut self, class: &str, anchor: &str, x: i64, y: i64, words: &str) {
        let escaped = words
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let class = if class.is_empty() {
            String::new()
        } else {
            format!(" class=\"{class}\"")
        };
        let _ = writeln!(
            self.text,
            "<text{class} text-anchor=\"{anchor}\" x=\"{x}\" y=\"{y}\">{escaped}</text>"
        );
    }

    fn finish(mut self) -> String {
        self.text.push_str("</svg>\n");
        self.text
    }
}

fn number(written: &str) -> i64 {
    let digits = written.strip_prefix('&').expect("a number written after &");
    i64::from_str_radix(digits, 16).expect("hexadecimal digits")
}

fn text_of<'a>(value: &'a Value, what: &str) -> &'a str {
    value
        .as_str()
        .unwrap_or_else(|| panic!("{what} is not a string: {value}"))
}

fn count_of(value: &Value, what: &str) -> i64 {
    value
        .as_i64()
        .unwrap_or_else(|| panic!("{what} is not a number: {value}"))
}

fn memory_of(location: &str) -> (&str, i64) {
    let (memory, offset) = location
        .rsplit_once(' ')
        .unwrap_or_else(|| panic!("{location} is not a location"));
    (memory, number(offset))
}

fn class_of(memory: &str) -> &'static str {
    if memory == "ram" { "blue" } else { "amber" }
}

// The processor's four 16K blocks above the machine's memories, each joined to
// the block of a memory its first byte reaches now. Every machine the server
// opens pages its memory in 16K blocks, so a block's first byte tells where all
// of it reaches; but only a 6128 gives a location for every address.
fn addresses(answers: &[Value], peek: &mut dyn FnMut(&str, &str) -> Value) -> String {
    const BLOCK: i64 = 0x4000;
    const BLOCK_WIDTH: i64 = 50;
    const BETWEEN_MEMORIES: i64 = 36;
    const QUARTER_WIDTH: i64 = 120;
    let opened = answers
        .iter()
        .find(|answer| answer.get("memories").is_some())
        .expect("the page opens a machine");
    let handle = text_of(&opened["handle"], "the handle");
    let memories: Vec<(&str, i64)> = opened["memories"]
        .as_array()
        .expect("a list of memories")
        .iter()
        .map(|memory| {
            let last = number(text_of(&memory["last"], "a memory's last offset"));
            (
                text_of(&memory["name"], "a memory's name"),
                (last + 1) / BLOCK,
            )
        })
        .collect();
    let reached: Vec<(String, i64)> = (0..4)
        .map(|quarter| {
            let address = format!("&{:04X}", quarter * BLOCK);
            let answer = peek(handle, &address);
            let location = text_of(
                &answer["location"],
                "the location of every address, which only a 6128 gives,",
            );
            let (memory, offset) = memory_of(location);
            (memory.to_string(), offset / BLOCK)
        })
        .collect();

    let mut drawing = Drawing::new(250);
    let quarters_left = (WIDTH - 4 * QUARTER_WIDTH - 3 * 8) / 2;
    drawing.words(
        "quiet",
        "start",
        quarters_left,
        18,
        "Addresses: the processor's 64K",
    );
    let gaps = memories.len() as i64 - 1;
    let blocks: i64 = memories.iter().map(|(_, count)| count).sum();
    let blocks_left =
        (WIDTH - blocks * BLOCK_WIDTH - (blocks - 1 - gaps) * 2 - gaps * BETWEEN_MEMORIES) / 2;
    let mut block_middles = Vec::new();
    let mut x = blocks_left;
    for (memory, count) in &memories {
        let group_left = x;
        for block in 0..*count {
            let is_reached = reached.contains(&(memory.to_string(), block));
            let class = if is_reached {
                class_of(memory)
            } else {
                "empty"
            };
            drawing.rectangle(class, x, 150, BLOCK_WIDTH, 30);
            let offset = format!("&{:04X}", block * BLOCK);
            drawing.words("", "middle", x + BLOCK_WIDTH / 2, 169, &offset);
            block_middles.push((memory.to_string(), block, x + BLOCK_WIDTH / 2));
            x += BLOCK_WIDTH + 2;
        }
        x += BETWEEN_MEMORIES - 2;
        drawing.words(
            "quiet",
            "middle",
            (group_left + x - BETWEEN_MEMORIES) / 2,
            198,
            memory,
        );
    }
    for (quarter, (memory, block)) in reached.iter().enumerate() {
        let left = quarters_left + quarter as i64 * (QUARTER_WIDTH + 8);
        let first = quarter as i64 * BLOCK;
        drawing.rectangle(class_of(memory), left, 28, QUARTER_WIDTH, 30);
        let span = format!("&{:04X} to &{:04X}", first, first + BLOCK - 1);
        drawing.words("", "middle", left + QUARTER_WIDTH / 2, 47, &span);
        let (_, _, middle) = block_middles
            .iter()
            .find(|(name, number, _)| name == memory && number == block)
            .expect("the block an address reaches is one of the machine's");
        drawing.line("rule", (left + QUARTER_WIDTH / 2, 58), (*middle, 150));
    }
    drawing.words(
        "quiet",
        "start",
        blocks_left,
        218,
        "Locations: the machine's memories",
    );
    let mut x = blocks_left;
    for (class, meaning) in [
        ("blue", "RAM reached now"),
        ("amber", "ROM reached now"),
        ("empty", "not reached now"),
    ] {
        drawing.rectangle(class, x, 230, 12, 12);
        drawing.words("quiet", "start", x + 18, 240, meaning);
        x += 140;
    }
    drawing.finish()
}

fn character_name(code: i64) -> String {
    match code {
        10 => "LF".to_string(),
        13 => "CR".to_string(),
        32..=126 => char::from(code as u8).to_string(),
        _ => format!("&{code:02X}"),
    }
}

fn gathered(answers: &[Value]) -> String {
    const LEFT: i64 = 20;
    const SPAN: i64 = 640;
    let run = answers.last().expect("the page runs a machine");
    let ticks = count_of(&run["ticks"], "the run's ticks");
    let start = count_of(&run["tick"], "the run's tick") - ticks;
    let matches = run["gathered"].as_array().expect("a gathering");
    assert!(
        matches.len() < 32,
        "a gathering that captures is cut at 32 matches, and its first may not be the run's"
    );
    let x_of = |tick: i64| LEFT + (tick - start) * SPAN / ticks;

    let mut drawing = Drawing::new(130);
    drawing.line("rule", (LEFT, 90), (LEFT + SPAN, 90));
    for (x, anchor, words) in [
        (LEFT, "start", "tick 0 of the run".to_string()),
        (LEFT + SPAN, "end", format!("tick {ticks}, its end")),
    ] {
        drawing.line("rule", (x, 90), (x, 95));
        drawing.words("quiet", anchor, x, 110, &words);
    }
    let mut controls: Vec<(i64, String)> = Vec::new();
    for (index, found) in matches.iter().enumerate() {
        let x = x_of(count_of(&found["tick"], "a match's tick"));
        let code = count_of(
            &found["captured"]["values"]["cpu.a"],
            "the A a match captured",
        );
        drawing.rectangle(if index == 0 { "red" } else { "ink" }, x - 1, 78, 2, 12);
        let name = character_name(code);
        if name.chars().count() == 1 {
            drawing.words("", "middle", x, 72, &name);
        } else {
            match controls.last_mut() {
                Some((last_x, names)) if x - *last_x < 12 => names.push_str(&format!(" {name}")),
                _ => controls.push((x, name)),
            }
        }
    }
    for (x, names) in &controls {
        drawing.words("quiet", "middle", *x, 56, names);
    }
    let first = x_of(count_of(&matches[0]["tick"], "the first match's tick"));
    drawing.line("rule", (first, 28), (first, 44));
    drawing.words(
        "red-words",
        "start",
        first + 4,
        34,
        "until would stop the run here",
    );
    drawing.finish()
}

fn ranges(answers: &[Value]) -> String {
    const LABELS_RIGHT: i64 = 150;
    const BARS_LEFT: i64 = 160;
    const LONGEST_BAR: i64 = 440;
    const ROW: i64 = 16;
    let run = answers.last().expect("the page runs a machine");
    let ranges = run["ranges"].as_array().expect("a count by range");
    assert_eq!(
        Some(ranges.len() as u64),
        run["ranges_counted"].as_u64(),
        "a count by range that lists only some of its ranges"
    );
    let most = ranges
        .iter()
        .map(|range| count_of(&range["count"], "a range's count"))
        .max()
        .expect("at least one range");

    let rows = ranges.len() as i64;
    let mut drawing = Drawing::new(40 + rows * ROW + 40);
    drawing.words("quiet", "end", LABELS_RIGHT, 20, "range");
    drawing.words(
        "quiet",
        "start",
        BARS_LEFT,
        20,
        "times its instructions ran",
    );
    let mut memories: Vec<&str> = Vec::new();
    for (row, range) in ranges.iter().enumerate() {
        let top = 30 + row as i64 * ROW;
        let first = text_of(&range["execute"], "a range's first address");
        let last = text_of(&range["to"], "a range's last address");
        let location = text_of(
            &range["location"],
            "a range's location, which only a 6128 gives everywhere,",
        );
        let (memory, _) = memory_of(location);
        if !memories.contains(&memory) {
            memories.push(memory);
        }
        let count = count_of(&range["count"], "a range's count");
        let length = (count * LONGEST_BAR / most).max(1);
        drawing.words(
            "",
            "end",
            LABELS_RIGHT,
            top + 10,
            &format!("{first} to {last}"),
        );
        drawing.rectangle(class_of(memory), BARS_LEFT, top + 1, length, ROW - 4);
        drawing.words(
            "",
            "start",
            BARS_LEFT + length + 6,
            top + 10,
            &count.to_string(),
        );
    }
    let mut x = BARS_LEFT;
    let key = 30 + rows * ROW + 20;
    for memory in memories {
        drawing.rectangle(class_of(memory), x, key - 10, 12, 12);
        drawing.words("quiet", "start", x + 18, key, memory);
        x += 120;
    }
    drawing.finish()
}

fn entry_words(entry: &Value) -> String {
    let tool = text_of(&entry["tool"], "an entry's tool");
    let arguments = &entry["arguments"];
    if let Some(frames) = arguments.get("frames") {
        format!("{tool} {frames} frames")
    } else if let Some(text) = arguments.get("text") {
        format!("{tool} {text}")
    } else {
        tool.to_string()
    }
}

// A machine's ticks from its opening, splitting at the state kept into one
// branch for each journal on the page.
fn branches(answers: &[Value]) -> String {
    const LEFT: i64 = 30;
    const SPAN: i64 = 470;
    let kept = answers
        .iter()
        .find(|answer| answer.get("state").is_some())
        .expect("the page keeps a state");
    let state = text_of(&kept["state"], "the state's name");
    let fork = count_of(&kept["tick"], "the state's tick");
    let journals: Vec<(&Value, i64)> = answers
        .iter()
        .enumerate()
        .filter(|(_, answer)| answer.get("entries").is_some())
        .map(|(index, journal)| {
            let end = answers[..index]
                .iter()
                .rev()
                .find_map(|answer| answer["tick"].as_i64())
                .expect("a journal follows the run that ends its branch");
            (journal, end)
        })
        .collect();
    assert!(
        journals.len() == 2
            && journals
                .iter()
                .all(|(journal, _)| journal.get("next").is_none()),
        "the diagram draws two branches, each from a whole journal"
    );
    let last = journals
        .iter()
        .map(|(_, end)| *end)
        .max()
        .expect("a journal");
    let x_of = |tick: i64| LEFT + tick * SPAN / last;

    let mut drawing = Drawing::new(220);
    let middle = 100;
    let entries: Vec<&Vec<Value>> = journals
        .iter()
        .map(|(journal, _)| journal["entries"].as_array().expect("a journal's entries"))
        .collect();
    let shared = (0..entries[0].len())
        .take_while(|index| {
            entries
                .iter()
                .all(|list| list.get(*index) == entries[0].get(*index))
        })
        .count();
    let tick_of = |entry: &Value| count_of(&entry["tick"], "an entry's tick");
    assert!(
        entries[0][..shared]
            .iter()
            .all(|entry| tick_of(entry) <= fork)
            && entries
                .iter()
                .all(|list| list[shared..].iter().all(|entry| tick_of(entry) >= fork)),
        "the journals part where the state was kept"
    );
    let trunk: Vec<String> = entries[0][..shared].iter().map(entry_words).collect();
    drawing.line("trace", (x_of(0), middle), (x_of(fork), middle));
    drawing.words("", "start", x_of(0), middle - 8, &trunk.join(", "));
    for (branch, ((journal, end), list)) in journals.iter().zip(&entries).enumerate() {
        let height = if branch == 0 {
            middle - 40
        } else {
            middle + 40
        };
        let bend = x_of(fork) + 20;
        drawing.line("trace", (x_of(fork), middle), (bend, height));
        drawing.line("trace", (bend, height), (x_of(*end), height));
        let after: Vec<String> = list[shared..].iter().map(entry_words).collect();
        drawing.words("", "start", bend + 8, height - 8, &after.join(", "));
        drawing.words(
            "quiet",
            "end",
            x_of(*end),
            height + 16,
            &format!("tick {end}"),
        );
        let count = count_of(&journal["count"], "a journal's count");
        drawing.words(
            "quiet",
            "start",
            x_of(*end) + 10,
            height + 4,
            &format!("journal: {count} entries"),
        );
    }
    drawing.dot(x_of(fork), middle);
    drawing.words(
        "quiet",
        "end",
        x_of(fork) - 8,
        middle + 20,
        &format!("{state}, kept at tick {fork}"),
    );
    drawing.line("rule", (x_of(0), 190), (x_of(last), 190));
    for tick in [0, fork, last] {
        drawing.line("rule", (x_of(tick), 186), (x_of(tick), 194));
        drawing.words("quiet", "middle", x_of(tick), 208, &tick.to_string());
    }
    drawing.finish()
}
