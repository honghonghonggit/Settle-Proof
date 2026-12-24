//! 판매자 포함 증명과 예치 비율 증명.

use crate::commit::{commit, leaf_hash, node_hash, B32};
use bulletproofs::{BulletproofGens, PedersenGens, RangeProof};
use curve25519_dalek::ristretto::{CompressedRistretto, RistrettoPoint};
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::traits::Identity;
use merlin::Transcript;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// 금액 범위. 원 단위 정산금은 43억(2^32)을 넘을 수 있어 64비트로 둔다.
const BITS: usize = 64;
const MAX_AGG: usize = 64;

#[derive(Debug, thiserror::Error, PartialEq, Eq, Clone)]
pub enum VerifyError {
    #[error("증명 형식이 잘못됨: {0}")]
    Malformed(&'static str),
    #[error("증명으로 다시 계산한 총액이 공개된 루트와 다름")]
    RootMismatch,
    #[error("숨겨진 금액 중 음수가 있거나 범위 증명이 틀림")]
    RangeProof,
    #[error("예치금이 의무 비율에 못 미치거나 예치 증명이 틀림")]
    Undercollateralized,
}

pub mod hex32 {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(b: &[u8; 32], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex::encode(b))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 32], D::Error> {
        let s = String::deserialize(d)?;
        let mut out = [0u8; 32];
        hex::decode_to_slice(&s, &mut out).map_err(serde::de::Error::custom)?;
        Ok(out)
    }
}

pub mod hexvec {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(b: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex::encode(b))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        hex::decode(String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// 한 회차에 공개하는 값. 금액과 판매자 수는 들어 있지 않다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Root {
    pub epoch: u64,
    /// 이 시각까지의 거래가 들어 있다 (밀리초).
    pub closed_at: u64,
    pub height: u8,
    /// 가림 노드를 끼우는 높이. 묶음 갱신이 아니면 None.
    pub mask_level: Option<u8>,
    #[serde(with = "hex32")]
    pub commitment: B32,
    #[serde(with = "hex32")]
    pub hash: B32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sibling {
    #[serde(with = "hex32")]
    pub c: B32,
    #[serde(with = "hex32")]
    pub h: B32,
}

/// 판매자 한 명에게만 주는 증명. 다른 판매자의 금액은 커밋먼트로만 보인다.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InclusionProof {
    pub epoch: u64,
    pub seller: String,
    /// 장부에 들어간 판매자 금액(원).
    pub amount: u64,
    /// 반영된 마지막 영수증 번호와 그 해시.
    pub seq: u64,
    #[serde(with = "hex32")]
    pub head: B32,
    #[serde(with = "hex32")]
    pub blinding: B32,
    #[serde(with = "hex32")]
    pub salt: B32,
    pub position: u64,
    /// 잎에서 루트 방향 순서.
    pub siblings: Vec<Sibling>,
    #[serde(with = "hexvec")]
    pub range_proof: Vec<u8>,
}

impl InclusionProof {
    /// 전송 크기(바이트). 16진수 표기가 아니라 원래 값 기준.
    pub fn size(&self) -> usize {
        8 + self.seller.len() + 8 + 8 + 32 * 3 + 8 + self.siblings.len() * 64 + self.range_proof.len()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SolvencyProof {
    pub epoch: u64,
    /// 의무 외부관리 비율(%).
    pub ratio: u8,
    #[serde(with = "hexvec")]
    pub range_proof: Vec<u8>,
}

fn gens() -> &'static (PedersenGens, BulletproofGens) {
    static G: OnceLock<(PedersenGens, BulletproofGens)> = OnceLock::new();
    G.get_or_init(|| (PedersenGens::default(), BulletproofGens::new(BITS, MAX_AGG)))
}

fn inclusion_transcript(root: &Root, seller: &str, position: u64) -> Transcript {
    // 다른 회차나 다른 판매자용 증명을 가져다 쓰지 못하게 문맥을 모두 묶는다.
    let mut t = Transcript::new(b"settle-proof/inclusion/v1");
    t.append_u64(b"epoch", root.epoch);
    t.append_message(b"root", &root.hash);
    t.append_message(b"seller", seller.as_bytes());
    t.append_u64(b"position", position);
    t
}

fn solvency_transcript(root: &Root, custody: u64, ratio: u8) -> Transcript {
    let mut t = Transcript::new(b"settle-proof/solvency/v1");
    t.append_u64(b"epoch", root.epoch);
    t.append_message(b"root", &root.hash);
    t.append_message(b"commitment", &root.commitment);
    t.append_u64(b"custody", custody);
    t.append_u64(b"ratio", ratio as u64);
    t
}

/// 경로에 있는 모든 형제의 금액이 0 이상임을 한 번에 증명한다.
/// 이게 없으면 PG가 음수 금액 노드를 끼워 총액을 줄일 수 있다.
pub fn prove_siblings(
    root: &Root,
    seller: &str,
    position: u64,
    values: &[(u64, Scalar)],
) -> Vec<u8> {
    let (pc, bp) = gens();
    let m = values.len().next_power_of_two();
    let mut vs: Vec<u64> = values.iter().map(|x| x.0).collect();
    let mut rs: Vec<Scalar> = values.iter().map(|x| x.1).collect();
    vs.resize(m, 0);
    rs.resize(m, Scalar::ZERO);
    let mut t = inclusion_transcript(root, seller, position);
    let (p, _) = RangeProof::prove_multiple(bp, pc, &mut t, &vs, &rs, BITS).expect("범위 증명 생성");
    p.to_bytes()
}

pub fn verify_inclusion(root: &Root, p: &InclusionProof) -> Result<(), VerifyError> {
    use VerifyError::{Malformed, RootMismatch};
    if p.epoch != root.epoch {
        return Err(Malformed("회차가 다름"));
    }
    let steps = root.height as usize + root.mask_level.is_some() as usize;
    if p.siblings.len() != steps || steps > MAX_AGG || root.height >= 64 {
        return Err(Malformed("경로 길이가 다름"));
    }
    if p.position >> root.height != 0 {
        return Err(Malformed("위치가 범위 밖"));
    }
    let r = Option::<Scalar>::from(Scalar::from_canonical_bytes(p.blinding))
        .ok_or(Malformed("난수 값"))?;
    let mut point = commit(p.amount, &r);
    let mut c = point.compress().to_bytes();
    let mut h = leaf_hash(&c, &p.seller, p.seq, &p.head, &p.salt);
    let mut pos = p.position;
    let mut sibs = p.siblings.iter();
    let mut join = |c: &mut B32, h: &mut B32, height: u8, right: bool| -> Result<(), VerifyError> {
        let s = sibs.next().ok_or(Malformed("경로가 짧음"))?;
        let sp = CompressedRistretto(s.c).decompress().ok_or(Malformed("커밋먼트"))?;
        *h = if right {
            node_hash(height, &s.c, c, &s.h, h)
        } else {
            node_hash(height, c, &s.c, h, &s.h)
        };
        point += sp;
        *c = point.compress().to_bytes();
        Ok(())
    };
    for level in 0..root.height {
        if root.mask_level == Some(level) {
            join(&mut c, &mut h, MASK_HEIGHT, false)?;
        }
        join(&mut c, &mut h, level + 1, pos & 1 == 1)?;
        pos >>= 1;
    }
    if c != root.commitment || h != root.hash {
        return Err(RootMismatch);
    }
    let (pc, bp) = gens();
    let m = steps.next_power_of_two();
    let mut cs: Vec<CompressedRistretto> =
        p.siblings.iter().map(|s| CompressedRistretto(s.c)).collect();
    cs.resize(m, CompressedRistretto::identity());
    let rp = RangeProof::from_bytes(&p.range_proof).map_err(|_| range_err())?;
    let mut t = inclusion_transcript(root, &p.seller, p.position);
    rp.verify_multiple(bp, pc, &mut t, &cs, BITS).map_err(|_| range_err())
}

fn range_err() -> VerifyError {
    VerifyError::RangeProof
}

/// 가림 노드를 합칠 때 쓰는 높이 표시. 실제 높이와 겹치지 않는 값이어야 한다.
pub const MASK_HEIGHT: u8 = 0xff;

/// 예치금 * 100 - 총 정산금 * 비율 >= 0 을 총 정산금을 밝히지 않고 증명한다.
/// 부족하면 만들 수 없어 None.
pub fn prove_solvency(root: &Root, total: u64, blinding: &Scalar, custody: u64, ratio: u8) -> Option<SolvencyProof> {
    let surplus = (custody as u128 * 100).checked_sub(total as u128 * ratio as u128)?;
    let surplus = u64::try_from(surplus).ok()?;
    let r = -(Scalar::from(ratio) * blinding);
    let (pc, bp) = gens();
    let mut t = solvency_transcript(root, custody, ratio);
    let (p, _) = RangeProof::prove_single(bp, pc, &mut t, surplus, &r, BITS).ok()?;
    Some(SolvencyProof { epoch: root.epoch, ratio, range_proof: p.to_bytes() })
}

pub fn verify_solvency(root: &Root, custody: u64, required_ratio: u8, p: &SolvencyProof) -> Result<(), VerifyError> {
    use VerifyError::{Malformed, Undercollateralized};
    if p.epoch != root.epoch || p.ratio != required_ratio {
        return Err(Undercollateralized);
    }
    let c = CompressedRistretto(root.commitment).decompress().ok_or(Malformed("루트 커밋먼트"))?;
    let (pc, bp) = gens();
    let v: RistrettoPoint = Scalar::from(custody) * Scalar::from(100u8) * pc.B - Scalar::from(p.ratio) * c;
    let rp = RangeProof::from_bytes(&p.range_proof).map_err(|_| Undercollateralized)?;
    let mut t = solvency_transcript(root, custody, p.ratio);
    rp.verify_single(bp, pc, &mut t, &v.compress(), BITS).map_err(|_| Undercollateralized)
}
