//! 파산 시 명부 확인과 배분에 걸리는 시간.

use crate::cost::{median, setup};
use crate::save;
use serde::Serialize;
use settle_core::payout::*;
use settle_core::tree::Scheme;
use std::time::Instant;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    sellers: usize,
    open_sec: f64,
    verify_sec: f64,
    allocate_sec: f64,
    fund_share: f64,
    paid_equals_fund: bool,
}

pub fn run(quick: bool) {
    let sizes: &[u8] = if quick { &[12] } else { &[14, 17, 20] };
    let mut rows = vec![];
    for &log_n in sizes {
        let (t, _) = setup(Scheme::Group { dummy: 0.0 }, log_n);
        let snap = t.latest().unwrap();
        let s = Instant::now();
        let items = open_all(&t, snap);
        let open_sec = s.elapsed().as_secs_f64();
        let (mut v, mut a, mut ok) = (vec![], vec![], true);
        let fund = (snap.node.v as u128 * 60 / 100) as u64;
        for _ in 0..3 {
            let s = Instant::now();
            let claims = verify_opening(&snap.root, &items).unwrap();
            v.push(s.elapsed().as_secs_f64());
            let s = Instant::now();
            let paid = allocate(&claims, fund);
            a.push(s.elapsed().as_secs_f64());
            ok &= paid.iter().sum::<u64>() == fund;
        }
        rows.push(Row { sellers: 1 << log_n, open_sec, verify_sec: median(&v), allocate_sec: median(&a), fund_share: 0.6, paid_equals_fund: ok });
        println!("{}", serde_json::to_string(rows.last().unwrap()).unwrap());
    }
    save("payout", quick, rows);
}
