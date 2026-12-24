//! 증명 생성 서버. 장부(Java)가 회차마다 바뀐 판매자만 넘기면 트리를 갱신하고 증명을 만든다.
//!
//! 이 서버는 상태를 메모리에만 둔다. 난수를 모두 비밀키에서 뽑으므로 장부가 같은 입력을 같은 순서로
//! 다시 보내면 똑같은 루트가 나온다. 재시작하면 장부가 지난 회차를 다시 보내 복구한다.

use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use settle_core::payout::{allocate, open_all, verify_opening, Item};
use settle_core::proof::{prove_solvency, Root};
use settle_core::tree::{Config, Entry, Scheme, Tree, TreeError, UpdateStats};
use std::sync::{Arc, RwLock};
use std::time::Instant;

type Shared = Arc<RwLock<Tree>>;

struct ApiError(StatusCode, String);
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}
impl From<TreeError> for ApiError {
    fn from(e: TreeError) -> Self {
        let code = match e {
            TreeError::UnknownSeller(_) | TreeError::UnknownEpoch(_) => StatusCode::NOT_FOUND,
            _ => StatusCode::CONFLICT,
        };
        ApiError(code, e.to_string())
    }
}

/// 암호 계산은 수십 ms가 걸리므로 비동기 작업 스레드를 막지 않게 따로 돌린다.
async fn heavy<T: Send + 'static>(f: impl FnOnce() -> Result<T, ApiError> + Send + 'static) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CloseReq {
    epoch: u64,
    closed_at: u64,
    entries: Vec<Entry>,
}

#[derive(Serialize)]
struct CloseRes {
    root: Root,
    total: u64,
    stats: UpdateStats,
    millis: u128,
}

async fn close(State(t): State<Shared>, Json(q): Json<CloseReq>) -> Result<Json<CloseRes>, ApiError> {
    heavy(move || {
        let start = Instant::now();
        let mut tree = t.write().unwrap();
        let (root, stats) = tree.close(q.epoch, q.closed_at, q.entries)?;
        let total = tree.snapshot(q.epoch)?.node.v;
        Ok(Json(CloseRes { root, total, stats, millis: start.elapsed().as_millis() }))
    })
    .await
}

async fn latest(State(t): State<Shared>) -> Json<serde_json::Value> {
    let tree = t.read().unwrap();
    Json(serde_json::json!({ "epoch": tree.latest().map(|s| s.root.epoch), "sellers": tree.len() }))
}

/// 마감은 끝났는데 응답을 받지 못한 장부가 결과를 다시 물을 때 쓴다.
async fn root(State(t): State<Shared>, Path(epoch): Path<u64>) -> Result<Json<serde_json::Value>, ApiError> {
    let tree = t.read().unwrap();
    let s = tree.snapshot(epoch)?;
    Ok(Json(serde_json::json!({ "root": s.root, "total": s.node.v })))
}

#[derive(Deserialize)]
struct SellerQ {
    seller: String,
}

async fn proof(State(t): State<Shared>, Path(epoch): Path<u64>, Query(q): Query<SellerQ>) -> Result<Response, ApiError> {
    heavy(move || {
        let p = t.read().unwrap().prove(epoch, &q.seller)?;
        Ok(Json(p).into_response())
    })
    .await
}

#[derive(Deserialize)]
struct SolvencyQ {
    custody: u64,
    ratio: u8,
}

async fn solvency(State(t): State<Shared>, Path(epoch): Path<u64>, Query(q): Query<SolvencyQ>) -> Result<Response, ApiError> {
    heavy(move || {
        let tree = t.read().unwrap();
        let s = tree.snapshot(epoch)?;
        prove_solvency(&s.root, s.node.v, &s.node.r, q.custody, q.ratio)
            .map(|p| Json(p).into_response())
            .ok_or_else(|| ApiError(StatusCode::CONFLICT, "예치금이 의무 비율보다 적어 증명을 만들 수 없음".into()))
    })
    .await
}

async fn opening(State(t): State<Shared>, Path(epoch): Path<u64>) -> Result<Json<Vec<Item>>, ApiError> {
    heavy(move || {
        let tree = t.read().unwrap();
        Ok(Json(open_all(&tree, tree.snapshot(epoch)?)))
    })
    .await
}

#[derive(Deserialize)]
struct LiquidateReq {
    root: Root,
    items: Vec<Item>,
    fund: u64,
}

#[derive(Serialize)]
struct PayoutLine {
    ticket: String,
    seller: String,
    claim: u64,
    paid: u64,
}

/// 예치기관이 쓰는 기능. 트리 상태와 상관없이 넘겨받은 명부만 보고 계산한다.
async fn liquidate(Json(q): Json<LiquidateReq>) -> Result<Json<Vec<PayoutLine>>, ApiError> {
    heavy(move || {
        let claims = verify_opening(&q.root, &q.items).map_err(|e| ApiError(StatusCode::CONFLICT, e.to_string()))?;
        let paid = allocate(&claims, q.fund);
        Ok(Json(
            claims
                .into_iter()
                .zip(paid)
                .map(|(c, paid)| PayoutLine { ticket: hex::encode(c.ticket), seller: c.seller, claim: c.amount, paid })
                .collect(),
        ))
    })
    .await
}

fn env(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.into())
}

fn scheme() -> Scheme {
    match env("SCHEME", "rebuild").as_str() {
        "rebuild" => Scheme::Rebuild,
        "naive" => Scheme::Naive,
        "cover" => Scheme::Cover { batch: env("COVER_BATCH", "1000").parse().expect("COVER_BATCH") },
        "group" => Scheme::Group { dummy: env("GROUP_DUMMY", "0").parse().expect("GROUP_DUMMY") },
        s => panic!("모르는 SCHEME: {s}"),
    }
}

#[tokio::main]
async fn main() {
    let path = std::env::var("PROVER_KEY_FILE").expect("PROVER_KEY_FILE에 비밀키 파일 경로가 필요함");
    let mut key = [0u8; 32];
    let text = std::fs::read_to_string(&path).expect("비밀키 파일 읽기");
    hex::decode_to_slice(text.trim(), &mut key).expect("비밀키는 16진수 64자");
    let cfg = Config {
        height: env("HEIGHT", "16").parse().expect("HEIGHT"),
        group_level: env("GROUP_LEVEL", "8").parse().expect("GROUP_LEVEL"),
        scheme: scheme(),
    };
    let app = Router::new()
        .route("/epochs", post(close))
        .route("/epochs/latest", get(latest))
        .route("/epochs/{epoch}/root", get(root))
        .route("/epochs/{epoch}/proof", get(proof))
        .route("/epochs/{epoch}/solvency", get(solvency))
        .route("/epochs/{epoch}/opening", get(opening))
        .route("/liquidate", post(liquidate))
        .layer(DefaultBodyLimit::max(1 << 30))
        .with_state(Arc::new(RwLock::new(Tree::new(cfg, key))));
    let addr = env("PROVER_ADDR", "127.0.0.1:8470");
    let l = tokio::net::TcpListener::bind(&addr).await.expect("포트 열기");
    println!("증명 서버 {addr} {cfg:?}");
    axum::serve(l, app)
        .with_graceful_shutdown(async { tokio::signal::ctrl_c().await.unwrap_or(()) })
        .await
        .unwrap();
}
