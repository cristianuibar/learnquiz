use super::super::Result;
use laravel::db::Transaction;
use laravel::validation::regex::{Captures, Regex};
use serde_json::{Value, json};
use std::sync::LazyLock;

pub(crate) fn shuffle(options: &mut [Value], seed: &str, item_id: &str, ordered: bool) {
    let mut h = format!("{seed}:{item_id}")
        .chars()
        .fold(2166136261_u32, |hash, c| {
            let first = c.encode_utf16(&mut [0; 2])[0];
            (hash ^ u32::from(first)).wrapping_mul(16777619)
        });
    let mut unchanged = true;
    for i in (1..options.len()).rev() {
        h = h.wrapping_add(0x6d2b79f5);
        let mut t = (h ^ (h >> 15)).wrapping_mul(1 | h);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t));
        let j = ((u64::from(t ^ (t >> 14)) * (i + 1) as u64) >> 32) as usize;
        options.swap(i, j);
        unchanged &= i == j;
    }
    if ordered && unchanged && options.len() > 1 {
        options.rotate_left(1);
    }
}

fn numeric_expression(text: &str) -> Option<String> {
    let text = text.replace('%', "").replace('−', "-");
    if !text.bytes().any(|c| c.is_ascii_digit())
        || !text
            .chars()
            .all(|c| c.is_whitespace() || c.is_ascii_digit() || ".,+/-".contains(c))
    {
        return None;
    }
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9][0-9,]*").unwrap());
    static GROUPED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[1-9][0-9]{0,2}(,[0-9]{3})+$").unwrap());
    static OPERATOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*([+/-])\s*").unwrap());
    let grouped = NUMBER.replace_all(text.trim(), |n: &Captures<'_>| {
        if GROUPED.is_match(&n[0]) {
            n[0].replace(',', "")
        } else {
            n[0].to_owned()
        }
    });
    let out = OPERATOR.replace_all(&grouped, "$1");
    if out.bytes().all(|c| c.is_ascii_digit()) {
        return Some(out.trim_start_matches('0').to_owned());
    }
    Some(out.into_owned())
}

fn normalize(nfd: &str) -> Vec<u16> {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{M}+").unwrap());
    let mut text = String::new();
    let lower = MARKS.replace_all(nfd, "").to_lowercase();
    let mut chars = lower.chars().peekable();
    let mut digit = false;
    while let Some(c) = chars.next() {
        if c.is_alphanumeric()
            || c.is_whitespace()
            || (c == '.' && digit && chars.peek().is_some_and(char::is_ascii_digit))
        {
            text.push(c);
        }
        digit = c.is_ascii_digit();
    }
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .encode_utf16()
        .collect()
}

fn matches_cloze(given: &str, want: &str) -> bool {
    match (numeric_expression(given), numeric_expression(want)) {
        (Some(a), Some(b)) => return a == b,
        (None, None) => (),
        _ => return false,
    }
    let a = normalize(given);
    let b = normalize(want);
    if a == b {
        return true;
    }
    if b.len() < 6 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let first = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Equal => a[first + 1..] == b[first + 1..],
        std::cmp::Ordering::Less => a[first..] == b[first + 1..],
        std::cmp::Ordering::Greater => a[first + 1..] == b[first..],
    }
}

fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

pub(crate) async fn grade_answer(
    db: &mut Transaction<'_>,
    payload: &Value,
    answer: &Value,
) -> Result<Value> {
    let options = array(&payload["options"]);
    let grade = match payload["format"].as_str() {
        Some("mcq") => {
            let right = options.iter().find(|o| o["is_correct"] == true);
            let chosen = options.iter().find(|o| o["id"] == answer["optionId"]);
            let correct = chosen.is_some() && chosen == right;
            json!({"correct":correct,"correctAnswer":right.and_then(|o|o["text"].as_str()).unwrap_or_default(),
                "chosenFeedback":chosen.filter(|_|!correct).map(|o|&o["feedback"])})
        }
        Some("multi") => {
            let chosen = array(&answer["optionIds"]);
            let mut answers = Vec::new();
            let (mut found, mut extra) = (0_usize, 0_usize);
            let mut details = Vec::new();
            for option in options {
                let selected = chosen.contains(&option["id"]);
                let correct = option["is_correct"] == true;
                if correct {
                    answers.push(option["text"].as_str().unwrap_or_default());
                    found += usize::from(selected);
                } else {
                    extra += usize::from(selected);
                }
                details.push(json!({
                    "id": option["id"], "text": option["text"], "correct": correct,
                    "chosen": selected, "note": option["feedback"]
                }));
            }
            let total = answers.len();
            json!({"correct":found==total && extra==0,"correctAnswer":answers.join(" / "),"chosenFeedback":null,
                "score":found.saturating_sub(extra) as f64 / total.max(1) as f64,
                "detail":{"kind":"multi","found":found,"total":total,"extra":extra,"options":details}})
        }
        Some("order") => {
            let order = array(&answer["order"]);
            let mut right = 0;
            let mut steps = Vec::new();
            for (i, option) in options.iter().enumerate() {
                let position = order.iter().position(|key| key == &option["id"]);
                right += usize::from(position == Some(i));
                steps.push(json!({
                    "id": option["id"], "text": option["text"],
                    "note": option["feedback"], "yourPosition": position.map_or(0, |p| p+1)
                }));
            }
            let solution: Vec<_> = options.iter().filter_map(|o| o["text"].as_str()).collect();
            json!({"correct":order.len()==steps.len() && right==steps.len(),"correctAnswer":solution.join(" → "),"chosenFeedback":null,
                "score":right as f64 / steps.len().max(1) as f64,"detail":{"kind":"order","rightPositions":right,"steps":steps}})
        }
        Some("cloze") => {
            let accepted = &payload["accepted_answers"];
            let candidates = db.query("SELECT normalize($1::text, NFD) AS submitted, normalize(value, NFD) AS expected FROM jsonb_array_elements_text($2::jsonb)")
                .bind(answer["text"].as_str().unwrap_or_default())
                .bind(accepted.to_string()).select_as::<(String,String)>().await?;
            let correct = candidates
                .iter()
                .any(|(given, want)| matches_cloze(given, want));
            json!({"correct":correct,"correctAnswer":array(accepted).first().unwrap_or(&payload["model_answer"]),"chosenFeedback":null})
        }
        _ => json!({"correct":false,"correctAnswer":payload["model_answer"],"chosenFeedback":null}),
    };
    Ok(grade)
}

pub(crate) fn answer_state(correct: bool, detail: &Value, confidence: &str) -> &'static str {
    match (correct, confidence) {
        (true, "sure") => "A",
        (true, _) => "B",
        (false, _)
            if detail["kind"] == "multi" && detail["found"].as_u64().unwrap_or_default() > 0 =>
        {
            "P"
        }
        (false, "sure") => "D",
        (false, _) => "C",
    }
}
