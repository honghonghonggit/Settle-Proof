//! Pedersen 커밋먼트와 해시.
//!
//! C = v*G + r*H 에서 r을 모르면 v를 알 수 없고(은닉), PG도 다른 v로 바꿔 열 수 없다(구속).
//! 두 커밋먼트를 더하면 금액도 더해지므로, 금액을 공개하지 않고 전체 합을 검증할 수 있다.

use bulletproofs::PedersenGens;
use curve25519_dalek::ristretto::{RistrettoBasepointTable, RistrettoPoint};
use curve25519_dalek::scalar::Scalar;
use std::sync::OnceLock;

pub type B32 = [u8; 32];

struct Tables {
    g: RistrettoBasepointTable,
    h: RistrettoBasepointTable,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let pc = PedersenGens::default();
        Tables {
            g: RistrettoBasepointTable::create(&pc.B),
            h: RistrettoBasepointTable::create(&pc.B_blinding),
        }
    })
}

pub fn commit(v: u64, r: &Scalar) -> RistrettoPoint {
    if v == 0 {
        return blind(r);
    }
    &Scalar::from(v) * &tables().g + r * &tables().h
}

/// 금액이 0인 커밋먼트. 빈자리와 가림 노드에 쓴다.
pub fn blind(r: &Scalar) -> RistrettoPoint {
    r * &tables().h
}

/// 용도 이름(domain)을 앞에 붙인 해시. 잎 해시를 중간 노드 해시로 속이는 것을 막는다.
pub fn hash(domain: &str, parts: &[&[u8]]) -> B32 {
    let mut h = blake3::Hasher::new_derive_key(domain);
    for p in parts {
        // 길이를 같이 넣어 ("ab","c")와 ("a","bc")가 같은 해시가 되지 않게 한다.
        h.update(&(p.len() as u64).to_le_bytes());
        h.update(p);
    }
    *h.finalize().as_bytes()
}

/// 비밀키에서 노드마다 다른 난수(r)와 소금값을 뽑는다. 저장하지 않고 다시 계산할 수 있다.
pub fn derive(key: &B32, tag: u8, a: u64, b: u64, c: u64) -> (Scalar, B32) {
    let mut m = [0u8; 25];
    m[0] = tag;
    m[1..9].copy_from_slice(&a.to_le_bytes());
    m[9..17].copy_from_slice(&b.to_le_bytes());
    m[17..25].copy_from_slice(&c.to_le_bytes());
    let mut out = [0u8; 96];
    blake3::Hasher::new_keyed(key).update(&m).finalize_xof().fill(&mut out);
    let mut wide = [0u8; 64];
    wide.copy_from_slice(&out[..64]);
    let mut salt = [0u8; 32];
    salt.copy_from_slice(&out[64..]);
    (Scalar::from_bytes_mod_order_wide(&wide), salt)
}

pub const D_LEAF: &str = "settle-proof v1 leaf";
pub const D_NODE: &str = "settle-proof v1 node";
pub const D_PAD: &str = "settle-proof v1 pad";

/// 잎 해시. 판매자 번호가 들어가므로 금액이 같은 두 판매자에게 같은 잎을 보여 줄 수 없다.
pub fn leaf_hash(c: &B32, seller: &str, seq: u64, head: &B32, salt: &B32) -> B32 {
    hash(D_LEAF, &[c, seller.as_bytes(), &seq.to_le_bytes(), head, salt])
}

pub fn node_hash(height: u8, cl: &B32, cr: &B32, hl: &B32, hr: &B32) -> B32 {
    hash(D_NODE, &[&[height], cl, cr, hl, hr])
}
