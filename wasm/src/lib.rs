//! 브라우저용 검증기. PG 서버가 "맞다"고 말해 주는 대신 판매자 브라우저가 직접 계산한다.

use serde::Deserialize;
use settle_core::judge::{judge, Case};
use settle_core::proof::{verify_solvency, Root, SolvencyProof};
use settle_core::signed::{root_canonical, verify_sig, Custody, SignedReceipt};
use wasm_bindgen::prelude::*;

fn out(v: impl serde::Serialize) -> String {
    serde_json::to_string(&v).unwrap()
}

/// 포함 증명 검사와 분쟁 판정. 입력은 증거 파일과 같은 JSON.
#[wasm_bindgen]
pub fn judge_case(case_json: &str) -> String {
    match serde_json::from_str::<Case>(case_json) {
        Ok(c) => out(judge(&c)),
        Err(e) => out(serde_json::json!({
            "outcome": "invalidEvidence", "code": "FORMAT", "reason": format!("증거 형식 오류: {e}"), "shortfall": null
        })),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpochCheck {
    pg: String,
    pg_key: String,
    bank_key: String,
    required_ratio: u8,
    root: Root,
    root_sig: String,
    custody: Custody,
    custody_sig: String,
    solvency: Option<SolvencyProof>,
}

/// 회차 공개 정보 검사: PG의 루트 서명, 은행 확인서 서명, 예치 비율.
#[wasm_bindgen]
pub fn check_epoch(json: &str) -> String {
    let fail = |code: &str, reason: String| out(serde_json::json!({ "ok": false, "code": code, "reason": reason }));
    let c: EpochCheck = match serde_json::from_str(json) {
        Ok(c) => c,
        Err(e) => return fail("FORMAT", e.to_string()),
    };
    if !verify_sig(&c.pg_key, &root_canonical(&c.pg, &c.root), &c.root_sig) {
        return fail("ROOT_SIG", "루트에 결제대행사 서명이 없음".into());
    }
    if !verify_sig(&c.bank_key, &c.custody.canonical(), &c.custody_sig) {
        return fail("CUSTODY_SIG", "확인서에 은행 서명이 없음".into());
    }
    if c.custody.root_hash != c.root.hash || c.custody.epoch != c.root.epoch || c.custody.pg != c.pg {
        return fail("CUSTODY_CONTEXT", "은행이 확인한 장부와 다른 장부임".into());
    }
    let Some(p) = &c.solvency else {
        return fail("NO_SOLVENCY", format!("예치금이 의무 비율 {}% 이상이라는 증명을 내지 못함", c.required_ratio));
    };
    match verify_solvency(&c.root, c.custody.effective(), c.required_ratio, p) {
        Ok(()) => out(serde_json::json!({ "ok": true, "code": "OK", "reason": format!("예치금이 의무 비율 {}% 이상", c.required_ratio) })),
        Err(e) => fail("SOLVENCY", e.to_string()),
    }
}

/// 받은 영수증이 유효하고 앞 영수증과 이어지는지 바로 확인한다. 빈 문자열이면 정상.
#[wasm_bindgen]
pub fn check_receipt(receipt_json: &str, prev_json: Option<String>, pg_key: &str) -> String {
    let Ok(r) = serde_json::from_str::<SignedReceipt>(receipt_json) else { return "영수증 형식 오류".into() };
    if !verify_sig(pg_key, &r.receipt.canonical(), &r.sig) {
        return "결제대행사 서명이 맞지 않음".into();
    }
    let (seq, prev, balance) = match prev_json.map(|p| serde_json::from_str::<SignedReceipt>(&p)) {
        None => (0, [0u8; 32], 0),
        Some(Ok(p)) => (p.receipt.seq, p.receipt.hash(), p.receipt.balance),
        Some(Err(_)) => return "앞 영수증 형식 오류".into(),
    };
    if r.receipt.seq != seq + 1 || r.receipt.prev != prev {
        return "앞 영수증과 이어지지 않음".into();
    }
    if balance.checked_add(r.receipt.amount) != Some(r.receipt.balance) {
        return "잔액 계산이 맞지 않음".into();
    }
    String::new()
}

/// 파산 배분표에서 자기 줄을 찾는 열쇠.
#[wasm_bindgen]
pub fn payout_ticket(seller: &str, salt_hex: &str) -> String {
    let mut salt = [0u8; 32];
    if hex::decode_to_slice(salt_hex, &mut salt).is_err() {
        return String::new();
    }
    hex::encode(settle_core::signed::payout_ticket(seller, &salt))
}
