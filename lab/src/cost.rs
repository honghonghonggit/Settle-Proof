//! 갱신 비용과 증명 비용.

use crate::{save, KEY};
use rand::seq::index::sample;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha20Rng;
use serde::Serialize;
use settle_core::proof::*;
use settle_core::tree::*;
use std::time::Instant;

/// 판매자 1명당 자리 16개, 묶음 하나에 판매자 약 16명.
pub const SLACK: u8 = 4;
pub const GROUP_LEVEL: u8 = 8;

pub fn schemes(batch: usize) -> Vec<Scheme> {
    vec![
        Scheme::Rebuild,
        Scheme::Naive,
        Scheme::Cover { batch },
        Scheme::Group { dummy: 0.0 },
        Scheme::Group { dummy: 0.2 },
    ]
}

pub fn entry(i: usize, amount: u64, seq: u64) -> Entry {
    Entry { seller: format!("M{i:08}"), amount, seq, head: [0; 32] }
}

pub fn setup(scheme: Scheme, log_n: u8) -> (Tree, f64) {
    let n = 1usize << log_n;
    let mut rng = ChaCha20Rng::seed_from_u64(1);
    let mut t = Tree::new(Config { height: log_n + SLACK, group_level: GROUP_LEVEL, scheme }, KEY);
    let entries = (0..n).map(|i| entry(i, rng.gen_range(0..50_000_000), 1)).collect();
    let s = Instant::now();
    t.close(1, 1, entries).unwrap();
    (t, s.elapsed().as_secs_f64())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    sellers: usize,
    active_rate: f64,
    scheme: String,
    first_build_sec: f64,
    update_sec: Vec<f64>,
    update_median_sec: f64,
    refreshed_leaves: usize,
    new_nodes: usize,
    /// 이 회차를 보관하는 데 더 드는 메모리(노드 구조체 크기 기준).
    snapshot_mb: f64,
}

pub fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    s[s.len() / 2]
}

pub fn updates(quick: bool) {
    let sizes: &[u8] = if quick { &[12, 14] } else { &[14, 17, 20] };
    let rates = [0.001, 0.01, 0.1];
    let reps = 5;
    let mut rows = vec![];
    for &log_n in sizes {
        let n = 1usize << log_n;
        for base in schemes(1) {
            let mut built: Option<(Tree, f64)> = None;
            for rate in rates {
                let k = (n as f64 * rate).round() as usize;
                // 섞는 방식은 전체의 20%까지 채운다. 묶음 갱신의 가짜 비율(20%)과 같은 몫이다.
                let scheme = match base {
                    Scheme::Cover { .. } => Scheme::Cover { batch: n / 5 },
                    s => s,
                };
                let (t, first) = built.get_or_insert_with(|| setup(scheme, log_n));
                let mut rng = ChaCha20Rng::seed_from_u64(7);
                let (mut secs, mut last) = (vec![], UpdateStats::default());
                for _ in 0..reps {
                    let ep = t.latest().unwrap().root.epoch + 1;
                    let ch = sample(&mut rng, n, k).into_iter().map(|i| entry(i, rng.gen_range(0..50_000_000), ep)).collect();
                    let s = Instant::now();
                    last = t.close(ep, ep, ch).unwrap().1;
                    secs.push(s.elapsed().as_secs_f64());
                    t.keep_last(1);
                }
                rows.push(Row {
                    sellers: n,
                    active_rate: rate,
                    scheme: scheme_label(scheme),
                    first_build_sec: *first,
                    update_median_sec: median(&secs),
                    update_sec: secs,
                    refreshed_leaves: last.refreshed_leaves,
                    new_nodes: last.new_nodes,
                    snapshot_mb: last.new_nodes as f64 * std::mem::size_of::<Node>() as f64 / 1e6,
                });
                let r = rows.last().unwrap();
                println!("{:>8} {:>5} {:<10} {:.3}s 잎 {} 노드 {}", n, rate, r.scheme, r.update_median_sec, r.refreshed_leaves, r.new_nodes);
            }
        }
    }
    save("cost", quick, rows);
}

/// 섞는 양이 판매자 수에 비례하므로 이름은 비율로 적는다.
pub fn scheme_label(s: Scheme) -> String {
    match s {
        Scheme::Cover { .. } => "cover20%".into(),
        s => s.name(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProofRow {
    sellers: usize,
    scheme: String,
    prove_ms: f64,
    verify_ms: f64,
    proof_bytes: usize,
    solvency_prove_ms: f64,
    solvency_verify_ms: f64,
    solvency_bytes: usize,
    samples: usize,
}

pub fn proofs(quick: bool) {
    let sizes: &[u8] = if quick { &[12] } else { &[14, 17, 20] };
    let samples = 30;
    let mut rows = vec![];
    for &log_n in sizes {
        // 경로 모양은 가림 노드가 있는지 없는지 둘뿐이다.
        for scheme in [Scheme::Naive, Scheme::Group { dummy: 0.0 }] {
            let (t, _) = setup(scheme, log_n);
            let s = t.latest().unwrap();
            let (mut p, mut v, mut bytes) = (vec![], vec![], 0);
            for i in 0..samples {
                let x = Instant::now();
                let proof = t.prove(1, &format!("M{:08}", i * 7)).unwrap();
                p.push(x.elapsed().as_secs_f64() * 1e3);
                let x = Instant::now();
                verify_inclusion(&s.root, &proof).unwrap();
                v.push(x.elapsed().as_secs_f64() * 1e3);
                bytes = proof.size();
            }
            let (mut sp, mut sv, mut sb) = (vec![], vec![], 0);
            for _ in 0..samples {
                let x = Instant::now();
                let q = prove_solvency(&s.root, s.node.v, &s.node.r, s.node.v, 60).unwrap();
                sp.push(x.elapsed().as_secs_f64() * 1e3);
                let x = Instant::now();
                verify_solvency(&s.root, s.node.v, 60, &q).unwrap();
                sv.push(x.elapsed().as_secs_f64() * 1e3);
                sb = q.range_proof.len();
            }
            rows.push(ProofRow {
                sellers: 1 << log_n,
                scheme: scheme.name(),
                prove_ms: median(&p),
                verify_ms: median(&v),
                proof_bytes: bytes,
                solvency_prove_ms: median(&sp),
                solvency_verify_ms: median(&sv),
                solvency_bytes: sb,
                samples: samples as usize,
            });
            println!("{}", serde_json::to_string(rows.last().unwrap()).unwrap());
        }
    }
    save("proof", quick, rows);
}
