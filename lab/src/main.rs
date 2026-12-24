//! 비교 실험. 결과는 results/*.json으로 남고 문서의 수치는 모두 여기서 가져온다.
//!   settle-lab cost | proof | leak | detect | window | payout   [--quick]

mod cost;
mod detect;
mod leak;
mod payout;
mod window;

use serde::Serialize;
use std::fs;

pub const KEY: [u8; 32] = [42; 32];

pub fn save<T: Serialize>(name: &str, quick: bool, body: T) {
    // 빠른 점검 결과가 본 실험 결과를 덮어쓰지 않게 따로 둔다.
    let dir = if quick { "results/quick" } else { "results" };
    fs::create_dir_all(dir).unwrap();
    let out = serde_json::json!({
        "experiment": name,
        "machine": { "cpu": cpu(), "threads": rayon::current_num_threads() },
        "data": body,
    });
    fs::write(format!("{dir}/{name}.json"), serde_json::to_string_pretty(&out).unwrap() + "\n").unwrap();
    println!("{dir}/{name}.json 저장");
}

fn cpu() -> String {
    fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| s.lines().find(|l| l.starts_with("model name")).map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string()))
        .unwrap_or_else(|| "unknown".into())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quick = args.iter().any(|a| a == "--quick");
    match args.first().map(String::as_str) {
        Some("cost") => cost::updates(quick),
        Some("proof") => cost::proofs(quick),
        Some("leak") => leak::run(quick),
        Some("detect") => detect::run(quick),
        Some("window") => window::run(quick),
        Some("payout") => payout::run(quick),
        _ => {
            eprintln!("사용법: settle-lab cost|proof|leak|detect|window|payout [--quick]");
            std::process::exit(2);
        }
    }
}
