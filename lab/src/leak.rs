//! 활동 노출 공격. 판매자로 가입한 공격자가 자기 증명에 딸려 오는 형제 노드만 보고
//! 특정 가게가 언제 장사했는지 알아낸다.
//!
//! 1단계(찾기): 공격자가 표적 가게에서 몇 회차 골라 물건을 산다. 산 회차마다 빠짐없이 바뀐 형제 중
//!   사지 않은 회차에 가장 덜 바뀐 것을 표적이 있는 자리로 본다. 평소 잘 안 바뀌는 노드일수록
//!   산 회차마다 우연히 바뀌었을 가능성이 낮기 때문이다. 관찰한 모든 회차를 쓰므로,
//!   찾기 회차만 쓰는 단순한 공격보다 강하다(처음 쓴 단순한 공격은 노출을 실제보다 낮게 쟀다).
//! 2단계(엿보기): 그 형제가 바뀐 회차를 "장사함", 그대로인 회차를 "쉼"으로 추측한다.
//!
//! 점수는 균형 정확도(장사한 날을 맞힌 비율과 쉰 날을 맞힌 비율의 평균). 50%면 찍는 것과 같다.

use crate::cost::{entry, GROUP_LEVEL, SLACK};
use crate::save;
use rand::seq::index::sample;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha20Rng;
use serde::Serialize;
use settle_core::tree::*;

const LINK: u32 = 24;
const SPY: u32 = 38;
// 한 판에 표적을 많이 두면 표적끼리 서로 헷갈려 공격이 실제보다 약하게 나온다.
const TARGETS: usize = 10;
const COLLUDERS: [usize; 3] = [1, 20, 200];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    world: &'static str,
    scheme: String,
    colluders: usize,
    colluder_share: f64,
    balanced_accuracy: f64,
    /// 반복(seed) 사이의 표준오차.
    standard_error: f64,
    /// 정확도 90% 이상으로 털린 표적의 비율.
    exposed_share: f64,
    /// 한 회차에 새로 만든 잎의 비율 = 비용.
    refreshed_share: f64,
}

struct Trial {
    acc: Vec<Vec<f64>>, // 공모자 수별, 표적별
    refreshed: f64,
}

/// 가게별 회차당 거래 확률. 표적은 모두 0.5.
fn activity(world: &str, rng: &mut ChaCha20Rng) -> f64 {
    match world {
        // 거래가 드문 시간대: 100곳 중 1곳만 거래
        "quiet" => 0.01,
        // 작은 가게가 많고 큰 가게가 섞임: 0.5%~90%를 로그 균등으로
        _ => (rng.gen_range(0.005f64.ln()..0.9f64.ln())).exp(),
    }
}

fn trial(world: &str, scheme: Scheme, log_n: u8, seed: u64) -> Trial {
    let n = 1usize << log_n;
    let mut rng = ChaCha20Rng::seed_from_u64(seed);
    let picks = sample(&mut rng, n, TARGETS + COLLUDERS[2]).into_vec();
    let (targets, attackers) = picks.split_at(TARGETS);
    let mut p: Vec<f64> = (0..n).map(|_| activity(world, &mut rng)).collect();
    targets.iter().for_each(|&t| p[t] = 0.5);

    let key = *rng.gen::<[u8; 32]>().as_slice().first_chunk::<32>().unwrap();
    let mut t = Tree::new(Config { height: log_n + SLACK, group_level: GROUP_LEVEL, scheme }, key);
    t.close(1, 1, (0..n).map(|i| entry(i, 1000, 1)).collect()).unwrap();

    let steps = (log_n + SLACK) as usize + 1;
    let total = LINK + SPY;
    // 비트 k = k번째 회차에 바뀌었는가(형제) / 장사했는가(표적) / 샀는가(구매)
    let mut seen = vec![0u64; attackers.len() * steps];
    let mut truth = vec![0u64; TARGETS];
    let mut bought = vec![0u64; TARGETS];
    let mut refreshed = 0;
    let view = |t: &Tree, ep: u64| -> Vec<Vec<[u8; 32]>> {
        attackers.iter().map(|&a| t.siblings(ep, a as u32).unwrap().iter().map(|s| s.c).collect()).collect()
    };
    let mut prev = view(&t, 1);
    for k in 0..total {
        let ep = k as u64 + 2;
        let mut act: Vec<bool> = p.iter().map(|x| rng.gen_bool(*x)).collect();
        for (j, &tg) in targets.iter().enumerate() {
            if k < LINK && rng.gen_bool(0.5) {
                bought[j] |= 1 << k;
                act[tg] = true;
            }
            truth[j] |= (act[tg] as u64) << k;
        }
        let ch = (0..n).filter(|&i| act[i]).map(|i| entry(i, 1000 + ep, ep)).collect();
        refreshed += t.close(ep, ep, ch).unwrap().1.refreshed_leaves;
        t.keep_last(1);
        let now = view(&t, ep);
        for (a, (x, y)) in prev.iter().zip(&now).enumerate() {
            for l in 0..x.len() {
                seen[a * steps + l] |= ((x[l] != y[l]) as u64) << k;
            }
        }
        prev = now;
    }

    let link_mask = (1u64 << LINK) - 1;
    let spy_mask = ((1u64 << total) - 1) & !link_mask;
    let acc = COLLUDERS
        .iter()
        .map(|&c| {
            (0..TARGETS)
                .map(|j| {
                    let guess = seen[..c * steps]
                        .iter()
                        .filter(|s| **s != 0 && *s & bought[j] == bought[j])
                        .min_by_key(|s| (*s & !bought[j]).count_ones());
                    let Some(g) = guess else { return 0.5 };
                    let (on, off) = (truth[j] & spy_mask, !truth[j] & spy_mask);
                    let tpr = (g & on).count_ones() as f64 / on.count_ones().max(1) as f64;
                    let tnr = (!g & off).count_ones() as f64 / off.count_ones().max(1) as f64;
                    (tpr + tnr) / 2.0
                })
                .collect()
        })
        .collect();
    Trial { acc, refreshed: refreshed as f64 / (total as usize * n) as f64 }
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

pub fn run(quick: bool) {
    let log_n = 11;
    let n = 1usize << log_n;
    let seeds = if quick { 4 } else { 24 };
    let schemes: Vec<(String, Scheme)> = vec![
        ("rebuild".into(), Scheme::Rebuild),
        ("naive".into(), Scheme::Naive),
        ("cover20%".into(), Scheme::Cover { batch: n / 5 }),
        ("cover50%".into(), Scheme::Cover { batch: n / 2 }),
        ("group".into(), Scheme::Group { dummy: 0.0 }),
        ("group+20%".into(), Scheme::Group { dummy: 0.2 }),
        ("group+50%".into(), Scheme::Group { dummy: 0.5 }),
    ];
    let mut rows = vec![];
    for world in ["quiet", "mixed"] {
        for (name, scheme) in &schemes {
            let ts: Vec<Trial> = (0..seeds).map(|s| trial(world, *scheme, log_n, 1000 + s)).collect();
            for (ci, &c) in COLLUDERS.iter().enumerate() {
                let per: Vec<f64> = ts.iter().map(|t| mean(&t.acc[ci])).collect();
                let m = mean(&per);
                let var = per.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (per.len() - 1) as f64;
                let all: Vec<f64> = ts.iter().flat_map(|t| t.acc[ci].iter().copied()).collect();
                rows.push(Row {
                    world,
                    scheme: name.clone(),
                    colluders: c,
                    colluder_share: c as f64 / n as f64,
                    balanced_accuracy: m,
                    standard_error: (var / per.len() as f64).sqrt(),
                    exposed_share: all.iter().filter(|a| **a >= 0.9).count() as f64 / all.len() as f64,
                    refreshed_share: mean(&ts.iter().map(|t| t.refreshed).collect::<Vec<_>>()),
                });
                let r = rows.last().unwrap();
                println!("{world:<6} {name:<10} 공모 {c:>3}  정확도 {:.3}±{:.3}  털림 {:.2}  비용 {:.2}", r.balanced_accuracy, r.standard_error, r.exposed_share, r.refreshed_share);
            }
        }
    }
    save("leak", quick, serde_json::json!({
        "sellers": n, "targets": TARGETS, "seeds": seeds, "linkEpochs": LINK, "spyEpochs": SPY, "rows": rows,
    }));
}
