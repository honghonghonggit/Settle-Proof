//! Java 서버와 함께 쓰는 서명 예제. 파일을 다시 만들려면: UPDATE_VECTORS=1 cargo test -p settle-core --test vectors
use ed25519_dalek::{Signer, SigningKey};
use settle_core::proof::Root;
use settle_core::signed::*;

#[test]
fn shared_vectors() {
    let k = SigningKey::from_bytes(&[5; 32]);
    let receipt = Receipt {
        pg: "pg-demo".into(), seller: "가게-1".into(), seq: 3, kind: "REFUND".into(), amount: -1500, balance: 23500,
        at: 1_790_000_000_123, reference: "order-9".into(), prev: [0xab; 32],
    };
    let root = Root { epoch: 7, closed_at: 1_790_000_000_999, height: 16, mask_level: Some(8), commitment: [1; 32], hash: [2; 32] };
    let plain = Root { mask_level: None, ..root.clone() };
    let custody = Custody { bank: "bank-demo".into(), pg: "pg-demo".into(), epoch: 7, root_hash: [2; 32], balance: 900, returned: 100, at: 5 };
    assert_eq!(custody.effective(), 800);
    let sig = hex::encode(k.sign(receipt.canonical().as_bytes()).to_bytes());
    let pk = hex::encode(k.verifying_key().to_bytes());
    assert!(verify_sig(&pk, &receipt.canonical(), &sig));
    let now = serde_json::json!({
        "publicKey": pk,
        "receipt": receipt, "receiptCanonical": receipt.canonical(), "receiptHash": hex::encode(receipt.hash()), "receiptSig": sig,
        "root": root, "rootCanonical": root_canonical("pg-demo", &root),
        "rootNoMask": plain, "rootNoMaskCanonical": root_canonical("pg-demo", &plain),
        "custody": custody, "custodyCanonical": custody.canonical(),
    });
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors.json");
    if std::env::var("UPDATE_VECTORS").is_ok() {
        std::fs::write(path, serde_json::to_string_pretty(&now).unwrap() + "\n").unwrap();
    }
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(saved, now);
}
