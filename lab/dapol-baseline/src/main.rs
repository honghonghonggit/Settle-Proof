use dapol::*;
use std::str::FromStr;
use std::time::Instant;

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn main() {
    let threads = std::thread::available_parallelism().unwrap().get() as u8;
    let mut rows = vec![];
    for log_n in [14u8, 17] {
        let n = 1u64 << log_n;
        let build = || {
            let entities = (0..n)
                .map(|i| Entity { id: EntityId::from_str(&format!("M{i:08}")).unwrap(), liability: (i * 7919) % 50_000_000 })
                .collect();
            let s = Instant::now();
            let t = DapolTree::new(
                AccumulatorType::NdmSmt,
                Secret::from_str("master").unwrap(),
                Salt::from_str("salt_b").unwrap(),
                Salt::from_str("salt_s").unwrap(),
                MaxLiability::from(u64::MAX),
                MaxThreadCount::from(threads),
                Height::expect_from(log_n + 4),
                entities,
            )
            .unwrap();
            (t, s.elapsed().as_secs_f64())
        };
        let mut secs = vec![];
        let mut tree = None;
        for _ in 0..5 {
            drop(tree.take());
            let (t, s) = build();
            secs.push(s);
            tree = Some(t);
        }
        let t = tree.unwrap();
        let (mut p, mut v, mut bytes) = (vec![], vec![], 0);
        for i in 0..30 {
            let id = EntityId::from_str(&format!("M{:08}", i * 7)).unwrap();
            let s = Instant::now();
            let proof = t.generate_inclusion_proof(&id).unwrap();
            p.push(s.elapsed().as_secs_f64() * 1e3);
            let s = Instant::now();
            proof.verify(*t.root_hash()).unwrap();
            v.push(s.elapsed().as_secs_f64() * 1e3);
            bytes = bincode::serialize(&proof).map(|b| b.len()).unwrap_or(0);
        }
        let row = serde_json::json!({
            "sellers": n, "height": log_n + 4, "buildSec": median(secs), "proveMs": median(p), "verifyMs": median(v), "proofBytes": bytes,
        });
        println!("{row}");
        rows.push(row);
    }
    let out = serde_json::json!({ "experiment": "dapol", "version": "0.4.0", "threads": threads, "data": rows });
    std::fs::write("../../results/dapol.json", serde_json::to_string_pretty(&out).unwrap() + "\n").unwrap();
}
