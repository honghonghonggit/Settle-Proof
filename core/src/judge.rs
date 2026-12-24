//! 분쟁 판정. PG나 은행 서버에 묻지 않고, 서명된 증거만으로 누구 잘못인지 가린다.
//!
//! 암호화폐 거래소용 부채 증명에서 개인 금액 다툼은 풀기 어려운 문제로 남아 있다
//! (Generalized Proof of Liabilities 4.2절). 거래소는 내부 매매 내역에 대한 증거를 주지 않기 때문이다.
//! 정산금은 거래마다 서명된 영수증을 줄 수 있어서, 영수증과 증명의 금액을 맞대면 판정할 수 있다.

use crate::proof::{verify_inclusion, InclusionProof, Root};
use crate::signed::{proof_canonical, root_canonical, verify_sig, SignedReceipt};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Case {
    pub pg: String,
    pub pg_key: String,
    pub seller: String,
    pub root: Root,
    pub root_sig: String,
    /// PG가 보낸 증명 JSON 원문. 다시 직렬화하면 서명이 달라질 수 있어 글자 그대로 둔다.
    pub proof_json: String,
    pub proof_sig: String,
    pub receipts: Vec<SignedReceipt>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// 증명과 영수증이 맞음.
    Consistent,
    /// PG 잘못이 서명으로 입증됨.
    PgFault,
    /// 증거의 서명이나 주인이 맞지 않아 판정에 쓸 수 없음.
    InvalidEvidence,
    /// 판매자에게 없는 영수증이 반영됐다고 함. PG가 그 영수증을 내야 함.
    PgMustProduceReceipt,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Verdict {
    pub outcome: Outcome,
    pub code: &'static str,
    pub reason: String,
    /// 장부에서 빠진 금액(원). 알 수 있을 때만.
    pub shortfall: Option<i64>,
}

fn verdict(outcome: Outcome, code: &'static str, reason: impl Into<String>) -> Verdict {
    Verdict { outcome, code, reason: reason.into(), shortfall: None }
}

/// 1234567 -> "1,234,567원"
fn won(n: impl ToString) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out + "원"
}

pub fn judge(case: &Case) -> Verdict {
    use Outcome::*;
    if !verify_sig(&case.pg_key, &root_canonical(&case.pg, &case.root), &case.root_sig) {
        return verdict(InvalidEvidence, "ROOT_SIG", "루트에 PG 서명이 없음");
    }
    if !verify_sig(&case.pg_key, &proof_canonical(&case.pg, &case.proof_json), &case.proof_sig) {
        return verdict(InvalidEvidence, "PROOF_SIG", "증명에 PG 서명이 없음");
    }
    let mut rs: Vec<&SignedReceipt> = case.receipts.iter().collect();
    for r in &rs {
        if r.receipt.pg != case.pg || r.receipt.seller != case.seller {
            return verdict(InvalidEvidence, "RECEIPT_OWNER", "다른 판매자나 다른 PG의 영수증이 섞임");
        }
        if !verify_sig(&case.pg_key, &r.receipt.canonical(), &r.sig) {
            return verdict(InvalidEvidence, "RECEIPT_SIG", format!("{}번 영수증에 PG 서명이 없음", r.receipt.seq));
        }
    }
    rs.sort_by_key(|r| r.receipt.seq);

    // 여기부터는 모두 PG가 서명한 것이므로 어긋나면 PG 책임이다.
    let proof: InclusionProof = match serde_json::from_str(&case.proof_json) {
        Ok(p) => p,
        Err(_) => return verdict(PgFault, "BROKEN_PROOF", "PG가 서명한 증명의 형식이 깨져 있음"),
    };
    if proof.epoch != case.root.epoch || proof.seller != case.seller {
        // 다른 회차나 다른 판매자용으로 받은 증명을 붙인 경우라 PG 잘못으로 볼 수 없다.
        return verdict(InvalidEvidence, "PROOF_CONTEXT", "이 판매자의 이 회차 증명이 아님");
    }
    if let Err(e) = verify_inclusion(&case.root, &proof) {
        return verdict(PgFault, "BROKEN_PROOF", format!("PG가 서명한 증명이 검증되지 않음: {e}"));
    }
    for w in rs.windows(2) {
        let (a, b) = (&w[0].receipt, &w[1].receipt);
        if a.seq == b.seq && a != b {
            return verdict(PgFault, "FORKED_RECEIPT", format!("{}번 영수증이 서로 다르게 두 번 발급됨", a.seq));
        }
        if b.seq == a.seq + 1 && (b.prev != a.hash() || a.balance.checked_add(b.amount) != Some(b.balance)) {
            return verdict(PgFault, "BROKEN_CHAIN", format!("{}번 영수증이 앞 영수증과 이어지지 않음", b.seq));
        }
    }
    let last = rs.iter().rev().map(|r| &r.receipt).find(|r| r.at <= case.root.closed_at);
    let Some(last) = last else {
        return if proof.seq == 0 && proof.amount == 0 {
            verdict(Consistent, "NO_TRADES", "마감 전 거래가 없고 장부 금액도 0원")
        } else {
            verdict(PgMustProduceReceipt, "NEED_RECEIPT", format!("{}번 영수증을 PG가 내야 함", proof.seq))
        };
    };
    // 잔액이 음수면 판매자가 PG에 갚을 돈이라 PG의 정산 의무는 0원이다.
    let owed = last.balance.max(0);
    let short = owed - i64::try_from(proof.amount).unwrap_or(i64::MAX);
    if proof.seq > last.seq {
        return verdict(PgMustProduceReceipt, "NEED_RECEIPT", format!("장부는 {}번까지 반영했다고 하나 판매자는 {}번까지 받음", proof.seq, last.seq));
    }
    if proof.seq < last.seq {
        return Verdict {
            shortfall: Some(short),
            ..verdict(PgFault, "MISSING_TRADES", {
                let from = proof.seq + 1;
                let which = if from == last.seq { format!("{from}번") } else { format!("{from}~{}번", last.seq) };
                format!("마감 전에 발급된 {which} 거래가 장부에 없음")
            })
        };
    }
    if proof.head != last.hash() || short != 0 {
        return Verdict {
            shortfall: Some(short),
            ..verdict(PgFault, "AMOUNT_MISMATCH", format!("영수증으로는 {}인데 장부에는 {}", won(owed), won(proof.amount)))
        };
    }
    verdict(Consistent, "OK", format!("{}번 거래까지 {}이 장부에 들어 있음", proof.seq, won(proof.amount)))
}
