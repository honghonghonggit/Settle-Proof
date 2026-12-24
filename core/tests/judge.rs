use ed25519_dalek::{Signer, SigningKey};
use settle_core::judge::*;
use settle_core::proof::*;
use settle_core::signed::*;
use settle_core::tree::*;

const PG: &str = "pg-demo";
const S: &str = "shop-1";

fn pg() -> SigningKey {
    SigningKey::from_bytes(&[1; 32])
}
fn sign(k: &SigningKey, m: &str) -> String {
    hex::encode(k.sign(m.as_bytes()).to_bytes())
}
fn receipts(amounts: &[i64]) -> Vec<SignedReceipt> {
    let (mut prev, mut bal) = ([0u8; 32], 0);
    amounts.iter().enumerate().map(|(i, a)| {
        bal += a;
        let r = Receipt {
            pg: PG.into(), seller: S.into(), seq: i as u64 + 1,
            kind: if *a > 0 { "SALE" } else { "REFUND" }.into(),
            amount: *a, balance: bal, at: (i as u64 + 1) * 10, reference: format!("o{i}"), prev,
        };
        prev = r.hash();
        SignedReceipt { sig: sign(&pg(), &r.canonical()), receipt: r }
    }).collect()
}
/// 장부에 (금액, 번호, 해시)를 넣고 마감 시각 closed_at으로 닫은 사건 기록.
fn case(rs: Vec<SignedReceipt>, amount: u64, seq: u64, head: [u8; 32], closed_at: u64) -> Case {
    let mut t = Tree::new(Config { height: 6, group_level: 2, scheme: Scheme::Group { dummy: 0.0 } }, [3; 32]);
    let other = Entry { seller: "x".into(), amount: 77, seq: 1, head: [0; 32] };
    let (root, _) = t.close(1, closed_at, vec![other, Entry { seller: S.into(), amount, seq, head }]).unwrap();
    let proof_json = serde_json::to_string(&t.prove(1, S).unwrap()).unwrap();
    Case {
        pg: PG.into(), pg_key: hex::encode(pg().verifying_key().to_bytes()), seller: S.into(),
        root_sig: sign(&pg(), &root_canonical(PG, &root)),
        proof_sig: sign(&pg(), &proof_canonical(PG, &proof_json)),
        root, proof_json, receipts: rs,
    }
}
fn check(c: &Case, o: Outcome, code: &str) -> Verdict {
    let v = judge(c);
    assert_eq!((v.outcome, v.code), (o, code), "{}", v.reason);
    v
}

#[test]
fn honest_ledger_is_consistent() {
    let rs = receipts(&[1000, 2000, -500]);
    let h = rs[2].receipt.hash();
    check(&case(rs, 2500, 3, h, 100), Outcome::Consistent, "OK");
}
#[test]
fn trades_after_closing_do_not_count() {
    let rs = receipts(&[1000, 2000]);
    let h = rs[0].receipt.hash();
    check(&case(rs, 1000, 1, h, 15), Outcome::Consistent, "OK");
}
#[test]
fn omitted_trades_blame_pg_with_amount() {
    let rs = receipts(&[1000, 2000]);
    let h = rs[0].receipt.hash();
    let v = check(&case(rs, 1000, 1, h, 100), Outcome::PgFault, "MISSING_TRADES");
    assert_eq!(v.shortfall, Some(2000));
}
#[test]
fn lowered_amount_blames_pg() {
    let rs = receipts(&[1000, 2000]);
    let h = rs[1].receipt.hash();
    let v = check(&case(rs, 1, 2, h, 100), Outcome::PgFault, "AMOUNT_MISMATCH");
    assert_eq!(v.shortfall, Some(2999));
    assert_eq!(v.reason, "영수증으로는 3,000원인데 장부에는 1원");
}
#[test]
fn negative_balance_means_zero_liability() {
    let rs = receipts(&[1000, -3000]);
    let h = rs[1].receipt.hash();
    check(&case(rs, 0, 2, h, 100), Outcome::Consistent, "OK");
}
#[test]
fn seller_hiding_refund_does_not_win() {
    let all = receipts(&[1000, 2000, -500]);
    let h = all[2].receipt.hash();
    check(&case(all[..2].to_vec(), 2500, 3, h, 100), Outcome::PgMustProduceReceipt, "NEED_RECEIPT");
    check(&case(vec![], 2500, 3, h, 100), Outcome::PgMustProduceReceipt, "NEED_RECEIPT");
}
#[test]
fn seller_forging_receipt_is_rejected() {
    let mut rs = receipts(&[1000]);
    let h = rs[0].receipt.hash();
    rs[0].receipt.balance = 9000;
    check(&case(rs, 1000, 1, h, 100), Outcome::InvalidEvidence, "RECEIPT_SIG");
}
#[test]
fn seller_cannot_swap_in_other_proof() {
    let rs = receipts(&[1000]);
    let h = rs[0].receipt.hash();
    let mut c = case(rs, 1000, 1, h, 100);
    c.seller = "shop-2".into();
    c.receipts.clear();
    check(&c, Outcome::InvalidEvidence, "PROOF_CONTEXT");
    c.proof_json.push(' ');
    check(&c, Outcome::InvalidEvidence, "PROOF_SIG");
}
#[test]
fn signed_broken_proof_blames_pg() {
    let rs = receipts(&[1000]);
    let h = rs[0].receipt.hash();
    let mut c = case(rs, 1000, 1, h, 100);
    let mut p: InclusionProof = serde_json::from_str(&c.proof_json).unwrap();
    p.amount = 5000;
    c.proof_json = serde_json::to_string(&p).unwrap();
    c.proof_sig = sign(&pg(), &proof_canonical(PG, &c.proof_json));
    check(&c, Outcome::PgFault, "BROKEN_PROOF");
}
#[test]
fn double_issued_receipt_blames_pg() {
    let mut rs = receipts(&[1000, 2000]);
    let h = rs[1].receipt.hash();
    let mut r = rs[1].receipt.clone();
    r.balance = 1001;
    r.amount = 1;
    rs.push(SignedReceipt { sig: sign(&pg(), &r.canonical()), receipt: r });
    check(&case(rs, 3000, 2, h, 100), Outcome::PgFault, "FORKED_RECEIPT");
}
