//! DAPOL+ 공개 구현과 이 프로젝트의 rebuild를 한 프로그램 안에서 같은 조건으로 잰다.

use dapol::*;
use settle_core::proof::verify_inclusion;
use settle_core::tree::{Config, Entry, Scheme, Tree};
use std::str::FromStr;
use std::time::Instant;

const REPS: usize = 5;
const SAMPLES: u64 = 30;

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}
fn timed<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let s = Instant::now();
    let r = f();
    (r, s.elapsed().as_secs_f64())
}
fn id(i: u64) -> String {
    format!("M{i:08}")
}
fn amount(i: u64) -> u64 {
    (i * 7919) % 50_000_000
}

fn theirs(n: u64, height: u8, threads: u8) -> (DapolTree, f64) {
    let entities = (0..n).map(|i| Entity { id: EntityId::from_str(&id(i)).unwrap(), liability: amount(i) }).collect();
    timed(|| {
        DapolTree::new(
            AccumulatorType::NdmSmt,
            Secret::from_str("master").unwrap(),
            Salt::from_str("salt_b").unwrap(),
            Salt::from_str("salt_s").unwrap(),
            // 2^64-1을 넣으면 DAPOL+ 0.4.0이 멈춘다. 2^40도 64비트 범위 증명을 쓴다.
            MaxLiability::from(1u64 << 40),
            MaxThreadCount::from(threads),
            Height::expect_from(height),
            entities,
        )
        .unwrap()
    })
}

fn ours(n: u64, height: u8) -> (Tree, f64) {
    let entries = (0..n).map(|i| Entry { seller: id(i), amount: amount(i), seq: 1, head: [0; 32] }).collect();
    let mut t = Tree::new(Config { height, group_level: 8, scheme: Scheme::Rebuild }, [7; 32]);
    let (_, s) = timed(|| t.close(1, 1, entries).unwrap());
    (t, s)
}

fn main() {
    let threads = std::thread::available_parallelism().unwrap().get() as u8;
    let mut build = vec![];
    for log_n in [12u8, 14, 17] {
        let (n, h) = (1u64 << log_n, log_n + 4);
        let d = median((0..REPS).map(|_| theirs(n, h, threads).1).collect());
        let o = median((0..REPS).map(|_| ours(n, h).1).collect());
        build.push(serde_json::json!({ "sellers": n, "height": h, "dapolSec": d, "oursSec": o }));
        println!("{}", build.last().unwrap());
    }

    // DAPOL+ 0.4.0은 묶는 개수가 2의 거듭제곱이 아니면 채움 커밋먼트를 검증에 넘기지 않아 정상 증명도 거절한다.
    // 그래서 증명 비용은 높이 16에서만 비교한다.
    let (n, h) = (1u64 << 12, 16);
    let (dt, _) = theirs(n, h, threads);
    let (ot, _) = ours(n, h);
    let root = &ot.latest().unwrap().root;
    let mut v: [Vec<f64>; 4] = Default::default();
    let (mut db, mut ob) = (0, 0);
    for i in 0..SAMPLES {
        let e = EntityId::from_str(&id(i * 7)).unwrap();
        let (p, s) = timed(|| dt.generate_inclusion_proof(&e).unwrap());
        v[0].push(s * 1e3);
        v[1].push(timed(|| p.verify(*dt.root_hash()).unwrap()).1 * 1e3);
        db = bincode::serialize(&p).unwrap().len();
        let (p, s) = timed(|| ot.prove(1, &id(i * 7)).unwrap());
        v[2].push(s * 1e3);
        v[3].push(timed(|| verify_inclusion(root, &p).unwrap()).1 * 1e3);
        ob = p.size();
    }
    let [dp, dv, op, ov] = v.map(median);
    let proof = serde_json::json!({
        "sellers": n, "height": h, "samples": SAMPLES,
        "dapol": { "proveMs": dp, "verifyMs": dv, "bytes": db },
        "ours": { "proveMs": op, "verifyMs": ov, "bytes": ob },
    });
    println!("{proof}");
    let out = serde_json::json!({ "experiment": "dapol", "version": "0.4.0", "threads": threads, "build": build, "proof": proof });
    std::fs::write("../../results/dapol.json", serde_json::to_string_pretty(&out).unwrap() + "\n").unwrap();
}
