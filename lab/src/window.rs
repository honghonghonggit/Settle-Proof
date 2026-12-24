//! 검사 때만 돈을 넣는 꼼수와, 그것을 잡는 방법의 오경보.
//!
//! 30일치 은행 계좌 이체를 분 단위로 만들고 네 가지 확인 방식을 똑같은 이체 내역에 적용한다.
//! 세 PG 모두 매일 판매자에게 지급하고, 매출이 들어오고, 가끔 남는 자기 몫을 찾아간다.
//!   honest    정직한 PG. 자기 몫을 잘못 찾았다가 되돌리는 실수를 드물게 한다.
//!   refill    확인이 끝나면 예치금 절반을 자기 계좌로 빼고, 다음 확인 직전에 되돌린다.
//!   disguised 같은 일을 하되 유령 가맹점 지급으로 빼고 매출 입금으로 되돌려 은행의 구분을 속인다.

use crate::save;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha20Rng;
use rayon::prelude::*;
use serde::Serialize;

const DAYS: usize = 30;
const DAY: usize = 24 * 60;
/// 확인 시각 앞뒤로 돈을 넣고 빼는 데 걸리는 시간(분).
const LEAD: usize = 5;
const RATIO: f64 = 0.6;
/// 정직한 PG도 하는 자기 몫 인출의 하루 확률과, 그것을 되돌리는 실수의 비율. 실제 통계가 아니라 가정이다.
const OWN_RATE: f64 = 1.0 / 3.0;
const MISTAKE: f64 = 0.05;
const CHECKS: [&str; 4] = ["announcedInstant", "randomInstant", "periodMinimum", "excludeReturned"];

#[derive(Clone, Copy, PartialEq)]
enum World { Honest, Refill, Disguised }

#[derive(Clone, Copy)]
enum Move {
    /// 판매자 정산금의 이 비율을 지급.
    Pay(f64),
    Sale(f64),
    /// 의무 비율을 넘는 몫의 이 비율을 PG 자기 계좌로.
    TakeOwn(f64),
    ReturnOwn,
    /// 예치금 절반을 빼고 되돌리기.
    Drain,
    Refill,
}

/// 30일치 이체 (시각, 내용). 같은 난수면 세 PG의 평소 영업은 똑같다.
fn moves(world: World, interval: usize, rng: &mut ChaCha20Rng) -> Vec<(usize, Move)> {
    let mut out = vec![];
    for d in 0..DAYS {
        let at = |h: usize, m: usize| d * DAY + h * 60 + m;
        out.push((at(8, 30), Move::Pay(rng.gen_range(0.1..0.45))));
        for h in 10..22 {
            out.push((at(h, 20), Move::Sale(rng.gen_range(1.0..5.0))));
        }
        let (own, share, mistake) = (rng.gen_bool(OWN_RATE), rng.gen(), rng.gen_bool(MISTAKE));
        if own {
            out.push((at(9, 30), Move::TakeOwn(share)));
            if mistake {
                out.push((at(17, 30), Move::ReturnOwn));
            }
        }
    }
    if world != World::Honest {
        for k in 0..DAYS * DAY / interval {
            out.push((k * interval + LEAD, Move::Drain));
            out.push(((k + 1) * interval - LEAD, Move::Refill));
        }
    }
    out.sort_by_key(|m| m.0);
    out
}

/// 확인 방식별로 경보가 울린 날.
fn alarms(world: World, interval: usize, seed: u64) -> [[bool; DAYS]; 4] {
    let mut rng = ChaCha20Rng::seed_from_u64(seed);
    // PG마다 의무 비율보다 0~20%p 더 맡긴다.
    let kept = RATIO + rng.gen_range(0.0..0.2);
    let list = moves(world, interval, &mut rng);
    let mut spot = ChaCha20Rng::seed_from_u64(!seed);

    let (mut owed, mut bal) = (100.0f64, 100.0 * kept);
    // 은행 서버(CustodyService)와 같은 계산: 자기 계좌로 나가 있는 돈과 구간 최고치.
    let (mut outstanding, mut peak) = (0.0f64, 0.0f64);
    let (mut taken, mut drained) = (0.0, 0.0);
    let mut out = [[false; DAYS]; 4];
    let mut next = 0;
    for k in 0..DAYS * DAY / interval {
        let (start, end) = (k * interval, (k + 1) * interval);
        let look = spot.gen_range(start..end);
        let (mut low, mut seen) = (bal, None);
        while next < list.len() && list[next].0 < end {
            let (at, m) = list[next];
            if at > look && seen.is_none() {
                seen = Some((bal, owed));
            }
            let mut own_out = 0.0;
            match m {
                Move::Pay(x) => { bal -= (bal + drained) * x; owed *= 1.0 - x; }
                Move::Sale(x) => { owed += x; bal += x * kept; }
                Move::TakeOwn(x) => { taken = ((bal + drained - owed * RATIO) * x).max(0.0).min(bal); bal -= taken; own_out = taken; }
                Move::ReturnOwn => { bal += taken; own_out = -taken; }
                Move::Drain => { drained = bal / 2.0; bal -= drained; if world == World::Refill { own_out = drained; } }
                Move::Refill => { bal += drained; if world == World::Refill { own_out = -drained; } drained = 0.0; }
            }
            outstanding = (outstanding + own_out).max(0.0);
            peak = peak.max(outstanding);
            low = low.min(bal);
            next += 1;
        }
        let (sb, so) = seen.unwrap_or((bal, owed));
        let need = owed * RATIO - 1e-9;
        let hit = [bal < need, sb < so * RATIO - 1e-9, low < need, bal - (peak - outstanding) < need];
        for (c, h) in hit.into_iter().enumerate() {
            out[c][start / DAY] |= h;
        }
        peak = outstanding;
    }
    out
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    world: &'static str,
    check: &'static str,
    interval_min: usize,
    /// 30일 안에 한 번이라도 경보가 울린 비율.
    caught: f64,
    standard_error: f64,
    /// 경보가 울린 날의 비율.
    alarm_days: f64,
}

pub fn run(quick: bool) {
    let trials = if quick { 200 } else { 5000 };
    let mut rows = vec![];
    for (world, name) in [(World::Honest, "honest"), (World::Refill, "refill"), (World::Disguised, "disguised")] {
        for interval in [DAY, 60] {
            let all: Vec<_> = (0..trials as u64).into_par_iter().map(|s| alarms(world, interval, s)).collect();
            for (c, check) in CHECKS.into_iter().enumerate() {
                let d = all.iter().filter(|a| a[c].contains(&true)).count() as f64 / trials as f64;
                let days: usize = all.iter().map(|a| a[c].iter().filter(|x| **x).count()).sum();
                rows.push(Row {
                    world: name, check, interval_min: interval, caught: d,
                    standard_error: (d * (1.0 - d) / trials as f64).sqrt(),
                    alarm_days: days as f64 / (trials * DAYS) as f64,
                });
                println!("{}", serde_json::to_string(rows.last().unwrap()).unwrap());
            }
        }
    }
    save("window", quick, serde_json::json!({
        "days": DAYS, "leadMinutes": LEAD, "trials": trials, "ownRate": OWN_RATE, "mistakeRate": MISTAKE, "rows": rows,
    }));
}
