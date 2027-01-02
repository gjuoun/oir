//! Seeded deterministic multilingual and whitespace/punctuation corpus checks.

use super::tests::tool_def;
use super::tool_oracle_tests::comparison_suite;
use super::tool_spec::ToolSpecTable;
use crate::kernel::llm::ToolDef;
use serde_json::json;

const POOL: &[char] = &[
    'a',
    'b',
    'c',
    'd',
    'e',
    'r',
    'w',
    'x',
    'z',
    'R',
    'W',
    'S',
    'M',
    'T',
    '0',
    '1',
    '_',
    '-',
    '.',
    ':',
    ';',
    '(',
    ')',
    ',',
    ' ',
    '!',
    '?',
    '/',
    '\t',
    '\n',
    '\r',
    '\u{B}',
    '\u{C}',
    '\u{A0}',
    '\u{85}',
    '\u{1680}',
    '\u{2003}',
    '\u{2028}',
    '\u{2029}',
    '\u{202F}',
    '\u{205F}',
    '\u{3000}',
    '\u{FEFF}',
    '文',
    '字',
    '查',
    'ソ',
    'α',
    'Σ',
    'ς',
    '🚀',
    '🗂',
    '✨',
    '\u{301}',
    '\u{E012}',
    '\u{10433}',
];

fn next_u32(state: &mut u64) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    (*state & 0xFFFF_FFFF) as u32
}

fn rand_text(state: &mut u64, max: usize) -> String {
    let n = (next_u32(state) as usize) % (max + 1);
    (0..n)
        .map(|_| POOL[(next_u32(state) as usize) % POOL.len()])
        .collect()
}

fn mutate_name(base: &str, salt: u32) -> String {
    let mut chars: Vec<char> = base.chars().collect();
    if chars.is_empty() {
        return POOL[(salt as usize) % POOL.len()].to_string();
    }
    match salt % 4 {
        0 => {
            let i = (salt as usize) % chars.len();
            chars[i] = POOL[(i + salt as usize) % POOL.len()];
        }
        1 => {
            let i = (salt as usize) % chars.len();
            chars.remove(i);
        }
        2 => {
            let i = (salt as usize) % (chars.len() + 1);
            chars.insert(i, POOL[(salt as usize) % POOL.len()]);
        }
        _ => {}
    }
    chars.into_iter().collect()
}

#[test]
fn seeded_multilingual_and_punctuation_corpus_matches_js_oracle() {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut defs: Vec<ToolDef> = Vec::new();
    for i in 0usize..34 {
        let name = match i {
            0 => "codemode".to_owned(),
            n if n.is_multiple_of(3) => format!("mcp__srv{}__tool_{}", n % 4, n),
            n => format!("tool_{n}_{}", mutate_name("abcxyz", next_u32(&mut state))),
        };
        let desc = rand_text(&mut state, 45);
        defs.push(tool_def(
            &name,
            &desc,
            json!({"type": "object", "properties": {"q": {"type": "string"}}}),
        ));
    }
    let base_names: Vec<String> = defs
        .iter()
        .filter(|d| d.name != "codemode")
        .map(|d| d.name.clone())
        .collect();
    let mut table = ToolSpecTable::from_defs(&defs);
    for (i, entry) in table.entries.iter_mut().enumerate() {
        if i % 9 == 5 {
            entry.signature.clear();
        }
    }

    let fixed = [
        "",
        "mcp__srv",
        "mcp__srv3",
        "mcp__srv3__",
        "mcp__slim",
        "codemode",
        "🚀",
        "\u{FEFF}",
        "\u{85}",
    ];
    let mut gets: Vec<Vec<String>> = Vec::new();
    for _ in 0..820 {
        let len = (next_u32(&mut state) as usize) % 4;
        let mut batch = Vec::with_capacity(len);
        for _ in 0..len {
            let pick = next_u32(&mut state) as usize;
            let raw = if pick % 4 == 1 {
                fixed[pick % fixed.len()].to_owned()
            } else if !pick.is_multiple_of(3) {
                base_names[pick % base_names.len()].clone()
            } else {
                rand_text(&mut state, 10)
            };
            batch.push(if pick % 5 < 4 {
                mutate_name(&raw, next_u32(&mut state))
            } else {
                raw
            });
        }
        gets.push(batch);
    }

    let mut searches: Vec<String> = Vec::new();
    for si in 0..1120 {
        let q = match si % 11 {
            0 => format!("mcp__srv{}", si % 5),
            1 => format!("mcp__srv{}__", si % 4),
            2 => format!("mcp__{}", rand_text(&mut state, 5)),
            3 => format!(
                "  {}   {}  ",
                rand_text(&mut state, 6),
                rand_text(&mut state, 6)
            ),
            4 => format!(
                "{}\u{00A0}{}",
                rand_text(&mut state, 6),
                rand_text(&mut state, 6)
            ),
            5 => format!(
                "{}\u{FEFF}{}\u{2028}{}",
                rand_text(&mut state, 5),
                rand_text(&mut state, 5),
                rand_text(&mut state, 5)
            ),
            6 => format!("MCP__{}", rand_text(&mut state, 8)).to_uppercase(),
            _ => rand_text(&mut state, 16),
        };
        searches.push(q);
    }
    let mut descs: Vec<String> = (0..980).map(|_| rand_text(&mut state, 58)).collect();
    for w in ["\u{85}", "\u{FEFF}", "\u{00A0}\u{2028}"] {
        descs.push(format!("{w} {w} ; (close). Next"));
    }
    let total = gets.len() + searches.len() + descs.len();
    let checked = comparison_suite("SEEDED", &table, &gets, &searches, &descs);
    assert_eq!(checked, total);
    assert!(total >= 2900);
}
