//! 파산 시 청구권 확정과 배분.
//!
//! PG가 멈추면 예치기관은 마지막 루트의 내용을 넘겨받아, 루트와 맞는지 처음부터 다시 계산한다.
//! 루트는 이미 서명돼 공개됐으므로 PG가 이 시점에 명부를 고치면 바로 드러난다.

use crate::commit::B32;
use crate::proof::Root;
use crate::signed::payout_ticket;
use crate::tree::{Kind, LeafData, Node, Snapshot, Tree};
use curve25519_dalek::scalar::Scalar;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// 트리를 앞에서부터 훑은 순서로 펼친 것. 예치기관에 넘기는 형식.
#[derive(Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "camelCase")]
pub enum Item {
    Pad {
        r: Scalar,
        #[serde(with = "crate::proof::hex32")]
        salt: B32,
    },
    Leaf {
        seller: String,
        amount: u64,
        seq: u64,
        #[serde(with = "crate::proof::hex32")]
        head: B32,
        r: Scalar,
        #[serde(with = "crate::proof::hex32")]
        salt: B32,
    },
    Join,
    Mask,
}

pub fn open_all(tree: &Tree, snap: &Snapshot) -> Vec<Item> {
    fn walk(tree: &Tree, n: &Node, out: &mut Vec<Item>) {
        match &n.kind {
            Kind::Pad { salt } => out.push(Item::Pad { r: n.r, salt: *salt }),
            Kind::Leaf(d) => out.push(Item::Leaf {
                seller: tree.seller_name(d.index).into(),
                amount: n.v,
                seq: d.seq,
                head: d.head,
                r: n.r,
                salt: d.salt,
            }),
            Kind::Join(a, b) => {
                out.push(Item::Join);
                walk(tree, a, out);
                walk(tree, b, out);
            }
            Kind::Mask(a, b) => {
                out.push(Item::Mask);
                walk(tree, a, out);
                walk(tree, b, out);
            }
        }
    }
    let mut out = vec![];
    walk(tree, &snap.node, &mut out);
    out
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Claim {
    pub seller: String,
    pub amount: u64,
    /// 배분표에서 자기 줄을 찾는 열쇠. 증명에 든 소금값을 아는 판매자만 계산할 수 있다.
    #[serde(with = "crate::proof::hex32")]
    pub ticket: B32,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum OpenError {
    #[error("넘겨받은 명부의 형식이 잘못됨")]
    Malformed,
    #[error("넘겨받은 명부가 공개된 루트와 다름")]
    RootMismatch,
}

/// 명부를 처음부터 다시 계산해 공개된 루트와 비교하고, 맞으면 청구권 목록을 돌려준다.
pub fn verify_opening(root: &Root, items: &[Item]) -> Result<Vec<Claim>, OpenError> {
    // 부분 트리의 길이를 먼저 구해 두면 왼쪽과 오른쪽을 동시에 계산할 수 있다.
    let mut size = vec![0u32; items.len()];
    for i in (0..items.len()).rev() {
        size[i] = match items[i] {
            Item::Pad { .. } | Item::Leaf { .. } => 1,
            Item::Join | Item::Mask => {
                let l = *size.get(i + 1).ok_or(OpenError::Malformed)?;
                let r = *size.get(i + 1 + l as usize).ok_or(OpenError::Malformed)?;
                1 + l + r
            }
        };
    }
    if size.first().copied() != Some(items.len() as u32) {
        return Err(OpenError::Malformed);
    }
    fn calc(items: &[Item], size: &[u32], height: u8, root: &Root, inside: bool) -> Result<Arc<Node>, OpenError> {
        let sub = |h: u8, inside: bool| {
            let l = size[1] as usize;
            let (a, b) = if items.len() > 256 {
                rayon::join(
                    || calc(&items[1..1 + l], &size[1..1 + l], h, root, inside),
                    || calc(&items[1 + l..], &size[1 + l..], h, root, inside),
                )
            } else {
                (
                    calc(&items[1..1 + l], &size[1..1 + l], h, root, inside),
                    calc(&items[1 + l..], &size[1 + l..], h, root, inside),
                )
            };
            Ok::<_, OpenError>((a?, b?))
        };
        let need_mask = root.mask_level == Some(height) && !inside;
        Ok(Arc::new(match &items[0] {
            Item::Mask if need_mask => {
                let (a, b) = sub(height, true)?;
                // 가림 노드 자리에 금액을 숨기지 못하게 한다.
                if !matches!(b.kind, Kind::Pad { .. }) {
                    return Err(OpenError::Malformed);
                }
                Node::mask(a, b)
            }
            Item::Join if !need_mask && height > 0 => {
                let (a, b) = sub(height - 1, false)?;
                Node::join(height, a, b)
            }
            Item::Pad { r, salt } if !need_mask => Node::pad(*r, *salt),
            Item::Leaf { seller, amount, seq, head, r, salt } if height == 0 && !need_mask => {
                Node::leaf(seller, *amount, *r, LeafData { index: 0, seq: *seq, head: *head, salt: *salt })
            }
            _ => return Err(OpenError::Malformed),
        }))
    }
    let n = calc(items, &size, root.height, root, false)?;
    if n.c != root.commitment || n.h != root.hash {
        return Err(OpenError::RootMismatch);
    }
    Ok(items
        .iter()
        .filter_map(|i| match i {
            Item::Leaf { seller, amount, salt, .. } if *amount > 0 => {
                Some(Claim { seller: seller.clone(), amount: *amount, ticket: payout_ticket(seller, salt) })
            }
            _ => None,
        })
        .collect())
}

/// 예치금을 청구액 비율로 나눈다. 원 단위로 내린 뒤 남은 돈은 버림이 컸던 순서로 1원씩 더 준다.
/// 결과의 합은 min(예치금, 청구 총액)과 정확히 같다.
pub fn allocate(claims: &[Claim], fund: u64) -> Vec<u64> {
    let total: u128 = claims.iter().map(|c| c.amount as u128).sum();
    if total <= fund as u128 {
        return claims.iter().map(|c| c.amount).collect();
    }
    let mut out = Vec::with_capacity(claims.len());
    let mut rem: Vec<(u128, usize)> = Vec::with_capacity(claims.len());
    let mut given: u128 = 0;
    for (i, c) in claims.iter().enumerate() {
        let x = c.amount as u128 * fund as u128;
        out.push((x / total) as u64);
        given += x / total;
        rem.push((x % total, i));
    }
    let left = (fund as u128 - given) as usize;
    // 나머지가 같으면 판매자 번호 순. 입력 순서가 바뀌어도 결과가 같아야 다시 계산해 볼 수 있다.
    rem.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| claims[a.1].seller.cmp(&claims[b.1].seller)));
    for &(_, i) in rem.iter().take(left) {
        out[i] += 1;
    }
    out
}
