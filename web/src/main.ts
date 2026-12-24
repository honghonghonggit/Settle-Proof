import "pretendard/dist/web/variable/pretendardvariable-dynamic-subset.css";
import "./style.css";
import { judgeFile, loadVerifier, PG_URL, SellerApp, type Checked, type Payout, type Verdict } from "./verify";

interface Shop { id: string; name: string; token: string; balance: number }
interface EpochRow { epoch: number; closedAt: number; total: number; balance: number; returned: number; solvent: boolean }
interface DemoState { shops: Shop[]; epochs: EpochRow[]; armed: Record<string, string> }

const app = document.querySelector<HTMLDivElement>("#app")!;
const won = (n: number) => `${n.toLocaleString("ko-KR")}원`;
const esc = (s: string) => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const time = (t: number) => new Date(t).toLocaleString("ko-KR", { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit" });

let demo: DemoState | null = null;
let shop: Shop | null = null;
let seller: SellerApp | null = null;
/** 시연용으로 세 가게의 앱을 모두 돌린다. 장부 그림의 금액도 이 앱들이 검증한 증명에서 나온다. */
const apps = new Map<string, SellerApp>();
let payout: Payout | null = null;
let picked: number | null = null;
let error = "";
let busy = false;
let last = "";
let verdict: Verdict | null = null;

/** 마감 시각까지 받은 영수증으로 계산한, 장부에 있어야 할 금액. */
const owedAt = (c: Checked, s = seller!) => s.receipts.filter((r) => r.receipt.at <= c.closedAt).at(-1)?.receipt.balance ?? 0;
const mineBad = (c: Checked) => c.mine !== null && c.mine.outcome !== "consistent";

/** 판정기의 문장은 증거 문서용이라 화면에서는 쉬운 말로 바꾼다. 모르는 코드는 원문을 그대로 보인다. */
function plain(v: Verdict): string {
  const texts: Record<string, string> = {
    OK: "내 영수증과 장부의 금액이 같아요.",
    NO_PROOF: "거래가 있는데 결제대행사가 증명을 주지 않았어요.",
    AMOUNT_MISMATCH: `${v.reason.replace("인데 장부에는", "인데, 장부에는")}으로 적혀 있어요.`,
  };
  const missing = v.reason.match(/발급된 (.+) 거래가 장부에 없음/);
  return missing ? `마감 전에 받은 ${missing[1]} 영수증의 거래가 장부에 없어요.` : texts[v.code] ?? v.reason;
}

/** 가장 급한 소식 하나를 고른다. */
function headline(): { tone: "ok" | "bad" | "warn"; title: string; body: string } {
  const s = seller!;
  const now = s.checked.at(-1);
  if (s.problem) return { tone: "bad", title: "확인을 멈췄어요", body: s.problem };
  if (payout) {
    return { tone: "warn", title: `${won(payout.paid)}을 돌려받아요`, body: `결제대행사가 파산해 은행에 남은 돈을 나눴어요. 원래 받을 돈은 ${won(payout.claim)}이에요.` };
  }
  if (!now) return { tone: "warn", title: "아직 마감한 장부가 없어요", body: "첫 마감이 끝나면 내 돈이 들어 있는지 확인해요." };
  if (mineBad(now)) {
    const gap = now.mine!.shortfall;
    return { tone: "bad", title: gap ? `장부에서 ${won(gap)}이 빠졌어요` : "장부가 내 영수증과 달라요", body: plain(now.mine!) };
  }
  if (!now.custody.ok) {
    return {
      tone: "bad", title: "은행에 맡긴 돈이 모자라요",
      body: now.returned > 0
        ? `결제대행사가 ${won(now.returned)}을 빼 썼다가 마감 전에 채웠어요.`
        : "결제대행사가 줄 돈의 60%도 맡겨 두지 않았어요.",
    };
  }
  const past = s.checked.filter((c) => mineBad(c) || !c.custody.ok);
  if (past.length) {
    const p = past.at(-1)!;
    return { tone: "warn", title: `지금은 맞지만 ${p.epoch}번째 마감이 이상했어요`, body: mineBad(p) ? plain(p.mine!) : "그때 은행에 맡긴 돈이 모자랐어요." };
  }
  return { tone: "ok", title: "내 돈이 그대로 있어요", body: `받을 돈 ${won(now.amount ?? 0)}이 장부에 정확히 적혀 있어요.` };
}

const ICON = {
  ok: `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>`,
  bad: `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/></svg>`,
  warn: `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 5.5v8M12 18v.5"/></svg>`,
};

function bar(label: string, amount: number, max: number, cls = "", missing = 0) {
  const w = (n: number) => `${max > 0 ? (100 * n) / max : 0}%`;
  return `<div class="bar ${cls}"><div class="bar-label"><span>${label}</span><b>${won(amount)}</b></div>
    <div class="track"><i style="width:${w(amount)}"></i>${missing > 0 ? `<em style="width:${w(missing)}"></em>` : ""}</div></div>`;
}

function check(ok: boolean | null, title: string, text: string) {
  const tone = ok === null ? "none" : ok ? "ok" : "bad";
  return `<li class="check ${tone}"><span class="dot">${ok === null ? "–" : ICON[ok ? "ok" : "bad"]}</span><div><b>${title}</b><p>${text}</p></div></li>`;
}

/** 눌러 볼 장면. 제목, 설명, 결제대행사가 노리는 것. */
const SCENES: Record<string, { title: string; note: (shop: string) => string; steps: (q: string) => string[]; cheat?: boolean }> = {
  honest: { title: "정직하게 마감", note: () => "하루 장사를 하고 장부에 그대로 적어요", steps: () => ["day", "close"] },
  hide: { title: "거래 지우기", note: (n) => `${n}의 새 매출을 장부에서 빼요`, steps: (q) => [`sale?${q}`, `cheat/hide?${q}`, "close"], cheat: true },
  lower: { title: "금액 줄이기", note: (n) => `${n}에 줄 돈을 10분의 1로 적어요`, steps: (q) => [`sale?${q}`, `cheat/lower?${q}`, "close"], cheat: true },
  embezzle: { title: "맡긴 돈 빼 쓰기", note: () => "은행에 맡긴 돈의 절반을 가져가요", steps: () => ["embezzle", "close"], cheat: true },
  window: { title: "잠깐만 채워 놓기", note: () => "빼 쓰다가 검사 직전에만 돌려놔요", steps: () => ["embezzle", "refill", "close"], cheat: true },
  liquidate: { title: "파산하기", note: () => "남은 돈을 가게에 나눠요. 되돌릴 수 없어요", steps: () => ["liquidate"], cheat: true },
};
/** 장면을 한 단계씩 해 볼 때 쓰는 작은 버튼. */
const SINGLE: Record<string, { title: string; steps: (q: string) => string[] }> = {
  day: { title: "하루 장사", steps: () => ["day"] },
  close: { title: "장부 마감", steps: () => ["close"] },
  payout: { title: "내 가게에 정산금 지급", steps: (q) => [`payout?${q}`] },
};

function scenes(): string {
  return `<section class="scenes" aria-labelledby="scenes-title">
    <h2 id="scenes-title"><span class="step">1</span>결제대행사가 되어 속여 보세요</h2>
    <div class="cards">${Object.entries(SCENES).map(([id, x]) => `
      <button data-act="${id}" class="${x.cheat ? "cheat" : "fair"}" ${last === id ? `aria-current="true"` : ""} ${busy ? "disabled" : ""}>
        <b>${x.title}</b><small>${esc(x.note(shop!.name))}</small></button>`).join("")}</div>
    <p class="single">한 단계씩 하려면 ${Object.entries(SINGLE).map(([id, x]) =>
      `<button data-act="${id}" ${busy ? "disabled" : ""}>${x.title}</button>`).join("")}</p>
  </section>`;
}

/** 결제대행사 안쪽. 겉으로 멀쩡해 보인다는 것을 보여 준다. */
function ledgerView(): string {
  const e = demo!.epochs.at(-1);
  if (!e) return "";
  let named = 0;
  const rows = demo!.shops.map((x) => {
    const app = apps.get(x.id)!;
    const c = app.checked.at(-1);
    const wrote = c?.amount ?? 0;
    const owed = c ? owedAt(c, app) : 0;
    named += wrote;
    return `<tr class="${wrote === owed ? "" : "forged"}"><th scope="row">${esc(x.name)}${x.id === shop!.id ? `<span class="me">내 가게</span>` : ""}</th>
      <td>${wrote === owed ? "" : `<s><span class="sr">원래 </span>${won(owed)}</s>`}<b>${won(wrote)}</b></td></tr>`;
  }).join("");
  const ratio = Math.floor((100 * e.balance) / Math.max(e.total, 1));
  const fine = ratio >= 60;
  return `<section class="ledger" aria-labelledby="ledger-title">
    <h2 id="ledger-title">결제대행사의 장부</h2>
    <p class="sub">판매자는 이 장부를 볼 수 없어요.</p>
    <table><caption class="sr">${e.epoch}번째 마감 때 적은 가게별 줄 돈</caption><tbody>${rows}
      <tr><th scope="row">다른 가게들</th><td><b>${won(e.total - named)}</b></td></tr></tbody>
      <tfoot><tr><th scope="row">가게에 줄 돈</th><td>${won(e.total)}</td></tr>
      <tr><th scope="row">은행에 맡긴 돈</th><td>${won(e.balance)}</td></tr></tfoot></table>
    <div class="gauge ${fine ? "ok" : "bad"}" role="img" aria-label="줄 돈의 ${ratio}%를 맡김, 의무는 60%"><i style="width:${Math.min(100, ratio)}%"></i><u></u></div>
    <p class="gauge-text"><span>법이 정한 최소 60%</span></p>
    <p class="surface ${fine ? "" : "bad"}"><b>은행 잔액만 보면</b>${fine ? `줄 돈의 ${ratio}%가 있어 문제없어 보여요.` : `줄 돈의 ${ratio}%뿐이라 모자라요.`}</p>
  </section>`;
}

function sellerView(): string {
  const s = seller!;
  const h = headline();
  const now = s.checked.at(-1);
  const sel = s.checked.find((c) => c.epoch === picked) ?? now;
  const waiting = s.receipts.filter((r) => r.receipt.at > (now?.closedAt ?? 0));
  const kinds: Record<string, string> = { SALE: "판매", REFUND: "환불", PAYOUT: "정산 받음" };
  return `
  <section class="phone" aria-labelledby="seller-title" ${busy ? `aria-busy="true"` : ""}>
    <header><h2 id="seller-title">내 가게 앱</h2>
      <div class="shops" role="group" aria-label="가게 선택">${demo!.shops.map((x) =>
        `<button data-shop="${x.id}" aria-pressed="${x.id === shop!.id}">${esc(x.name)}</button>`).join("")}</div></header>
    <div class="headline ${h.tone}" role="status">
      <span class="badge">${ICON[h.tone]}</span>
      <div><h1>${esc(h.title)}</h1><p>${esc(h.body)}</p></div>
    </div>
    ${waiting.length ? `<p class="waiting">새 영수증 ${waiting.length}건은 다음 장부 마감 때 확인해요.</p>` : ""}
    ${sel ? detail(sel) : ""}
    <h3>지난 마감 기록</h3>
    <div class="epochs">${s.checked.slice(-8).map((c) => {
      const bad = mineBad(c) || !c.custody.ok;
      return `<button data-epoch="${c.epoch}" class="${bad ? "bad" : "ok"}" aria-pressed="${c.epoch === sel?.epoch}" title="${time(c.closedAt)} 마감">
        <span class="dot">${ICON[bad ? "bad" : "ok"]}</span>${c.epoch}번째<small>${bad ? "이상함" : "정상"}</small></button>`;
    }).join("")}</div>
    <details class="more"><summary>내 영수증 보기</summary>
      <ul class="receipts">${s.receipts.slice(-5).reverse().map((r) => `
        <li><span>${kinds[r.receipt.kind]}</span><time>${time(r.receipt.at)}</time><b>${r.receipt.amount > 0 ? "+" : ""}${won(r.receipt.amount)}</b></li>`).join("")}</ul></details>
    ${sel?.siblings.length ? `<details class="more"><summary>다른 가게의 매출도 보이나요?</summary><p>아니요. 총액을 맞춰 보는 데 쓰는 암호값만 받아요.</p><code>${sel.siblings.slice(0, 2).join("<br>")}<br>외 ${sel.siblings.length - 2}개</code></details>` : ""}
  </section>`;
}

/** 고른 마감에서 영수증과 장부를 나란히 견준다. */
function detail(c: Checked): string {
  const owed = owedAt(c);
  const wrote = c.amount ?? 0;
  const max = Math.max(owed, wrote);
  const custody = c.custody.ok ? "줄 돈의 60%를 넘게 맡겼다는 증명을 확인했어요."
    : c.returned > 0 ? `잠깐 채운 ${won(c.returned)}을 빼면 60%가 안 돼요.` : "60%를 맡겼다는 증명을 내지 못했어요.";
  return `<div class="compare">
    <h3>${c.epoch}번째 마감에서 확인한 것</h3>
    ${bar("내 영수증을 더한 돈", owed, max)}
    ${bar("장부에 적힌 내 돈", wrote, max, mineBad(c) ? "wrong" : "", owed - wrote)}
    <ul class="checks">
      ${check(c.mine && !mineBad(c), "내 돈이 장부에 그대로 있나요?", c.mine ? esc(plain(c.mine)) : "이때는 내 거래가 없었어요.")}
      ${check(c.custody.ok, "은행에 맡긴 돈이 충분한가요?", custody)}
    </ul>
    ${c.evidence ? `<div class="next"><button id="judge-now" class="danger">누구 잘못인지 판정하기</button><button id="evidence" class="ghost">증거 파일 저장</button></div>` : ""}
  </div>`;
}

const VERDICTS: Record<string, string> = {
  pgFault: "결제대행사 잘못이에요", consistent: "장부에 문제가 없어요",
  invalidEvidence: "증거로 쓸 수 없어요", pgMustProduceReceipt: "결제대행사가 영수증을 내야 해요",
};

function judgeView(): string {
  const v = verdict;
  const tone = v?.outcome === "pgFault" ? "bad" : v?.outcome === "consistent" ? "ok" : "warn";
  return `<section class="judge" aria-labelledby="judge-title">
    <div><h2 id="judge-title"><span class="step">3</span>다툼이 나면 증거로 가려요</h2>
    <p>결제대행사가 서명한 영수증과 장부가 서로 어긋나면 발뺌할 수 없어요. 누구든 증거 파일만 있으면 서버에 묻지 않고 판정할 수 있어요.</p></div>
    <label class="pick"><input id="file" type="file" accept="application/json" /><span>증거 파일 고르기</span></label>
    <div id="verdict" role="status">${v ? `<div class="headline ${tone}"><span class="badge">${ICON[tone]}</span><div><h1>${VERDICTS[v.outcome]}</h1><p>${esc(plain(v))}${v.shortfall ? ` 빠진 돈은 ${won(v.shortfall)}이에요.` : ""}</p></div></div>` : ""}</div>
  </section>`;
}

const intro = `<header class="top"><p class="brand">Settle-Proof</p>
  <p class="ask">결제대행사가 장부에서 내 돈을 지우면, 알 수 있을까요?</p>
  <p>손님이 카드로 낸 돈은 결제대행사가 받아 뒀다가 며칠 뒤 가게에 줘요. 이 돈이 <b>정산금</b>이에요. 가게가 직접 장부를 확인하는 앱을 만들었어요.</p></header>`;

function render() {
  const focus = (document.activeElement as HTMLElement | null)?.dataset;
  if (!demo || !shop || !seller) {
    app.innerHTML = `${intro}<main><p class="loading">${error ? esc(error) : "장부를 불러오는 중이에요."}</p>${judgeView()}</main>`;
  } else {
    app.innerHTML = `${intro}<main>${scenes()}${error ? `<p class="error" role="alert">${esc(error)}</p>` : ""}
      <h2 class="result"><span class="step">2</span>내 가게 앱이 알아채는지 보세요</h2>
      <div class="pair">${ledgerView()}${sellerView()}</div>${judgeView()}</main>`;
  }
  bind();
  // 화면을 통째로 다시 그리므로 키보드 위치를 되돌린다.
  for (const k of ["act", "shop", "epoch"]) {
    if (focus?.[k]) document.querySelector<HTMLElement>(`[data-${k}="${focus[k]}"]`)?.focus({ preventScroll: true });
  }
}

function showVerdict(v: Verdict) {
  verdict = v;
  render();
  document.querySelector("#verdict")!.scrollIntoView({ block: "nearest" });
}

function bind() {
  document.querySelectorAll<HTMLButtonElement>("[data-shop]").forEach((x) => x.addEventListener("click", () => {
    if (busy || x.dataset.shop === shop!.id) return;
    choose(demo!.shops.find((s) => s.id === x.dataset.shop)!);
    void run(async () => {});
  }));
  document.querySelectorAll<HTMLButtonElement>("[data-epoch]").forEach((x) => x.addEventListener("click", () => {
    picked = Number(x.dataset.epoch);
    verdict = null;
    render();
  }));
  const chosen = () => seller!.checked.find((x) => x.epoch === picked) ?? seller!.checked.at(-1)!;
  document.querySelector("#judge-now")?.addEventListener("click", () => showVerdict(judgeFile(JSON.stringify(chosen().evidence))));
  document.querySelector("#evidence")?.addEventListener("click", () => {
    const c = chosen();
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([JSON.stringify(c.evidence, null, 2)], { type: "application/json" }));
    a.download = `증거-${seller!.seller}-${c.epoch}번째-마감.json`;
    a.click();
    URL.revokeObjectURL(a.href);
  });
  document.querySelectorAll<HTMLButtonElement>("[data-act]").forEach((x) => x.addEventListener("click", () => run(() => act(x.dataset.act!), x.dataset.act)));
  document.querySelector<HTMLInputElement>("#file")?.addEventListener("change", async (e) => {
    const f = (e.target as HTMLInputElement).files?.[0];
    if (!f) return;
    await loadVerifier();
    showVerdict(judgeFile(await f.text()));
  });
}

async function post(path: string) {
  const r = await fetch(`${PG_URL}/demo/${path}`, { method: "POST" });
  if (!r.ok) throw new Error((await r.json().catch(() => null))?.message ?? `요청 실패 (${r.status})`);
}

async function act(name: string) {
  const q = `seller=${encodeURIComponent(shop!.id)}`;
  for (const s of (SCENES[name] ?? SINGLE[name]).steps(q)) await post(s);
}

function choose(s: Shop) {
  shop = s;
  seller = apps.get(s.id)!;
  payout = null;
  picked = null;
  verdict = null;
}

async function run(work: () => Promise<void>, name?: string) {
  if (busy) return;
  busy = true;
  verdict = null;
  if (name) last = name;
  error = "";
  render();
  try {
    await work();
  } catch (e) {
    const m = (e as Error).message;
    error = m.includes("청산") ? "이미 파산해서 더 할 수 없어요. 처음부터 보려면 bash scripts/demo.sh reset을 실행하세요." : m;
  }
  try {
    const r = await fetch(`${PG_URL}/demo/state`);
    if (!r.ok) throw new Error("결제대행사 서버를 demo 프로필로 켜야 해요.");
    demo = await r.json();
    for (const x of demo!.shops) if (!apps.has(x.id)) apps.set(x.id, new SellerApp(x.id, x.token));
    if (!shop) choose(demo!.shops[0]);
    for (const a of apps.values()) await a.sync();
    payout = await seller!.payout();
    picked = null;
  } catch (e) {
    error ||= e instanceof TypeError ? "서버에 연결하지 못했어요. 서버가 켜져 있는지 확인해 주세요." : (e as Error).message;
  }
  busy = false;
  render();
  // 좁은 화면에서는 결과가 버튼 아래로 밀려 보이지 않으므로 데려간다.
  if (name && matchMedia("(max-width: 960px)").matches) document.querySelector(".result")?.scrollIntoView();
}

render();
void run(async () => {});
