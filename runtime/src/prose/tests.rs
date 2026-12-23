use serde_json::{Value, json};

use super::{
    person::{LINE_STARTS, PERSON_TARGETS},
    *,
};

#[test]
fn a_link_runs_nothing_and_a_persons_link_never_leads_to_a_file() {
    let runs = |text: &str| serde_json::to_value(blocks(text, None, &[])).unwrap();
    for text in ["[run](javascript:alert(1))", "[run](data:text/html,x)"] {
        assert_eq!(runs(text)[0]["runs"], json!([{ "text": "run" }]));
    }
    assert_eq!(
        said("[docs](https://kodosi.com/docs), <me@kodosi.com> and https://kodosi.com/a_b."),
        json!([
            { "text": "docs", "link": "https://kodosi.com/docs" },
            { "text": ", " },
            { "text": "me@kodosi.com", "link": "mailto:me@kodosi.com" },
            { "text": " and " },
            { "text": "https://kodosi.com/a_b", "link": "https://kodosi.com/a_b" },
            { "text": "." },
        ])
    );
    assert_eq!(
        said(
            "[notes](notes.md) [hosts](file:///etc/hosts) [run](javascript:alert(1)) /etc/hosts ~/a.md src/main.rs"
        ),
        json!([{ "text": "notes hosts run /etc/hosts ~/a.md src/main.rs" }])
    );
}

fn wide_tables() -> [String; 3] {
    let wide = format!(
        "{}|\n{}|\n{}",
        "|a".repeat(420),
        "|-".repeat(420),
        "x\n".repeat(630)
    );
    let tables = vec![wide; 16].join("\n");
    let spaced = format!(
        "{}|\n{}|\n\u{a0}\n{}",
        "|a".repeat(256),
        "|-".repeat(256),
        "x\n".repeat(1_100)
    );
    [
        tables.replace('\n', "\r"),
        tables,
        vec![spaced; 15].join("\n"),
    ]
}

#[test]
fn hostile_words_read_at_once_into_no_more_than_an_app_can_draw() {
    let row = format!("{}|\n", "| a ".repeat(40));
    let key = format!("/{}/a.md", "k".repeat(1_000));
    let lists = format!("{}x", "- ".repeat(20_000));
    let code = format!("```\n{}```", "a\n".repeat(40_000));
    let mut shapes = vec![
        lists.clone(),
        format!("{}x", "> ".repeat(20_000)),
        "- a\n".repeat(20_000),
        format!("{row}{}|\n{}", "|---".repeat(40), row.repeat(1_000)),
        "*a* `b` ".repeat(10_000),
        code.clone(),
        format!(
            "[{}](https://kodosi.com/{})",
            "*a*b".repeat(250),
            "a".repeat(47_000)
        ),
        format!(
            "[{}](https://kodosi.com/{})",
            "*a*b".repeat(6_000),
            "a".repeat(2_000)
        ),
        format!(
            "{}\n\n[r]: https://kodosi.com/{}",
            format!("[{}][r] ", "*a*b".repeat(100)).repeat(3),
            "a".repeat(46_000)
        ),
        "a.md ".repeat(9_000),
        "_www.".repeat(13_000),
        format!("https://kodosi.com/a{}", ")".repeat(40_000)),
    ];
    shapes.extend(wide_tables());
    for text in &shapes {
        let read = blocks(text, None, &[key.as_str()]);
        let drawn: usize = read
            .iter()
            .map(|block| match &block.body {
                Body::Table { header, rows, .. } => header.len() + rows.len() * header.len(),
                _ => 1,
            })
            .sum();
        assert!(drawn <= MOST_BLOCKS, "{drawn}");
        let mut targets = 0;
        for block in &read {
            assert!(block.lists.len() <= DEEPEST && block.quote <= DEEPEST);
            let texts = match &block.body {
                Body::Text { runs } | Body::Heading { runs, .. } => vec![runs.clone()],
                Body::Table { header, rows, .. } => std::iter::once(header)
                    .chain(rows)
                    .flatten()
                    .cloned()
                    .collect(),
                Body::Code { .. } | Body::Rule => Vec::new(),
            };
            for runs in texts {
                let characters: usize = runs.iter().map(|run| run.text.chars().count()).sum();
                assert!(runs.len() <= MOST_RUNS && characters <= MOST_CHARACTERS + 1);
                for target in runs.iter().flat_map(|run| run.link.iter().chain(&run.file)) {
                    assert!(target.len() <= MOST_TARGET);
                    targets += target.len();
                }
            }
        }
        assert!(targets <= MOST_TARGETS, "{targets}");
        let json = serde_json::to_vec(&read).unwrap_or_default().len();
        assert!(json <= 2 * text.len() + 2 * MOST_TARGETS, "{json}");
    }
    let code = blocks(&code, None, &[]);
    assert!(matches!(&code[0].body, Body::Code { text, .. } if text.len() == 79_999));
    let lists = blocks(&lists, None, &[]);
    let last = lists.last().map(|block| block.body.words());
    assert_eq!(last.as_deref(), Some("x"), "no word is lost");
}

fn grown(text: &str, step: usize) -> Vec<Block> {
    let mut settled = Vec::new();
    let mut open = Vec::new();
    let (mut from, mut drawn, mut end) = (0, 0, 0);
    while end < text.len() {
        end = (end + step).min(text.len());
        while !text.is_char_boundary(end) {
            end += 1;
        }
        let read = written(&text[from..end], None, &[], drawn);
        settled.extend_from_slice(&read.blocks[..read.settled]);
        open = read.blocks[read.settled..].to_vec();
        from += read.from;
        drawn = read.drawn;
    }
    settled.extend(open);
    settled
}

#[test]
fn words_read_as_they_grow_read_as_they_do_at_once_and_draw_no_more() {
    let answer = "# Plan\r\n\r\nFirst **bold** and `code`, see src/main.rs.\n\n- one\n- two\n\n  more of two\n\n\
        1. first\n2. second\n\n> quoted\n> words\n\n```rust\nlet a = 1;\n\nlet b = 2;\n```\n\n\
        | a | b |\n|---|--:|\n| 1 | 2 |\n\nTitle\n=====\n\n    indented\n\n***\n\nLast words, é and 🙂.";
    for step in [1, 7, 64] {
        assert_eq!(grown(answer, step), blocks(answer, None, &[]), "{step}");
    }
    for text in ["x\n\n".repeat(5_000), "- x\n\n# y\n\n".repeat(2_000)] {
        assert!(grown(&text, 4_001).len() <= MOST_BLOCKS);
    }
    let mut crossing = String::from(
        "| a |\n|---|\n| 1 |\n---\n\n| b |\n|---|\n| 2 |\n---\n\n| c1 | c2 | c3 | c4 |\n|---|---|---|---|",
    );
    for row in 0..1021 {
        crossing.push_str(&format!("\n| {row} | {row} | {row} | {row} |"));
    }
    crossing.push_str("\n| last | row | crosses | limit |");
    let read = written(&crossing, None, &[], 0);
    assert!(read.settled <= read.blocks.len());
    assert!(read.from <= crossing.len());
    assert!(grown(&crossing, 2_000).len() <= MOST_BLOCKS);
}

const NAMES: [&str; 6] = [
    "Leo Park",
    "leo",
    "Amber Wren",
    "Build",
    "Build 2",
    "fix *stars*",
];

fn said(text: &str) -> Value {
    serde_json::to_value(inline(text, &NAMES.map(|name| vec![name.to_owned()]))).unwrap_or_default()
}

#[test]
fn hostile_words_of_a_person_read_at_once_and_their_links_stay_in_their_room() {
    let every_line_start: String = LINE_STARTS.iter().collect();
    assert_eq!(
        said(&format!("{every_line_start}**a** @Build")),
        json!([
            { "text": format!("{every_line_start}**a** ") },
            { "text": "@Build", "mention": 3 },
        ])
    );
    let shapes = [
        "*a* `b` @Build ".repeat(10_000),
        "@leo".repeat(20_000),
        format!("{}a{}", "*_".repeat(20_000), "_*".repeat(20_000)),
        format!("{}a", "[".repeat(40_000)),
        "```\n".repeat(20_000),
        format!("[a](https://kodosi.com/{}) b", "a".repeat(3_000)),
        format!(
            "[{}](https://kodosi.com/{})",
            "*a*b".repeat(16_000),
            "a".repeat(2_000)
        ),
        format!("https://kodosi.com/{} ", "a".repeat(2_000)).repeat(40),
        "\u{f0000}@Build\u{a0}".repeat(10_000),
        "&#xF0000;&nbsp;".repeat(5_000),
        "_www.".repeat(13_000),
    ];
    for text in &shapes {
        let read = inline(text, &NAMES.map(|name| vec![name.to_owned()]));
        let characters: usize = read.iter().map(|run| run.text.chars().count()).sum();
        assert!(characters <= text.chars().count());
        assert!(
            read.iter()
                .all(|run| !run.text.is_empty() && run.file.is_none())
        );
        let mut targets = 0;
        for target in read.iter().filter_map(|run| run.link.as_ref()) {
            assert!(target.len() <= MOST_TARGET);
            targets += target.len();
        }
        assert!(
            targets <= MOST_TARGETS.max(PERSON_TARGETS * text.len()),
            "{targets}"
        );
    }
}
