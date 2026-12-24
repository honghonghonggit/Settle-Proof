//! 서명 대상 문자열. Java 서버와 글자 하나까지 같아야 한다(tests/vectors.json으로 확인).

use crate::commit::B32;
use crate::proof::{hex32, Root};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub fn sha256(b: &[u8]) -> B32 {
    Sha256::digest(b).into()
}

pub fn verify_sig(key_hex: &str, msg: &str, sig_hex: &str) -> bool {
    let mut k = [0u8; 32];
    let mut s = [0u8; 64];
    if hex::decode_to_slice(key_hex, &mut k).is_err() || hex::decode_to_slice(sig_hex, &mut s).is_err() {
        return false;
    }
    match VerifyingKey::from_bytes(&k) {
        // verify_strict는 같은 메시지에 여러 서명이 통과하는 약한 키를 거절한다.
        Ok(vk) => vk.verify_strict(msg.as_bytes(), &Signature::from_bytes(&s)).is_ok(),
        Err(_) => false,
    }
}

/// 거래마다 PG가 서명해 판매자에게 주는 영수증.
/// balance는 이 거래를 반영한 뒤 PG가 판매자에게 줄 돈이고, prev로 앞 영수증과 이어진다.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Receipt {
    pub pg: String,
    pub seller: String,
    pub seq: u64,
    /// SALE, REFUND, PAYOUT
    pub kind: String,
    /// 잔액 변화. 환불과 지급은 음수.
    pub amount: i64,
    pub balance: i64,
    pub at: u64,
    pub reference: String,
    #[serde(with = "hex32")]
    pub prev: B32,
}

impl Receipt {
    pub fn canonical(&self) -> String {
        format!(
            "settle-proof/receipt/v1|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.pg, self.seller, self.seq, self.kind, self.amount, self.balance, self.at, self.reference,
            hex::encode(self.prev)
        )
    }
    pub fn hash(&self) -> B32 {
        sha256(self.canonical().as_bytes())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SignedReceipt {
    pub receipt: Receipt,
    pub sig: String,
}

pub fn root_canonical(pg: &str, r: &Root) -> String {
    format!(
        "settle-proof/root/v1|{}|{}|{}|{}|{}|{}|{}",
        pg, r.epoch, r.closed_at, r.height,
        r.mask_level.map_or("-".into(), |m| m.to_string()),
        hex::encode(r.commitment), hex::encode(r.hash)
    )
}

/// PG가 보낸 증명 원문에 대한 서명. 틀린 증명을 보냈다는 사실도 증거로 남는다.
pub fn proof_canonical(pg: &str, proof_json: &str) -> String {
    format!("settle-proof/proof/v1|{}|{}", pg, hex::encode(sha256(proof_json.as_bytes())))
}

/// 예치은행이 회차마다 서명하는 확인서. 은행은 자기 계좌 잔액과 처음 받은 루트만 보증한다.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Custody {
    pub bank: String,
    pub pg: String,
    pub epoch: u64,
    #[serde(with = "hex32")]
    pub root_hash: B32,
    /// 회차 마감 때 잔액.
    pub balance: u64,
    /// 직전 회차 뒤로 PG가 뺐다가 마감 전에 도로 넣은 돈. 검사 순간에만 채우는 꼼수라 인정하지 않는다.
    /// 구간 최저 잔액을 쓰지 않는 이유: 낮에 판매자에게 정상 지급한 날에도 최저 잔액은 내려가 오경보가 난다.
    pub returned: u64,
    pub at: u64,
}

impl Custody {
    /// 예치 비율을 따질 때 인정하는 금액.
    pub fn effective(&self) -> u64 {
        self.balance.saturating_sub(self.returned)
    }
    pub fn canonical(&self) -> String {
        format!(
            "settle-proof/custody/v1|{}|{}|{}|{}|{}|{}|{}",
            self.bank, self.pg, self.epoch, hex::encode(self.root_hash), self.balance, self.returned, self.at
        )
    }
}

/// 파산 배분표에서 자기 줄을 찾는 열쇠. 증명에 든 소금값을 아는 판매자만 계산할 수 있다.
pub fn payout_ticket(seller: &str, salt: &B32) -> B32 {
    crate::commit::hash("settle-proof v1 payout ticket", &[seller.as_bytes(), salt])
}
