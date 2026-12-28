//! The report: each leg's percentiles and the slow crossings.

use std::fmt::Write as _;

use crate::parent::Round;
use crate::{Settings, Shape, fail, frequency, ticks};

/// A leg of a round: its name, and its span in ticks.
type Leg = (&'static str, fn(&Round) -> i64);

/// Ticks as microseconds.
struct Scale(f64);

impl Scale {
    fn us(&self, ticks: i64) -> f64 {
        #[allow(clippy::cast_precision_loss, reason = "spans of at most seconds")]
        let ticks = ticks as f64;
        ticks / self.0
    }
}

/// Lists every crossing slower than `--slow-us`, with its start and end as
/// UTC times of day to the microsecond, as `verbatim-trace-waits` takes a
/// window. A tick is put on the system's clock through one pair of readings
/// taken together now, which places it within a few microseconds.
fn list_slow(settings: &Settings, rounds: &[Round], scale: &Scale) {
    let now_ticks = ticks();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_else(|_| fail("the system's clock is before 1970"));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "microseconds since 1970 fit in an i64"
    )]
    let now_us = now.as_micros() as i64;
    let clock = |at: i64| -> String {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a span of seconds in microseconds"
        )]
        let before = scale.us(now_ticks - at).round() as i64;
        let of_day = (now_us - before).rem_euclid(86_400_000_000);
        format!(
            "{:02}:{:02}:{:02}.{:06}",
            of_day / 3_600_000_000,
            of_day / 60_000_000 % 60,
            of_day / 1_000_000 % 60,
            of_day % 1_000_000
        )
    };
    #[expect(clippy::cast_precision_loss, reason = "a threshold of microseconds")]
    let slow = settings.slow_us as f64;
    let mut listed = 0;
    for (index, round) in rounds.iter().enumerate() {
        let legs = [
            ("tell", round.tell_write, round.tell_relay, round.tell_take),
            ("request", round.request_write, 0, round.request_read),
            (
                "answer",
                round.answer_write,
                round.answer_relay,
                round.answer_take,
            ),
        ];
        for (name, from, relayed, to) in legs {
            let took = scale.us(to - from);
            if took <= slow {
                continue;
            }
            if listed == 0 {
                println!("crossings slower than {} us:", settings.slow_us);
            }
            listed += 1;
            let relay = if relayed == 0 {
                String::new()
            } else {
                format!(", at the relay {}", clock(relayed))
            };
            println!(
                "round {} {name}: {took:.1} us, from {} to {}{relay}",
                settings.warmup + index,
                clock(from),
                clock(to),
            );
        }
    }
    if listed == 0 {
        println!("no crossing slower than {} us", settings.slow_us);
    }
}

fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an index within a sample of thousands"
    )]
    let at = ((sorted.len() - 1) as f64 * fraction).round() as usize;
    sorted[at]
}

pub(super) fn report(settings: &Settings, rounds: &[Round]) {
    #[allow(clippy::cast_precision_loss, reason = "the counter's frequency")]
    let scale = Scale(frequency() as f64 / 1_000_000.0);
    let mut legs: Vec<Leg> = vec![
        ("tell: child write to Core", |r| r.tell_take - r.tell_write),
        ("request: Core write to child", |r| {
            r.request_read - r.request_write
        }),
        ("answer: child write to Core", |r| {
            r.answer_take - r.answer_write
        }),
        ("Core's ask: request out to answer in", |r| {
            r.answer_take - r.request_write
        }),
        ("whole round: tell to answer in", |r| {
            r.answer_take - r.tell_made
        }),
    ];
    if settings.shape != Shape::Floor {
        legs.push(("tell, post: producer to child's I/O", |r| {
            r.tell_write - r.tell_made
        }));
    }
    if settings.shape == Shape::Relay {
        legs.extend::<[Leg; 4]>([
            ("tell, pipe: child write to relay", |r| {
                r.tell_relay - r.tell_write
            }),
            ("tell, post: relay to Core", |r| r.tell_take - r.tell_relay),
            ("answer, pipe: child write to relay", |r| {
                r.answer_relay - r.answer_write
            }),
            ("answer, post: relay to Core", |r| {
                r.answer_take - r.answer_relay
            }),
        ]);
    }
    println!(
        "shape {}, {} rounds after {} warm-up, {}-byte bodies, gaps {} to {} us, Core at {} priority, {}",
        settings.shape.name(),
        rounds.len(),
        settings.warmup,
        settings.bytes,
        settings.interval_us,
        settings.interval_us + settings.interval_us / 2,
        if settings.core_normal {
            "normal"
        } else {
            "highest"
        },
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
    );
    println!(
        "{:<40} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9}",
        "leg, microseconds", "min", "median", "p90", "p99", "p99.9", "max"
    );
    for (name, leg) in &legs {
        let mut sample: Vec<f64> = rounds.iter().map(|round| scale.us(leg(round))).collect();
        sample.sort_by(f64::total_cmp);
        println!(
            "{name:<40} {:>9.1} {:>9.1} {:>9.1} {:>9.1} {:>9.1} {:>9.1}",
            sample[0],
            percentile(&sample, 0.5),
            percentile(&sample, 0.9),
            percentile(&sample, 0.99),
            percentile(&sample, 0.999),
            sample[sample.len() - 1],
        );
    }
    list_slow(settings, rounds, &scale);
    if let Some(path) = &settings.csv {
        let mut text = String::from(
            "tell_made,tell_write,tell_relay,tell_take,request_write,request_read,answer_write,answer_relay,answer_take\n",
        );
        for round in rounds {
            let since = |at: i64| {
                if at == 0 {
                    String::new()
                } else {
                    format!("{:.2}", scale.us(at - round.tell_made))
                }
            };
            let _ = writeln!(
                text,
                "0,{},{},{},{},{},{},{},{}",
                since(round.tell_write),
                since(round.tell_relay),
                since(round.tell_take),
                since(round.request_write),
                since(round.request_read),
                since(round.answer_write),
                since(round.answer_relay),
                since(round.answer_take),
            );
        }
        std::fs::write(path, text)
            .unwrap_or_else(|error| fail(&format!("writing {path}: {error}")));
    }
}
