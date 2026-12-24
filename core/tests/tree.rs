use curve25519_dalek::ristretto::CompressedRistretto;
use curve25519_dalek::scalar::Scalar;
use settle_core::commit::{commit, node_hash};
use settle_core::payout::*;
use settle_core::proof::*;
use settle_core::tree::*;

const SCHEMES: [Scheme; 5] = [
    Scheme::Rebuild,
    Scheme::Naive,
    Scheme::Cover { batch: 16 },
    Scheme::Group { dummy: 0.0 },
    Scheme::Group { dummy: 0.3 },
];

fn e(i: usize, amount: u64, seq: u64) -> Entry {
    Entry { seller: format!("s{i}"), amount, seq, head: [i as u8; 32] }
}
fn tree(scheme: Scheme, n: usize) -> Tree {
    let mut t = Tree::new(Config { height: 10, group_level: 5, scheme }, [7; 32]);
    t.close(1, 1000, (0..n).map(|i| e(i, i as u64 * 100, 1)).collect()).unwrap();
    t
}

#[test]
fn every_scheme_proves_correct_amounts_across_epochs() {
    for s in SCHEMES {
        let mut t = tree(s, 100);
        // 변경, 신규, 빈 회차를 차례로 지난다.
        t.close(2, 2000, vec![e(3, 5, 2), e(50, 0, 2)]).unwrap();
        t.close(3, 3000, (100..140).map(|i| e(i, 7, 1)).collect()).unwrap();
        t.close(4, 4000, vec![]).unwrap();
        let want = |ep: u64, i: usize| match (ep, i) {
            (_, 100..) => 7,
            (2.., 3) => 5,
            (2.., 50) => 0,
            _ => i as u64 * 100,
        };
        for ep in 1..=4u64 {
            let n = if ep < 3 { 100 } else { 140 };
            let snap = t.snapshot(ep).unwrap();
            assert_eq!(snap.node.v, (0..n).map(|i| want(ep, i)).sum::<u64>(), "{s:?} {ep}");
            for i in [0, 3, 50, 99, n - 1] {
                let p = t.prove(ep, &format!("s{i}")).unwrap();
                assert_eq!(p.amount, want(ep, i));
                verify_inclusion(&snap.root, &p).unwrap();
            }
        }
        assert!(matches!(t.prove(1, "s120"), Err(TreeError::UnknownSeller(_))));
    }
}

#[test]
fn tampering_any_field_is_rejected() {
    for s in [Scheme::Naive, Scheme::Group { dummy: 0.0 }] {
        let t = tree(s, 60);
        let root = &t.snapshot(1).unwrap().root;
        let ok = t.prove(1, "s7").unwrap();
        let bad: Vec<(&str, Box<dyn Fn(&mut InclusionProof)>)> = vec![
            ("amount", Box::new(|p| p.amount += 1)),
            ("seller", Box::new(|p| p.seller = "s8".into())),
            ("seq", Box::new(|p| p.seq += 1)),
            ("head", Box::new(|p| p.head[0] ^= 1)),
            ("salt", Box::new(|p| p.salt[0] ^= 1)),
            ("position", Box::new(|p| p.position ^= 1)),
            ("sibling hash", Box::new(|p| p.siblings[4].h[0] ^= 1)),
            ("sibling order", Box::new(|p| p.siblings.swap(2, 3))),
            ("short path", Box::new(|p| { p.siblings.pop(); })),
            ("range proof", Box::new(|p| p.range_proof[40] ^= 1)),
            ("epoch", Box::new(|p| p.epoch = 2)),
        ];
        for (name, f) in bad {
            let mut p = ok.clone();
            f(&mut p);
            assert!(verify_inclusion(root, &p).is_err(), "{s:?} {name}");
        }
        let mut r2 = root.clone();
        r2.mask_level = if r2.mask_level.is_some() { None } else { Some(5) };
        assert!(verify_inclusion(&r2, &ok).is_err());
    }
}

/// PG가 음수 금액의 가짜 노드를 섞어 총액을 줄이는 공격. 해시와 합은 모두 맞지만 범위 증명에서 걸려야 한다.
#[test]
fn hidden_negative_sibling_is_rejected() {
    let r = Scalar::from(9u64);
    let mine = commit(1000, &r);
    let evil = commit(0, &r) - commit(900, &Scalar::ZERO);
    let total = mine + evil;
    let (cm, ce) = (mine.compress().to_bytes(), evil.compress().to_bytes());
    let hm = settle_core::commit::leaf_hash(&cm, "me", 1, &[0; 32], &[0; 32]);
    let root = Root {
        epoch: 1, closed_at: 0, height: 1, mask_level: None,
        commitment: total.compress().to_bytes(),
        hash: node_hash(1, &cm, &ce, &hm, &[0; 32]),
    };
    for claimed in [0u64, 900] {
        let p = InclusionProof {
            epoch: 1, seller: "me".into(), amount: 1000, seq: 1, head: [0; 32],
            blinding: r.to_bytes(), salt: [0; 32], position: 0,
            siblings: vec![Sibling { c: ce, h: [0; 32] }],
            range_proof: prove_siblings(&root, "me", 0, &[(claimed, r)]),
        };
        assert_eq!(verify_inclusion(&root, &p), Err(VerifyError::RangeProof));
    }
}

/// 금액이 같은 두 판매자에게 같은 잎을 보여 주고 한 명분만 장부에 넣는 공격.
#[test]
fn one_leaf_cannot_serve_two_sellers() {
    let t = tree(Scheme::Naive, 20);
    let root = &t.snapshot(1).unwrap().root;
    let mut p = t.prove(1, "s4").unwrap();
    p.seller = "s5".into();
    assert_eq!(verify_inclusion(root, &p), Err(VerifyError::RootMismatch));
}

#[test]
fn solvency_boundary_is_exact() {
    let t = tree(Scheme::Group { dummy: 0.0 }, 50);
    let s = t.snapshot(1).unwrap();
    let total = s.node.v; // 122,500
    let need = (total * 60).div_ceil(100);
    assert!(prove_solvency(&s.root, total, &s.node.r, need - 1, 60).is_none());
    let p = prove_solvency(&s.root, total, &s.node.r, need, 60).unwrap();
    verify_solvency(&s.root, need, 60, &p).unwrap();
    // 은행이 서명한 잔액이나 의무 비율이 다르면 같은 증명을 쓸 수 없다.
    assert!(verify_solvency(&s.root, need - 1, 60, &p).is_err());
    assert!(verify_solvency(&s.root, need, 80, &p).is_err());
    // 총액을 낮춰 말해도 루트 커밋먼트와 어긋나 통하지 않는다.
    let lie = prove_solvency(&s.root, total / 2, &s.node.r, need / 2, 60).unwrap();
    assert!(verify_solvency(&s.root, need / 2, 60, &lie).is_err());
}

/// 묶음 갱신에서 묶음 밖 형제는 매 회차 모두 달라 보여야 하고, 거래 없는 묶음 안은 그대로여야 한다.
#[test]
fn group_scheme_hides_everything_above_group() {
    let mut t = tree(Scheme::Group { dummy: 0.0 }, 200);
    t.close(2, 2000, vec![e(0, 1, 2)]).unwrap();
    let me = 0u32;
    let my_group = t.position(1, me).unwrap() >> 5;
    for i in 0..200u32 {
        let (a, b) = (t.siblings(1, i).unwrap(), t.siblings(2, i).unwrap());
        assert_eq!(a.len(), 11);
        let same_group = t.position(1, i).unwrap() >> 5 == my_group;
        for l in 0..5 {
            assert_eq!(a[l].c != b[l].c, same_group, "묶음 안 {l}");
        }
        for l in 5..11 {
            assert_ne!(a[l].c, b[l].c, "묶음 위 {l}");
        }
    }
}

#[test]
fn rebuild_changes_every_sibling_and_naive_leaks() {
    let mut t = tree(Scheme::Rebuild, 100);
    t.close(2, 2000, vec![]).unwrap();
    for (a, b) in t.siblings(1, 5).unwrap().iter().zip(t.siblings(2, 5).unwrap()) {
        assert_ne!(a.c, b.c);
    }
    let mut t = tree(Scheme::Naive, 100);
    t.close(2, 2000, vec![e(9, 1, 2)]).unwrap();
    let diff = t.siblings(1, 5).unwrap().iter().zip(t.siblings(2, 5).unwrap()).filter(|(a, b)| a.c != b.c).count();
    assert_eq!(diff, 1, "거래한 판매자가 속한 형제 하나만 바뀐다");
}

#[test]
fn bad_input_leaves_state_untouched() {
    let mut t = tree(Scheme::Naive, 10);
    assert!(matches!(t.close(1, 0, vec![]), Err(TreeError::EpochOrder(1, 1))));
    assert!(matches!(t.close(2, 0, vec![e(1, 9, 9), e(1, 8, 8)]), Err(TreeError::Duplicate(_))));
    assert!(matches!(t.close(2, 0, (0..2000).map(|i| e(i, 1, 1)).collect()), Err(TreeError::Full(_))));
    assert_eq!(t.len(), 10);
    t.close(2, 0, vec![]).unwrap();
    assert_eq!(t.prove(2, "s1").unwrap().amount, 100);
}

#[test]
fn opening_matches_root_and_detects_edits() {
    for s in SCHEMES {
        let mut t = tree(s, 100);
        t.close(2, 2000, vec![e(3, 5, 2)]).unwrap();
        let snap = t.snapshot(2).unwrap();
        let mut items = open_all(&t, snap);
        let claims = verify_opening(&snap.root, &items).unwrap();
        assert_eq!(claims.len(), 99); // s0은 0원
        assert_eq!(claims.iter().map(|c| c.amount).sum::<u64>(), snap.node.v);
        for it in items.iter_mut() {
            if let Item::Leaf { amount, seller, .. } = it {
                if seller == "s9" {
                    *amount -= 1;
                }
            }
        }
        assert_eq!(verify_opening(&snap.root, &items).unwrap_err(), OpenError::RootMismatch);
        items.pop();
        assert_eq!(verify_opening(&snap.root, &items).unwrap_err(), OpenError::Malformed);
    }
}

/// 버린 회차를 되살리면 공개했던 루트와 증명 내용이 그대로 나와야 한다.
#[test]
fn dropped_epoch_is_revived_identically() {
    let mut t = tree(Scheme::Rebuild, 50);
    t.close(2, 2000, vec![e(3, 5, 2), e(60, 9, 1)]).unwrap();
    t.close(3, 3000, vec![e(3, 6, 3), e(70, 1, 1)]).unwrap();
    let before = t.prove(2, "s3").unwrap();
    let root = t.snapshot(2).unwrap().root.clone();
    t.keep_last(1);
    assert!(matches!(t.prove(2, "s3"), Err(TreeError::UnknownEpoch(2))));
    let snap = t.revive(2).unwrap();
    t.restore(snap, 2);
    let after = t.prove(2, "s3").unwrap();
    assert_eq!(t.snapshot(2).unwrap().root, root);
    assert_eq!((after.amount, after.position, after.salt), (5, before.position, before.salt));
    verify_inclusion(&root, &after).unwrap();
    assert!(matches!(t.prove(2, "s70"), Err(TreeError::UnknownSeller(_))));
    let one = t.revive(1).unwrap();
    t.restore(one, 2);
    assert!(t.snapshot(1).is_ok() && t.snapshot(2).is_err() && t.snapshot(3).is_ok());

    let mut naive = tree(Scheme::Naive, 10);
    naive.close(2, 2000, vec![]).unwrap();
    assert!(matches!(naive.revive(1), Err(TreeError::UnknownEpoch(1))));
}

#[test]
fn commitment_is_canonical_point() {
    let t = tree(Scheme::Naive, 3);
    assert!(CompressedRistretto(t.snapshot(1).unwrap().root.commitment).decompress().is_some());
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(300))]
    #[test]
    fn allocation_is_exact_and_fair(amounts in proptest::collection::vec(1u64..10_000_000_000_000, 1..60), pct in 0u64..130) {
        let claims: Vec<Claim> = amounts.iter().enumerate().map(|(i, a)| Claim { seller: format!("s{i:03}"), amount: *a, ticket: [0; 32] }).collect();
        let total: u64 = amounts.iter().sum();
        let fund = (total as u128 * pct as u128 / 100) as u64;
        let out = allocate(&claims, fund);
        proptest::prop_assert_eq!(out.iter().sum::<u64>(), fund.min(total));
        for (c, o) in claims.iter().zip(&out) {
            proptest::prop_assert!(*o <= c.amount);
            // 비율대로 나눈 값과 1원 이상 차이 나지 않는다.
            let exact = c.amount as u128 * fund.min(total) as u128 / total as u128;
            proptest::prop_assert!((*o as u128) == exact || (*o as u128) == exact + 1);
        }
        let mut rev = claims.clone();
        rev.reverse();
        let mut o2 = allocate(&rev, fund);
        o2.reverse();
        proptest::prop_assert_eq!(out, o2);
    }
}
