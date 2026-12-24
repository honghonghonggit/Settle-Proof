#!/usr/bin/env python3
"""results/*.json에서 docs/RESULTS.md와 README의 결과 부분을 만든다. 수치를 손으로 적지 않기 위한 것."""
import json
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def load(name):
    return json.loads((ROOT / "results" / f"{name}.json").read_text(encoding="utf-8"))


def table(head, rows):
    out = ["| " + " | ".join(head) + " |", "|" + "---|" * len(head)]
    return "\n".join(out + ["| " + " | ".join(map(str, r)) + " |" for r in rows])


def sec(x):
    return f"{x * 1000:.0f}ms" if x < 1 else f"{x:.1f}초"


def spread(r):
    """중앙값과 5번의 최소~최대. 공유 서버에서 재서 흔들리는 폭을 함께 보인다."""
    return f"{sec(r['updateMedianSec'])} ({sec(min(r['updateSec']))}~{sec(max(r['updateSec']))})"


def pct(x, d=0):
    s = f"{x * 100:.{d}f}"
    return (s.removesuffix(".0") if d else s) + "%"


cost, proof, leak, detect, window, payout, dapol = (load(n) for n in ("cost", "proof", "leak", "detect", "window", "payout", "dapol"))
C = {(r["sellers"], r["activeRate"], r["scheme"]): r for r in cost["data"]}
L = {(r["world"], r["scheme"], r["colluders"]): r for r in leak["data"]["rows"]}
SCHEMES = ["rebuild", "naive", "cover20%", "group", "group+20%"]
LEAK_SCHEMES = ["rebuild", "naive", "cover20%", "cover50%", "group", "group+20%", "group+50%"]
BIG = max(r["sellers"] for r in cost["data"])
RATES = sorted({r["activeRate"] for r in cost["data"]})
SYB = sorted({r["colluders"] for r in leak["data"]["rows"]})
m = cost["machine"]


def acc(r):
    return f"{pct(r['balancedAccuracy'], 1)} ±{r['standardError'] * 100:.1f}"


parts = {}
parts["cost"] = table(
    ["방식"] + [f"거래한 판매자 {pct(x, 1)}" for x in RATES] + [f"{pct(RATES[1], 0)}일 때 보관 메모리"],
    [[s] + [spread(C[BIG, x, s]) for x in RATES] + [f"{C[BIG, RATES[1], s]['snapshotMb']:,.0f}MB"] for s in SCHEMES])
parts["scale"] = table(
    ["판매자 수"] + SCHEMES,
    [[f"{n:,}"] + [sec(C[n, RATES[1], s]["updateMedianSec"]) for s in SCHEMES] for n in sorted({r["sellers"] for r in cost["data"]})])
for w in ("quiet", "mixed"):
    parts[w] = table(
        ["방식", "다시 만든 잎(비용)"] + [f"공격자 {k}명" for k in SYB] + [f"90% 이상 털린 표적({SYB[-1]}명)"],
        [[s, pct(L[w, s, 1]["refreshedShare"])] + [acc(L[w, s, k]) for k in SYB] + [pct(L[w, s, SYB[-1]]["exposedShare"])] for s in LEAK_SCHEMES])
POL = {"fixedPeople": "정해진 사람만 매번", "todayOnly": "앱을 연 날의 회차만", "catchUp": "앱을 열면 밀린 회차까지"}
D = {(r["policy"], r["pgPicksQuietSellers"], r["openRate"], r["omitted"]): r for r in detect["data"]["rows"]}
parts["detect"] = table(
    ["확인 방법", "하루에 앱을 여는 비율", "1명 누락", "10명 누락", "100명 누락", "10명 누락, 안 보는 사람만 골라서"],
    [[POL[p], pct(o)] + [pct(D[p, False, o, k]["detectionRate"], 1) for k in (1, 10, 100)] + [pct(D[p, True, o, 10]["detectionRate"], 1)]
     for p in POL for o in (0.01, 0.05)])
CHK = {"announcedInstant": "예고된 시각의 잔액", "randomInstant": "예고 없는 시각의 잔액", "periodMinimum": "구간 최저 잔액", "excludeReturned": "되돌린 돈 제외(채택)"}
W = {(r["world"], r["check"], r["intervalMin"]): r for r in window["data"]["rows"]}
parts["window"] = table(
    ["확인 방식", "자기 계좌로 빼고 채우기: 들킬 확률", "유령 가맹점으로 위장: 들킬 확률", "정직한 PG에 잘못 울린 날"],
    [[CHK[c]] + [f"{pct(W[w, c, 1440][k], 1)} / {pct(W[w, c, 60][k], 1)}" for w, k in (("refill", "caught"), ("disguised", "caught"), ("honest", "alarmDays"))] for c in CHK])
parts["proof"] = table(
    ["판매자 수", "증명 만들기", "브라우저 밖 검증", "증명 크기", "예치 증명 만들기", "예치 증명 검증"],
    [[f"{r['sellers']:,}", f"{r['proveMs']:.0f}ms", f"{r['verifyMs']:.1f}ms", f"{r['proofBytes']:,}바이트", f"{r['solvencyProveMs']:.1f}ms", f"{r['solvencyVerifyMs']:.1f}ms"]
     for r in proof["data"] if r["scheme"] == "naive"])
parts["payout"] = table(
    ["판매자 수", "명부 재계산과 루트 대조", "배분 계산", "배분 합계 = 예치금"],
    [[f"{r['sellers']:,}", sec(r["verifySec"]), sec(r["allocateSec"]), "예" if r["paidEqualsFund"] else "아니오"] for r in payout["data"]])
P = {r["sellers"]: r for r in proof["data"] if r["scheme"] == "naive"}
dp = dapol["proof"]
parts["dapolBuild"] = table(
    ["판매자 수", "DAPOL+ 0.4.0", "이 프로젝트 (rebuild)"],
    [[f"{r['sellers']:,}", sec(r["dapolSec"]), sec(r["oursSec"])] for r in dapol["build"]])
parts["dapolProof"] = table(
    ["구현", "증명 만들기", "검증", "증명 크기"],
    [[name, f"{dp[k]['proveMs']:.0f}ms", f"{dp[k]['verifyMs']:.1f}ms", f"{dp[k]['bytes']:,}바이트"]
     for name, k in (("DAPOL+ 0.4.0", "dapol"), ("이 프로젝트", "ours"))])

n, g, cv = (C[BIG, RATES[1], s]["updateMedianSec"] for s in ("naive", "group", "cover20%"))
rb = C[BIG, RATES[1], "rebuild"]["updateMedianSec"]
q = lambda s: L["quiet", s, SYB[-1]]
fields = dict(
    parts, big=f"{BIG:,}", rate=pct(RATES[1]), cpu=m["cpu"], threads=m["threads"], leakN=f"{leak['data']['sellers']:,}",
    trials=leak["data"]["seeds"] * leak["data"]["targets"], syb=SYB[-1], sybShare=pct(SYB[-1] / leak["data"]["sellers"]),
    link=leak["data"]["linkEpochs"], spy=leak["data"]["spyEpochs"], naiveSec=sec(n), rebuildSec=sec(rb), coverSec=sec(cv), groupSec=sec(g),
    speedup=f"{rb / n:.0f}", naiveAcc=pct(q("naive")["balancedAccuracy"]), naiveExp=pct(q("naive")["exposedShare"]),
    coverAcc=pct(q("cover20%")["balancedAccuracy"]), cover50Acc=pct(q("cover50%")["balancedAccuracy"]),
    groupAcc=pct(q("group")["balancedAccuracy"]), groupCost=pct(q("group")["refreshedShare"]),
    group50Acc=pct(q("group+50%")["balancedAccuracy"]), group50Cost=pct(q("group+50%")["refreshedShare"]),
    mixGroupCost=pct(L["mixed", "group", SYB[-1]]["refreshedShare"]),
    minAlarm=pct(W["honest", "periodMinimum", 1440]["alarmDays"], 1), windowTrials=f"{window['data']['trials']:,}", sellersD=f"{detect['data']['sellers']:,}", trialsD=f"{detect['data']['trials']:,}",
    never=pct(detect["data"]["neverOpen"]),
    fixedSmart=pct(D["fixedPeople", True, 0.01, 10]["detectionRate"]), catchSmart=pct(D["catchUp", True, 0.01, 10]["detectionRate"]),
    todaySmart=pct(D["todayOnly", True, 0.01, 10]["detectionRate"]),
    dapolN=f"{dp['sellers']:,}", dapolH=dp["height"],
    proveMs=f"{P[BIG]['proveMs']:.0f}", verifyMs=f"{P[BIG]['verifyMs']:.0f}", proofBytes=f"{P[BIG]['proofBytes']:,}",
    payoutSec=sec(next(r["verifySec"] + r["allocateSec"] for r in payout["data"] if r["sellers"] == BIG)),
)


def fill(t):
    return re.sub(r"\{\{(\w+)\}\}", lambda k: str(fields[k.group(1)]), t)


tpl = (ROOT / "docs/RESULTS.template.md").read_text(encoding="utf-8")
(ROOT / "docs/RESULTS.md").write_text("<!-- scripts/make-results-doc.py가 만든 파일. 직접 고치지 않는다. -->\n" + fill(tpl), encoding="utf-8")
readme = ROOT / "README.md"
if readme.exists():
    summary = fill((ROOT / "docs/README-results.template.md").read_text(encoding="utf-8")).strip()
    s = readme.read_text(encoding="utf-8")
    s = re.sub(r"(<!-- results:start -->\n).*?(<!-- results:end -->)", lambda k: k.group(1) + summary + "\n" + k.group(2), s, flags=re.S)
    readme.write_text(s, encoding="utf-8")
print("docs/RESULTS.md, README.md 갱신")
