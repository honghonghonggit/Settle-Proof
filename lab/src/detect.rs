//! 누락 탐지. 같은 검사 횟수라도 "언제, 어느 회차를" 보느냐에 따라 잡히는 정도가 다르다.
//!
//! PG는 한 회차에만 몇 명을 장부에서 빼고 다음 회차에 되돌려 놓는다. 검사하면 반드시 드러난다는 것은
//! core/tests에서 확인했으므로 여기서는 "검사했는가"만 센다.

use crate::save;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha20Rng;
use rayon::prelude::*;
use serde::Serialize;

const SELLERS: usize = 10_000;
/// PG가 누가 검사하는지 지켜본 회차 수, 그리고 조작 뒤 판매자가 앱을 열 수 있는 회차 수.
const WATCH: usize = 30;
const AFTER: usize = 30;
/// 앱을 아예 열지 않는 판매자 비율.
const NEVER: f64 = 0.3;

#[derive(Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum Policy {
    /// 정해진 사람만 매 회차 검사.
    FixedPeople,
    /// 앱을 연 날의 회차만 검사.
    TodayOnly,
    /// 앱을 열면 밀린 회차까지 모두 검사.
    CatchUp,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    policy: Policy,
    /// true면 PG가 그동안 검사 기록이 가장 적은 판매자만 골라 뺀다.
    pg_picks_quiet_sellers: bool,
    open_rate: f64,
    omitted: usize,
    detection_rate: f64,
    standard_error: f64,
}

fn once(policy: Policy, smart: bool, rate: f64, omitted: usize, rng: &mut ChaCha20Rng) -> bool {
    let p: Vec<f64> = (0..SELLERS)
        .map(|_| match policy {
            // 세 정책의 하루 평균 검사 인원을 똑같이 맞춘다.
            Policy::FixedPeople => rng.gen_bool(rate) as u8 as f64,
            _ => if rng.gen_bool(NEVER) { 0.0 } else { rate / (1.0 - NEVER) },
        })
        .collect();
    let mut order: Vec<usize> = (0..SELLERS).collect();
    order.shuffle(rng);
    if smart {
        let seen: Vec<usize> = p.iter().map(|&x| (0..WATCH).filter(|_| rng.gen_bool(x)).count()).collect();
        order.sort_by_key(|&i| seen[i]);
    }
    order[..omitted].iter().any(|&i| match policy {
        Policy::CatchUp => (0..=AFTER).any(|_| rng.gen_bool(p[i])),
        _ => rng.gen_bool(p[i]),
    })
}

pub fn run(quick: bool) {
    let trials = if quick { 200 } else { 4000 };
    let mut rows = vec![];
    for policy in [Policy::FixedPeople, Policy::TodayOnly, Policy::CatchUp] {
        for smart in [false, true] {
            for rate in [0.01, 0.05] {
                for omitted in [1, 10, 100] {
                    let hit = (0..trials)
                        .into_par_iter()
                        .filter(|&t| once(policy, smart, rate, omitted, &mut ChaCha20Rng::seed_from_u64(t as u64)))
                        .count();
                    let d = hit as f64 / trials as f64;
                    rows.push(Row {
                        policy, pg_picks_quiet_sellers: smart, open_rate: rate, omitted,
                        detection_rate: d, standard_error: (d * (1.0 - d) / trials as f64).sqrt(),
                    });
                    println!("{}", serde_json::to_string(rows.last().unwrap()).unwrap());
                }
            }
        }
    }
    save("detect", quick, serde_json::json!({
        "sellers": SELLERS, "watchEpochs": WATCH, "afterEpochs": AFTER, "neverOpen": NEVER, "trials": trials, "rows": rows,
    }));
}
