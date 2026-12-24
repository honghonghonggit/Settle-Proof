//! 증명 생성용 합산 트리와 갱신 방식 4종.
//!
//! 트리는 바뀌지 않은 부분을 이전 회차와 공유한다(Arc). 그래서 지난 회차의 증명도 다시 만들 수 있고,
//! 바뀐 만큼만 메모리를 더 쓴다. 문제는 공유한 노드가 판매자에게도 "똑같이" 보인다는 점이다.
//! 형제 노드가 지난번과 같으면 그 아래 판매자들은 거래가 없었다는 뜻이라 영업 활동이 샌다.
//! 갱신 방식 4종은 이 누출과 갱신 비용을 서로 다르게 맞바꾼다.

use crate::commit::{blind, commit, derive, leaf_hash, node_hash, hash, B32, D_PAD};
use crate::proof::{prove_siblings, InclusionProof, Root, Sibling, MASK_HEIGHT};
use curve25519_dalek::ristretto::RistrettoPoint;
use curve25519_dalek::scalar::Scalar;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha20Rng;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

const TAG_LEAF: u8 = 1;
const TAG_PAD: u8 = 2;
const TAG_MASK: u8 = 3;
const TAG_PLACE: u8 = 4;
const TAG_SLOT: u8 = 5;
const TAG_COVER: u8 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Scheme {
    /// 매 회차 자리와 난수를 모두 새로 뽑아 전체를 다시 만든다. 새는 것이 없지만 가장 느리다.
    Rebuild,
    /// 바뀐 판매자의 경로만 다시 만든다. 가장 빠르지만 형제의 활동이 드러난다.
    Naive,
    /// 거래가 없는 판매자도 섞어서 갱신 건수를 batch의 배수로 맞춘다.
    Cover { batch: usize },
    /// 트리를 묶음으로 나누고, 묶음 위쪽은 매 회차 가림 노드로 전부 새로 보이게 한다.
    /// 같은 묶음 안에서는 "누군가 거래했다"까지만 보인다.
    /// dummy: 거래가 없는 묶음도 이 확률로 다시 만들어 그 신호마저 흐린다.
    Group { dummy: f64 },
}

impl Scheme {
    pub fn name(&self) -> String {
        match self {
            Scheme::Rebuild => "rebuild".into(),
            Scheme::Naive => "naive".into(),
            Scheme::Cover { batch } => format!("cover-{batch}"),
            Scheme::Group { dummy } if *dummy == 0.0 => "group".into(),
            Scheme::Group { dummy } => format!("group+{}%", (dummy * 100.0).round()),
        }
    }
    fn masks(&self) -> bool {
        matches!(self, Scheme::Group { .. })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// 자리 수는 2^height. 판매자 수보다 넉넉해야 하고, 공개되는 것은 이 상한뿐이다.
    pub height: u8,
    /// 한 묶음의 자리 수는 2^group_level. 네 방식 모두 같은 배치를 쓴다.
    pub group_level: u8,
    pub scheme: Scheme,
}

/// 한 판매자의 이번 회차 장부 상태.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub seller: String,
    pub amount: u64,
    pub seq: u64,
    #[serde(with = "crate::proof::hex32")]
    pub head: B32,
}

#[derive(Debug, thiserror::Error)]
pub enum TreeError {
    #[error("자리가 모자람: 묶음 하나에 {0}자리뿐임")]
    Full(usize),
    #[error("모르는 판매자: {0}")]
    UnknownSeller(String),
    #[error("보관하지 않는 회차: {0}")]
    UnknownEpoch(u64),
    #[error("같은 판매자가 한 회차에 두 번 들어옴: {0}")]
    Duplicate(String),
    #[error("회차는 늘어나야 함: 이전 {0}, 이번 {1}")]
    EpochOrder(u64, u64),
}

pub struct LeafData {
    pub index: u32,
    pub seq: u64,
    pub head: B32,
    pub salt: B32,
}

pub enum Kind {
    /// 판매자가 없는 부분 트리. 금액 0인 노드 하나로 대신해 빈자리인지 알 수 없게 한다.
    Pad { salt: B32 },
    Leaf(Box<LeafData>),
    Join(Arc<Node>, Arc<Node>),
    /// (묶음 부분 트리, 가림 노드)
    Mask(Arc<Node>, Arc<Node>),
}

pub struct Node {
    p: RistrettoPoint,
    pub c: B32,
    pub h: B32,
    pub v: u64,
    pub r: Scalar,
    pub kind: Kind,
}

impl Node {
    pub fn pad(r: Scalar, salt: B32) -> Node {
        let p = blind(&r);
        let c = p.compress().to_bytes();
        Node { p, c, h: hash(D_PAD, &[&c, &salt]), v: 0, r, kind: Kind::Pad { salt } }
    }
    pub fn leaf(seller: &str, amount: u64, r: Scalar, d: LeafData) -> Node {
        let p = commit(amount, &r);
        let c = p.compress().to_bytes();
        let h = leaf_hash(&c, seller, d.seq, &d.head, &d.salt);
        Node { p, c, h, v: amount, r, kind: Kind::Leaf(Box::new(d)) }
    }
    fn sum(height: u8, a: &Arc<Node>, b: &Arc<Node>, kind: Kind) -> Node {
        let p = a.p + b.p;
        Node {
            p,
            c: p.compress().to_bytes(),
            h: node_hash(height, &a.c, &b.c, &a.h, &b.h),
            v: a.v.checked_add(b.v).expect("총액이 64비트를 넘음"),
            r: a.r + b.r,
            kind,
        }
    }
    pub fn join(height: u8, a: Arc<Node>, b: Arc<Node>) -> Node {
        Node::sum(height, &a, &b, Kind::Join(a.clone(), b.clone()))
    }
    pub fn mask(sub: Arc<Node>, salt: Arc<Node>) -> Node {
        Node::sum(MASK_HEIGHT, &sub, &salt, Kind::Mask(sub.clone(), salt.clone()))
    }
}

struct Seller {
    entry: Entry,
}

/// 지난 회차 증명을 다시 만들기 위해 남기는 것.
pub struct Snapshot {
    pub root: Root,
    pub node: Arc<Node>,
    positions: Arc<Vec<u64>>,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct UpdateStats {
    pub changed: usize,
    pub refreshed_leaves: usize,
    pub new_nodes: usize,
}

/// 회차마다 바뀐 내용. 노드(판매자당 수 KB) 대신 이것(바뀐 판매자당 수십 바이트)만 남기면
/// 오래된 회차를 버려도 필요할 때 되살릴 수 있다.
struct Change {
    index: u32,
    amount: u64,
    seq: u64,
    head: B32,
}

struct LogEntry {
    root: Root,
    changes: Vec<Change>,
}

pub struct Tree {
    cfg: Config,
    key: B32,
    sellers: Vec<Seller>,
    index: HashMap<String, u32>,
    positions: Arc<Vec<u64>>,
    /// 묶음별 (자리, 판매자 번호), 자리 순.
    groups: Groups,
    snapshots: BTreeMap<u64, Snapshot>,
    log: BTreeMap<u64, LogEntry>,
}

type Groups = Vec<Vec<(u64, u32)>>;

/// 판매자마다 자리를 정한다. 묶음에 고르게 나눠 담아 한 묶음에 혼자 남는 판매자가 없게 한다.
fn place(cfg: Config, key: &B32, groups: &mut Groups, old: &[u64], from: usize, n: usize, era: u64) -> Result<Vec<u64>, TreeError> {
    let g = cfg.group_level;
    let count = groups.len();
    let cap = 1usize << g;
    if from == 0 {
        groups.iter_mut().for_each(|v| v.clear());
    }
    let (_, seed) = derive(key, TAG_PLACE, era, 0, 0);
    let mut order: Vec<u32> = (0..count as u32).collect();
    order.shuffle(&mut ChaCha20Rng::from_seed(seed));
    if n.div_ceil(count) > cap {
        return Err(TreeError::Full(cap));
    }
    let mut by_group: Vec<Vec<u32>> = vec![vec![]; count];
    for i in from..n {
        by_group[order[i % count] as usize].push(i as u32);
    }
    let placed: Vec<(u64, u32)> = groups
        .par_iter_mut()
        .zip(by_group.par_iter())
        .enumerate()
        .flat_map_iter(|(gi, (group, add))| {
            let mut out = vec![];
            if !add.is_empty() {
                let (_, seed) = derive(key, TAG_SLOT, era, gi as u64, 0);
                let mut slots: Vec<u32> = (0..cap as u32).collect();
                slots.shuffle(&mut ChaCha20Rng::from_seed(seed));
                let used = group.len();
                for (k, i) in add.iter().enumerate() {
                    let pos = ((gi as u64) << g) | slots[used + k] as u64;
                    out.push((pos, *i));
                }
                group.extend_from_slice(&out);
                group.sort_unstable();
            }
            out
        })
        .collect();
    let mut pos = if from == 0 { vec![] } else { old.to_vec() };
    pos.resize(n, 0);
    for (p, i) in placed {
        pos[i as usize] = p;
    }
    Ok(pos)
}

/// 재귀에서 두루 쓰는 읽기 전용 값.
struct Ctx<'a> {
    cfg: Config,
    key: &'a B32,
    epoch: u64,
    sellers: &'a [Seller],
    groups: &'a [Vec<(u64, u32)>],
}

type Built = (Arc<Node>, usize);

impl Ctx<'_> {
    fn pad(&self, height: u8, idx: u64) -> Built {
        let (r, salt) = derive(self.key, TAG_PAD, height as u64, idx, self.epoch);
        (Arc::new(Node::pad(r, salt)), 1)
    }
    fn leaf(&self, i: u32) -> Built {
        let e = &self.sellers[i as usize].entry;
        // 난수를 회차마다 새로 뽑는다. 같은 난수로 금액만 바꾸면 두 커밋먼트의 차이로 거래액이 샌다.
        let (r, salt) = derive(self.key, TAG_LEAF, i as u64, self.epoch, 0);
        let d = LeafData { index: i, seq: e.seq, head: e.head, salt };
        (Arc::new(Node::leaf(&e.seller, e.amount, r, d)), 1)
    }
    /// 묶음 안쪽을 처음부터 만든다. slots는 이 노드 아래 자리만 담고 있다.
    fn fresh(&self, height: u8, idx: u64, slots: &[(u64, u32)]) -> Built {
        if slots.is_empty() {
            return self.pad(height, idx);
        }
        if height == 0 {
            return self.leaf(slots[0].1);
        }
        let mid = split(slots, height, idx, |s| s.0);
        let (a, na) = self.fresh(height - 1, idx * 2, &slots[..mid]);
        let (b, nb) = self.fresh(height - 1, idx * 2 + 1, &slots[mid..]);
        (Arc::new(Node::join(height, a, b)), na + nb + 1)
    }
    fn masked(&self, idx: u64, sub: Built) -> Built {
        if !self.cfg.scheme.masks() {
            return sub;
        }
        let (r, salt) = derive(self.key, TAG_MASK, idx, self.epoch, 0);
        let m = Arc::new(Node::pad(r, salt));
        (Arc::new(Node::mask(sub.0, m)), sub.1 + 2)
    }
    /// 묶음 높이 위쪽. below가 묶음 하나를 만드는 방법을 정한다.
    fn top(&self, height: u8, idx: u64, below: &(dyn Fn(u64) -> Built + Sync)) -> Built {
        if height == self.cfg.group_level {
            return below(idx);
        }
        let ((a, na), (b, nb)) = rayon::join(
            || self.top(height - 1, idx * 2, below),
            || self.top(height - 1, idx * 2 + 1, below),
        );
        (Arc::new(Node::join(height, a, b)), na + nb + 1)
    }
    fn build(&self) -> Built {
        let g = self.cfg.group_level;
        self.top(self.cfg.height, 0, &|idx| self.masked(idx, self.fresh(g, idx, &self.groups[idx as usize])))
    }
    /// 바뀐 자리의 경로만 새로 만들고 나머지는 이전 노드를 그대로 가리킨다.
    fn path_update(&self, old: &Arc<Node>, height: u8, idx: u64, touched: &[(u64, u32)]) -> Built {
        if touched.is_empty() {
            return (old.clone(), 0);
        }
        if height == 0 {
            return self.leaf(touched[0].1);
        }
        let mid = split(touched, height, idx, |s| s.0);
        match &old.kind {
            Kind::Join(l, r) => {
                let go = || self.path_update(l, height - 1, idx * 2, &touched[..mid]);
                let gr = || self.path_update(r, height - 1, idx * 2 + 1, &touched[mid..]);
                let ((a, na), (b, nb)) = if touched.len() > 64 { rayon::join(go, gr) } else { (go(), gr()) };
                (Arc::new(Node::join(height, a, b)), na + nb + 1)
            }
            // 빈자리에 새 판매자가 들어온 경우. 이 아래에는 새 판매자만 있다.
            _ => self.fresh(height, idx, touched),
        }
    }
}

/// 왼쪽 자식에 속하는 개수.
fn split<T>(items: &[T], height: u8, idx: u64, pos: impl Fn(&T) -> u64) -> usize {
    let boundary = (idx * 2 + 1) << (height - 1);
    items.partition_point(|s| pos(s) < boundary)
}

impl Tree {
    pub fn new(cfg: Config, key: B32) -> Tree {
        assert!(cfg.group_level >= 1 && cfg.group_level < cfg.height && cfg.height <= 40);
        Tree {
            cfg,
            key,
            sellers: vec![],
            index: HashMap::new(),
            positions: Arc::new(vec![]),
            groups: vec![vec![]; 1 << (cfg.height - cfg.group_level)],
            snapshots: BTreeMap::new(),
            log: BTreeMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.sellers.len()
    }
    pub fn is_empty(&self) -> bool {
        self.sellers.is_empty()
    }
    pub fn seller_index(&self, seller: &str) -> Option<u32> {
        self.index.get(seller).copied()
    }
    pub fn snapshot(&self, epoch: u64) -> Result<&Snapshot, TreeError> {
        self.snapshots.get(&epoch).ok_or(TreeError::UnknownEpoch(epoch))
    }
    pub fn latest(&self) -> Option<&Snapshot> {
        self.snapshots.values().next_back()
    }
    pub fn seller_name(&self, i: u32) -> &str {
        &self.sellers[i as usize].entry.seller
    }
    pub fn position(&self, epoch: u64, i: u32) -> Result<u64, TreeError> {
        let s = self.snapshot(epoch)?;
        s.positions.get(i as usize).copied().ok_or_else(|| TreeError::UnknownSeller(i.to_string()))
    }
    pub fn can_revive(&self) -> bool {
        self.cfg.scheme == Scheme::Rebuild
    }

    /// 버린 회차를 다시 만든다. rebuild는 그 회차의 장부와 비밀키만 있으면 똑같은 트리가 나온다.
    /// 다른 방식은 노드마다 마지막으로 바뀐 회차가 달라 이렇게 되살릴 수 없다.
    pub fn revive(&self, epoch: u64) -> Result<Snapshot, TreeError> {
        let target = self.log.get(&epoch).ok_or(TreeError::UnknownEpoch(epoch))?;
        if !self.can_revive() {
            return Err(TreeError::UnknownEpoch(epoch));
        }
        let mut sellers: Vec<Seller> = vec![];
        for (_, l) in self.log.range(..=epoch) {
            for c in &l.changes {
                let name = &self.sellers[c.index as usize].entry.seller;
                let entry = Entry { seller: name.clone(), amount: c.amount, seq: c.seq, head: c.head };
                // 새 판매자는 번호 순서대로 들어오므로 항상 맨 뒤에 붙는다.
                match sellers.get_mut(c.index as usize) {
                    Some(s) => s.entry = entry,
                    None => sellers.push(Seller { entry }),
                }
            }
        }
        let mut groups: Groups = vec![vec![]; self.groups.len()];
        let positions = place(self.cfg, &self.key, &mut groups, &[], 0, sellers.len(), epoch)?;
        let ctx = Ctx { cfg: self.cfg, key: &self.key, epoch, sellers: &sellers, groups: &groups };
        let (node, _) = ctx.build();
        assert!(node.c == target.root.commitment && node.h == target.root.hash, "되살린 회차가 공개한 루트와 다름");
        Ok(Snapshot { root: target.root.clone(), node, positions: Arc::new(positions) })
    }

    /// 되살린 회차를 넣는다. 모두 keep개를 넘으면 방금 넣은 것과 최신 회차를 뺀 가장 오래된 것부터 버린다.
    pub fn restore(&mut self, snap: Snapshot, keep: usize) {
        let epoch = snap.root.epoch;
        self.snapshots.insert(epoch, snap);
        while self.snapshots.len() > keep.max(2) {
            let old = *self.snapshots.keys().find(|e| **e != epoch).unwrap();
            self.snapshots.remove(&old);
        }
    }

    /// 오래된 회차를 버린다. 다른 회차와 공유하는 노드는 남는다.
    pub fn keep_last(&mut self, n: usize) {
        while self.snapshots.len() > n {
            self.snapshots.pop_first();
        }
    }

    /// 회차를 하나 닫는다. entries에는 지난 회차 뒤로 바뀐 판매자와 새 판매자만 넣는다.
    pub fn close(&mut self, epoch: u64, closed_at: u64, entries: Vec<Entry>) -> Result<(Root, UpdateStats), TreeError> {
        if let Some(s) = self.latest() {
            if epoch <= s.root.epoch {
                return Err(TreeError::EpochOrder(s.root.epoch, epoch));
            }
        }
        // 상태를 바꾸기 전에 입력부터 모두 검사한다. 중간에 실패해 장부가 반만 바뀌는 일을 막는다.
        let mut seen = std::collections::HashSet::with_capacity(entries.len());
        let mut added = 0;
        for e in &entries {
            if !seen.insert(e.seller.as_str()) {
                return Err(TreeError::Duplicate(e.seller.clone()));
            }
            added += !self.index.contains_key(&e.seller) as usize;
        }
        let cap = 1usize << self.cfg.group_level;
        if (self.sellers.len() + added).div_ceil(self.groups.len()) > cap {
            return Err(TreeError::Full(cap));
        }
        drop(seen);

        let before = self.sellers.len();
        let mut changed: Vec<u32> = Vec::with_capacity(entries.len());
        for e in entries {
            match self.index.get(&e.seller) {
                Some(&i) => {
                    self.sellers[i as usize].entry = e;
                    changed.push(i);
                }
                None => {
                    let i = self.sellers.len() as u32;
                    self.index.insert(e.seller.clone(), i);
                    self.sellers.push(Seller { entry: e });
                    changed.push(i);
                }
            }
        }
        let n_changed = changed.len();
        let rebuild = self.cfg.scheme == Scheme::Rebuild;
        let n = self.sellers.len();
        if rebuild {
            self.positions = Arc::new(place(self.cfg, &self.key, &mut self.groups, &[], 0, n, epoch)?);
        } else if n > before {
            self.positions = Arc::new(place(self.cfg, &self.key, &mut self.groups, &self.positions, before, n, 0)?);
        }

        let prev = self.latest().map(|s| s.node.clone());
        let mut rng = ChaCha20Rng::from_seed(derive(&self.key, TAG_COVER, epoch, 0, 0).1);
        let ctx = Ctx { cfg: self.cfg, key: &self.key, epoch, sellers: &self.sellers, groups: &self.groups };
        let g = self.cfg.group_level;

        let (refreshed, (node, new_nodes)) = match (prev, self.cfg.scheme) {
            (None, _) | (_, Scheme::Rebuild) => (n, ctx.build()),
            (Some(old), Scheme::Naive) => (n_changed, ctx.path_update(&old, self.cfg.height, 0, &self.touched(&changed))),
            (Some(old), Scheme::Cover { batch }) => {
                let target = n_changed.max(1).div_ceil(batch.max(1)).saturating_mul(batch.max(1)).min(n);
                let mut set: std::collections::HashSet<u32> = changed.iter().copied().collect();
                while set.len() < target {
                    set.insert(rng.gen_range(0..n as u32));
                }
                let all: Vec<u32> = set.into_iter().collect();
                (all.len(), ctx.path_update(&old, self.cfg.height, 0, &self.touched(&all)))
            }
            (Some(old), Scheme::Group { dummy }) => {
                let mut dirty = vec![false; self.groups.len()];
                for &i in &changed {
                    dirty[(self.positions[i as usize] >> g) as usize] = true;
                }
                if dummy > 0.0 {
                    for d in dirty.iter_mut() {
                        *d |= rng.gen_bool(dummy);
                    }
                }
                let olds = collect_groups(&old, self.cfg.height - g);
                let leaves = dirty.iter().zip(&self.groups).filter(|(d, _)| **d).map(|(_, v)| v.len()).sum();
                let built = ctx.top(self.cfg.height, 0, &|idx| {
                    let k = idx as usize;
                    let sub = if dirty[k] { ctx.fresh(g, idx, &self.groups[k]) } else { (olds[k].clone(), 0) };
                    // 그대로 둔 묶음도 가림 노드가 새것이라 묶음 밖에서는 바뀐 것과 구별되지 않는다.
                    ctx.masked(idx, sub)
                });
                (leaves, built)
            }
        };
        let root = Root {
            epoch,
            closed_at,
            height: self.cfg.height,
            mask_level: self.cfg.scheme.masks().then_some(g),
            commitment: node.c,
            hash: node.h,
        };
        let changes = changed
            .iter()
            .map(|&i| {
                let e = &self.sellers[i as usize].entry;
                Change { index: i, amount: e.amount, seq: e.seq, head: e.head }
            })
            .collect();
        self.log.insert(epoch, LogEntry { root: root.clone(), changes });
        self.snapshots.insert(epoch, Snapshot { root: root.clone(), node, positions: self.positions.clone() });
        Ok((root, UpdateStats { changed: n_changed, refreshed_leaves: refreshed, new_nodes }))
    }

    fn touched(&self, ids: &[u32]) -> Vec<(u64, u32)> {
        let mut t: Vec<(u64, u32)> = ids.iter().map(|&i| (self.positions[i as usize], i)).collect();
        t.par_sort_unstable();
        t
    }

    /// 판매자 경로의 형제들. 공격 실험은 이 값만 보고 추측한다(판매자가 실제로 받는 정보와 같다).
    pub fn siblings(&self, epoch: u64, i: u32) -> Result<Vec<Arc<Node>>, TreeError> {
        let s = self.snapshot(epoch)?;
        let pos = self.position(epoch, i)?;
        let mut out = Vec::with_capacity(self.cfg.height as usize + 1);
        let mut node = &s.node;
        let mut level = self.cfg.height;
        loop {
            match &node.kind {
                Kind::Join(l, r) => {
                    level -= 1;
                    let (next, sib) = if (pos >> level) & 1 == 1 { (r, l) } else { (l, r) };
                    out.push(sib.clone());
                    node = next;
                }
                Kind::Mask(sub, m) => {
                    out.push(m.clone());
                    node = sub;
                }
                Kind::Leaf(_) => break,
                Kind::Pad { .. } => return Err(TreeError::UnknownSeller(i.to_string())),
            }
        }
        out.reverse();
        Ok(out)
    }

    pub fn prove(&self, epoch: u64, seller: &str) -> Result<InclusionProof, TreeError> {
        let i = self.seller_index(seller).ok_or_else(|| TreeError::UnknownSeller(seller.into()))?;
        let sibs = self.siblings(epoch, i)?;
        let s = self.snapshot(epoch)?;
        let pos = self.position(epoch, i)?;
        let mut node = &s.node;
        let mut level = self.cfg.height;
        let d = loop {
            match &node.kind {
                Kind::Join(l, r) => {
                    level -= 1;
                    node = if (pos >> level) & 1 == 1 { r } else { l };
                }
                Kind::Mask(sub, _) => node = sub,
                Kind::Leaf(d) => break d,
                Kind::Pad { .. } => return Err(TreeError::UnknownSeller(seller.into())),
            }
        };
        let values: Vec<(u64, Scalar)> = sibs.iter().map(|n| (n.v, n.r)).collect();
        Ok(InclusionProof {
            epoch,
            seller: seller.into(),
            amount: node.v,
            seq: d.seq,
            head: d.head,
            blinding: node.r.to_bytes(),
            salt: d.salt,
            position: pos,
            range_proof: prove_siblings(&s.root, seller, pos, &values),
            siblings: sibs.iter().map(|n| Sibling { c: n.c, h: n.h }).collect(),
        })
    }
}

/// 이전 회차의 묶음 부분 트리(가림 노드 안쪽)를 왼쪽부터 모은다.
fn collect_groups(root: &Arc<Node>, depth: u8) -> Vec<Arc<Node>> {
    let mut level = vec![root.clone()];
    for _ in 0..depth {
        level = level
            .iter()
            .flat_map(|n| match &n.kind {
                Kind::Join(l, r) => [l.clone(), r.clone()],
                _ => unreachable!("묶음 위쪽은 모두 합 노드"),
            })
            .collect();
    }
    level
        .iter()
        .map(|n| match &n.kind {
            Kind::Mask(sub, _) => sub.clone(),
            _ => unreachable!("묶음 높이에는 가림 노드가 있음"),
        })
        .collect()
}
