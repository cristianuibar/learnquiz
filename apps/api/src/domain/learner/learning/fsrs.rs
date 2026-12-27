use serde_json::Value;

const DAY: i64 = 86_400_000;
const DECAY: f64 = -0.1542;
const REVIEW: i32 = 2;
const RELEARNING: i32 = 3;

pub(crate) struct Schedule {
    pub due: i64,
    pub stability: f64,
    pub difficulty: f64,
    pub state: i32,
    pub reps: i32,
    pub lapses: i32,
    pub scheduled_days: f64,
    pub retrievability_before: f64,
}

pub(crate) fn rating_for(correct: bool, confidence: &str) -> i32 {
    if !correct {
        1
    } else if confidence == "guess" {
        2
    } else {
        3
    }
}

fn round8(n: f64) -> f64 {
    (n * 1e8 + 0.5).floor() / 1e8
}

fn factor() -> f64 {
    0.9_f64.powf(1.0 / DECAY) - 1.0
}

fn forgetting_curve(days: i64, stability: f64) -> f64 {
    round8((1.0 + round8(factor()) * days as f64 / stability).powf(DECAY))
}

pub(crate) fn retrievability(row: &Value, now: i64) -> f64 {
    match (row["last_review"].as_i64(), row["stability"].as_f64()) {
        (Some(last), Some(s)) if s > 0.0 && row["state"] != 0 => {
            forgetting_curve((now - last).max(0) / DAY, s)
        }
        _ => 0.0,
    }
}

fn initial_difficulty(grade: i32) -> f64 {
    round8(6.4133 - ((grade - 1) as f64 * 0.8334).exp() + 1.0)
}

fn next_stability(s: f64, d: f64, days: i64, grade: i32) -> f64 {
    let next = if days == 0 {
        let scale = s.powf(-0.0658) * (0.5425 * ((grade - 3) as f64 + 0.0912)).exp();
        s * if grade >= 2 { scale.max(1.0) } else { scale }
    } else {
        let forgotten = 1.0 - forgetting_curve(days, s);
        if grade == 1 {
            let after_lapse = 1.4835
                * d.powf(-0.0614)
                * ((s + 1.0).powf(0.2629) - 1.0)
                * (forgotten * 1.6483).exp();
            after_lapse.min(s / (0.5425_f64 * 0.0912).exp())
        } else {
            let penalty = if grade == 2 { 0.6014 } else { 1.0 };
            s * (1.0
                + 1.8722_f64.exp()
                    * (11.0 - d)
                    * s.powf(-0.1666)
                    * ((forgotten * 0.796).exp() - 1.0)
                    * penalty)
        }
    };
    round8(next.clamp(0.001, 36500.0))
}

fn interval(s: f64) -> f64 {
    (s / round8(factor()) * factor()).round().clamp(1.0, 90.0)
}

pub(crate) fn review(row: &Value, correct: bool, confidence: &str, now: i64) -> Schedule {
    let grade = rating_for(correct, confidence);
    let state = row["state"].as_i64().unwrap_or_default() as i32;
    let s = row["stability"].as_f64().unwrap_or_default();
    let d = row["difficulty"].as_f64().unwrap_or_default();
    let last = row["last_review"].as_i64().unwrap_or(now);
    let days = (now.div_euclid(DAY) - last.div_euclid(DAY)).max(0);
    let (stability, difficulty) = if state == 0 {
        (
            [0.212, 1.2931, 2.3065][grade as usize - 1],
            initial_difficulty(grade),
        )
    } else {
        let change = round8(-3.0194 * (grade - 3) as f64 * (10.0 - d) / 9.0);
        let difficulty = round8(0.001 * initial_difficulty(4) + 0.999 * (d + change));
        (
            next_stability(s, d, days, grade),
            difficulty.clamp(1.0, 10.0),
        )
    };
    let (next_state, seconds) = match (state, grade) {
        (REVIEW | RELEARNING, 1) => (RELEARNING, 600),
        (RELEARNING, 2) => (RELEARNING, 900),
        (REVIEW | RELEARNING, _) => (REVIEW, 0),
        (_, 1) => (1, 60),
        (_, 2) => (1, 330),
        _ => (1, 600),
    };
    let scheduled_days = if next_state != REVIEW {
        0.0
    } else if state == REVIEW && grade == 3 {
        let hard = interval(next_stability(s, d, days, 2));
        interval(stability).max(hard + 1.0).min(90.0)
    } else {
        interval(stability)
    };
    Schedule {
        due: now + seconds * 1000 + scheduled_days as i64 * DAY,
        stability,
        difficulty,
        state: next_state,
        reps: row["reps"].as_i64().unwrap_or_default() as i32 + 1,
        lapses: row["lapses"].as_i64().unwrap_or_default() as i32
            + i32::from(state == REVIEW && grade == 1),
        scheduled_days,
        retrievability_before: retrievability(row, now),
    }
}
