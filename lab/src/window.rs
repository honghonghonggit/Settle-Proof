//! 검사 때만 돈을 넣는 꼼수와, 그것을 잡는 방법의 오경보.
//!
//! 1) 부정한 PG: 예치금을 빼 쓰다가 확인 시각 앞뒤로만 채운다. 확인 방식별로 돈이 비어 있던 시간과
//!    30일 안에 들킬 확률을 잰다.
//! 2) 정직한 PG: 매출이 들어오고 판매자에게 지급하는 평범한 30일. 같은 방식이 잘못 경보를 내는 날을 센다.

use crate::save;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha20Rng;
use serde::Serialize;

const DAYS: usize = 30;
const MIN: usize = DAYS * 24 * 60;
/// 돈을 넣고 빼는 데 앞뒤로 걸리는 시간(분).
const LEAD: usize = 5;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    check: &'static str,
    interval_min: usize,
    /// 돈이 비어 있던 시간의 비율.
    missing_share: f64,
    /// 30일 안에 한 번이라도 들킬 확률.
    caught: f64,
    standard_error: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Honest {
    check: &'static str,
    days: usize,
    false_alarm_share: f64,
}

/// 정직한 PG의 하루: 아침에 전날까지의 정산금을 지급하고, 낮 동안 매출이 들어온다.
/// 예치금은 늘 정산금의 60% 이상으로 유지한다.
fn honest(trials: usize) -> Vec<Honest> {
    let mut rng = ChaCha20Rng::seed_from_u64(9);
    let (mut min_alarm, mut ret_alarm, mut days) = (0usize, 0usize, 0usize);
    for _ in 0..trials {
        let mut owed: f64 = 100.0;
        for _ in 0..DAYS {
            let paid = owed * rng.gen_range(0.2..0.8);
            let sales = 100.0 * rng.gen_range(0.2..0.8);
            // 낮은 지점은 지급 직후, 매출이 들어오기 전.
            let low = (owed - paid) * 0.6;
            owed = owed - paid + sales;
            let end = owed * 0.6;
            // 판매자 지급과 매출 입금은 은행이 상대 계좌로 구분하므로 되돌린 돈은 0.
            let returned = 0.0;
            min_alarm += (low < owed * 0.6) as usize;
            ret_alarm += (end - returned < owed * 0.6) as usize;
            days += 1;
        }
    }
    [("announcedInstant", 0), ("periodMinimum", min_alarm), ("excludeReturned", ret_alarm)]
        .map(|(check, n)| Honest { check, days, false_alarm_share: n as f64 / days as f64 })
        .into()
}

pub fn run(quick: bool) {
    let trials = if quick { 200 } else { 5000 };
    let mut rows = vec![];
    for interval in [24 * 60, 60, 10] {
        // 예고된 시각의 순간 잔액: 그 시각 앞뒤로만 채운다.
        let filled = |m: usize| {
            let r = m % interval;
            r <= LEAD || r >= interval - LEAD
        };
        let missing = (0..MIN).filter(|&m| !filled(m)).count() as f64 / MIN as f64;
        rows.push(Row { check: "announcedInstant", interval_min: interval, missing_share: missing, caught: 0.0, standard_error: 0.0 });

        // 같은 횟수를 예고 없이 아무 때나 확인. PG는 여전히 정해진 마감 시각에만 채운다.
        let mut rng = ChaCha20Rng::seed_from_u64(5);
        let checks = MIN / interval;
        let hit = (0..trials).filter(|_| (0..checks).any(|_| !filled(rng.gen_range(0..MIN)))).count();
        let d = hit as f64 / trials as f64;
        rows.push(Row { check: "randomInstant", interval_min: interval, missing_share: missing, caught: d, standard_error: (d * (1.0 - d) / trials as f64).sqrt() });

        // 구간 최저 잔액, 뺐다가 되돌린 돈 제외: 구간 안에 1분이라도 비면 둘 다 드러난다.
        let caught = (0..MIN / interval).any(|k| (k * interval..(k + 1) * interval).any(|m| !filled(m)));
        for check in ["periodMinimum", "excludeReturned"] {
            rows.push(Row { check, interval_min: interval, missing_share: missing, caught: caught as u8 as f64, standard_error: 0.0 });
        }
    }
    for r in &rows {
        println!("{}", serde_json::to_string(r).unwrap());
    }
    save("window", quick, serde_json::json!({ "days": DAYS, "leadMinutes": LEAD, "trials": trials, "rows": rows, "honest": honest(trials) }));
}
