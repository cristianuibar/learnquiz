mod fsrs;
mod grade;

use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub(super) use fsrs::{rating_for, retrievability, review};
pub(super) use grade::{answer_state, grade_answer, shuffle};

pub(super) const MASTERY: f64 = 0.95;

pub(super) fn update(p: f64, correct: bool, payload: &Value, confidence: &str) -> f64 {
    let guess = if confidence == "guess" {
        0.6
    } else if payload["format"] != "mcq" {
        0.05
    } else if payload["options"]
        .as_array()
        .is_some_and(|options| options.len() == 3)
    {
        0.33
    } else {
        0.25
    };
    let (known, unknown) = if correct {
        (0.9, guess)
    } else {
        (0.1, 1.0 - guess)
    };
    let seen = p * known / (p * known + (1.0 - p) * unknown);
    seen + (1.0 - seen) * 0.15
}

pub(super) fn placement_prior(order: usize, count: usize, level: i32) -> f64 {
    let band = 1 + (4.0 * order as f64 / count.saturating_sub(1).max(1) as f64).round() as i32;
    match band.cmp(&level) {
        std::cmp::Ordering::Less => 0.6,
        std::cmp::Ordering::Equal => 0.3,
        std::cmp::Ordering::Greater => 0.15,
    }
}

pub(super) fn next_level(level: f64, correct: bool, confidence: &str) -> f64 {
    let step = if confidence == "sure" { 1.0 } else { 0.5 };
    (if correct { level + step } else { level - step }).clamp(1.0, 5.0)
}

fn last_four(log: &[Value]) -> impl Iterator<Item = f64> + Clone {
    log.iter()
        .rev()
        .take(4)
        .filter_map(|entry| entry["level"].as_f64())
}

pub(super) fn should_stop(log: &[Value]) -> bool {
    let levels = last_four(log);
    log.len() >= 12
        || (log.len() >= 8
            && levels.clone().fold(1.0, f64::max) - levels.fold(5.0, f64::min) <= 1.0)
}

pub(super) fn level_result(log: &[Value]) -> i32 {
    if log.is_empty() {
        return 3;
    }
    let mean = last_four(log).sum::<f64>() / log.len().min(4) as f64;
    (mean - 0.5).ceil().clamp(1.0, 5.0) as i32
}

fn id(item: &Value) -> &str {
    item["id"].as_str().unwrap_or_default()
}

fn concept(item: &Value) -> &str {
    item["conceptId"].as_str().unwrap_or_default()
}

fn distance(item: &Value, target: f64) -> f64 {
    (item["difficulty"].as_f64().unwrap_or_default() - target).abs()
}

pub(super) fn pick_next(level: f64, pool: &[Value], asked: &[String]) -> Option<String> {
    let previous: Vec<_> = asked
        .iter()
        .rev()
        .filter_map(|key| pool.iter().find(|item| id(item) == key))
        .map(concept)
        .collect();
    let recent = &previous[..previous.len().min(2)];
    let rank = |item: &Value| {
        (
            recent.contains(&concept(item)),
            distance(item, level),
            previous.iter().filter(|&&c| c == concept(item)).count(),
        )
    };
    pool.iter()
        .filter(|item| !asked.iter().any(|key| key == id(item)))
        .min_by(|a, b| {
            rank(a)
                .partial_cmp(&rank(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|item| id(item).to_owned())
}

pub(super) fn compose_session(
    due: &[Value],
    frontier: &[Value],
    closers: &[Value],
    target: i32,
    basics: &HashMap<String, usize>,
) -> Vec<String> {
    let rank = |c: &str| basics.get(c).copied().unwrap_or(usize::MAX);
    let mut due: Vec<_> = due.iter().collect();
    due.sort_by(|a, b| {
        rank(concept(a))
            .cmp(&rank(concept(b)))
            .then_with(|| (b["confidentError"] == true).cmp(&(a["confidentError"] == true)))
            .then_with(|| {
                a["retrievability"]
                    .as_f64()
                    .unwrap_or_default()
                    .total_cmp(&b["retrievability"].as_f64().unwrap_or_default())
            })
    });
    let mut queue: Vec<_> = due
        .into_iter()
        .take(8)
        .map(|d| (id(d), concept(d)))
        .collect();
    let mut picked: HashSet<_> = queue.iter().map(|&(key, _)| key).collect();
    let mut concepts: Vec<_> = frontier.iter().collect();
    if basics.is_empty() {
        concepts.sort_by(|a, b| {
            a["unitOrder"]
                .as_i64()
                .cmp(&b["unitOrder"].as_i64())
                .then_with(|| {
                    a["pKnown"]
                        .as_f64()
                        .unwrap_or_default()
                        .total_cmp(&b["pKnown"].as_f64().unwrap_or_default())
                })
        });
    }
    let mut spare = Vec::new();
    let mut covered = 0;
    for c in concepts {
        let items: Vec<_> = c["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| !picked.contains(id(i)))
            .collect();
        if covered < 8 {
            let mut nearest = items.clone();
            nearest
                .sort_by(|a, b| distance(a, target as f64).total_cmp(&distance(b, target as f64)));
            for item in nearest.into_iter().take(2) {
                picked.insert(id(item));
                queue.push((id(item), concept(c)));
                covered += 1;
            }
        }
        spare.extend(
            items
                .into_iter()
                .filter(|i| !picked.contains(id(i)))
                .map(|i| (i, concept(c))),
        );
    }
    let easier = target as f64 - 1.0;
    spare.sort_by(|a, b| distance(a.0, easier).total_cmp(&distance(b.0, easier)));
    queue.extend(spare.into_iter().map(|(i, c)| (id(i), c)));
    if !basics.is_empty() {
        queue.sort_by_key(|&(_, c)| rank(c));
    }
    let closers = &closers[..closers.len().min(2)];
    queue.truncate(12 - closers.len());
    let mut out = Vec::new();
    let mut previous = None;
    while !queue.is_empty() {
        let index = queue
            .iter()
            .position(|&(_, c)| Some(c) != previous)
            .unwrap_or_default();
        let (key, c) = queue.remove(index);
        out.push(key.to_owned());
        previous = Some(c);
    }
    out.extend(closers.iter().map(|i| id(i).to_owned()));
    out
}
