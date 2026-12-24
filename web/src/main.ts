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
let payout: Payout | null = null;
let picked: number | null = null;
let error = "";
let busy = false;
let doing = "";
let did = "아직 아무 일도 없었어요. 아래에서 하나 눌러 보세요.";

/** 마감 시각까지 받은 영수증으로 계산한, 장부에 있어야 할 금액. */
const owedAt = (c: Checked) => seller!.receipts.filter((r) => r.receipt.at <= c.closedAt).at(-1)?.receipt.balance ?? 0;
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
  const last = s.checked.at(-1);
  if (s.problem) return { tone: "bad", title: "확인을 멈췄어요", body: s.problem };
  if (payout) {
    return { tone: "warn", title: `${won(payout.paid)}을 돌려받아요`, body: `결제대행사가 멈춰 예치금을 나눴어요. 받을 돈은 ${won(payout.claim)}이었어요.` };
  }
  if (!last) return { tone: "warn", title: "아직 마감한 장부가 없어요", body: "첫 마감이 끝나면 내 정산금이 들어 있는지 확인해요." };
  if (mineBad(last)) {
    const gap = last.mine!.shortfall;
    return { tone: "bad", title: gap ? `장부에서 ${won(gap)}이 빠졌어요` : "장부가 내 영수증과 달라요", body: plain(last.mine!) };
  }
  if (!last.custody.ok) {
    return {
      tone: "bad", title: "맡겨 둔 돈이 모자라요",
      body: last.returned > 0
        ? `결제대행사가 ${won(last.returned)}을 빼 썼다가 마감 전에 채웠어요. 이 돈을 빼면 의무 비율에 못 미쳐요.`
        : "의무 비율을 지켰다는 증명을 결제대행사가 내지 못했어요.",
    };
  }
  const past = s.checked.filter((c) => mineBad(c) || !c.custody.ok);
  if (past.length) {
    const p = past.at(-1)!;
    return { tone: "warn", title: `지금은 맞지만 ${p.epoch}회차에 문제가 있었어요`, body: mineBad(p) ? plain(p.mine!) : "그 회차에 맡겨 둔 돈이 모자랐어요." };
  }
  return { tone: "ok", title: `${won(last.amount ?? 0)}이 장부에 들어 있어요`, body: `${last.epoch}회차까지 영수증과 장부, 은행 예치금을 이 기기에서 직접 확인했어요.` };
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

function sellerView(): string {
  const s = seller!;
  const h = headline();
  const last = s.checked.at(-1);
  const sel = s.checked.find((c) => c.epoch === picked) ?? last;
  const waiting = s.receipts.filter((r) => r.receipt.at > (last?.closedAt ?? 0));
  const kinds: Record<string, string> = { SALE: "판매", REFUND: "환불", PAYOUT: "정산 받음" };
  return `
  <section class="phone" aria-labelledby="seller-title">
    <header class="panel-head"><h2 id="seller-title">판매자 화면</h2><button id="sync" class="ghost">다시 확인</button></header>
    <div class="shops" role="group" aria-label="가게 선택">${demo!.shops.map((x) =>
      `<button data-shop="${x.id}" aria-pressed="${x.id === shop!.id}">${esc(x.name)}</button>`).join("")}</div>
    <div class="headline ${h.tone}" role="status">
      <span class="badge">${ICON[h.tone]}</span>
      <div><h1>${esc(h.title)}</h1><p>${esc(h.body)}</p></div>
    </div>
    ${waiting.length ? `<p class="waiting">아직 마감 전인 영수증이 ${waiting.length}건 있어요. 다음 장부 마감 때 확인해요.</p>` : ""}
    ${sel ? detail(sel) : ""}
    <h3>지금까지 확인한 회차</h3>
    <div class="epochs">${s.checked.slice(-8).map((c) => {
      const bad = mineBad(c) || !c.custody.ok;
      return `<button data-epoch="${c.epoch}" class="${bad ? "bad" : "ok"}" aria-pressed="${c.epoch === sel?.epoch}" title="${time(c.closedAt)} 마감">
        <span class="dot">${ICON[bad ? "bad" : "ok"]}</span>${c.epoch}회차<small>${bad ? "문제" : "정상"}</small></button>`;
    }).join("")}</div>
    <details class="more"><summary>최근 영수증 보기</summary>
      <ul class="receipts">${s.receipts.slice(-5).reverse().map((r) => `
        <li><span>${kinds[r.receipt.kind]}</span><time>${time(r.receipt.at)}</time><b>${r.receipt.amount > 0 ? "+" : ""}${won(r.receipt.amount)}</b></li>`).join("")}</ul></details>
    ${sel?.siblings.length ? `<details class="more"><summary>다른 판매자의 금액은 이렇게 가려져 보여요</summary><code>${sel.siblings.slice(0, 3).join("<br>")}<br>외 ${sel.siblings.length - 3}개</code></details>` : ""}
  </section>`;
}

/** 고른 회차에서 영수증과 장부를 나란히 견준다. */
function detail(c: Checked): string {
  const owed = owedAt(c);
  const wrote = c.amount ?? 0;
  const max = Math.max(owed, wrote);
  const custody = c.custody.ok ? "은행이 서명한 예치금이 의무 비율을 넘어요."
    : c.returned > 0 ? `빼 썼다가 채운 ${won(c.returned)}을 빼면 의무 비율에 못 미쳐요.` : "의무 비율을 지켰다는 증명이 없어요.";
  return `<div class="compare">
    <h3>${c.epoch}회차, 내가 가진 영수증과 장부 비교</h3>
    ${bar("내 영수증으로 계산한 돈", owed, max)}
    ${bar("장부에 적힌 돈", wrote, max, mineBad(c) ? "wrong" : "", owed - wrote)}
    <ul class="checks">
      ${check(c.mine && !mineBad(c), "내 돈이 장부에 그대로 있나요?", c.mine ? esc(plain(c.mine)) : "이 회차에는 내 거래가 없었어요.")}
      ${check(c.custody.ok, "맡겨 둔 돈이 충분한가요?", custody)}
    </ul>
    ${c.evidence ? `<button id="evidence" class="danger">증거 파일 저장</button><span class="hint">아래 판정기에 넣으면 누구 잘못인지 나와요.</span>` : ""}
  </div>`;
}

const ACTS: Record<string, [string, (shop: string) => string]> = {
  day: ["하루 장사", () => "가맹점들이 물건을 팔고 영수증을 받아요"],
  close: ["장부 마감", () => "증명을 만들고 은행 확인을 받아요"],
  payout: ["정산금 지급", (n) => `${n}에 전액을 보내요`],
  hide: ["거래 빼고 마감", (n) => `${n}의 새 거래를 장부에서 지워요`],
  lower: ["금액 줄이고 마감", (n) => `${n}의 금액을 10분의 1로 적어요`],
  embezzle: ["예치금 빼 쓰고 마감", () => "정산금의 절반을 자기 계좌로 옮겨요"],
  window: ["빼 쓰고 마감 직전에 채우기", () => "은행 잔액만 보면 정상이에요"],
  liquidate: ["결제대행사 파산", () => "남은 예치금을 나눠요. 되돌릴 수 없어요"],
};

function stage(): string {
  const e = demo!.epochs.at(-1);
  const b = (id: string, cls = "") =>
    `<button data-act="${id}" class="act ${cls}" ${busy ? "disabled" : ""}><b>${ACTS[id][0]}</b><small>${esc(ACTS[id][1](shop!.name))}</small></button>`;
  const ratio = e ? (100 * (e.balance - e.returned)) / Math.max(e.total, 1) : 0;
  return `
  <section class="stage" aria-labelledby="stage-title">
    <header class="panel-head"><h2 id="stage-title">결제대행사가 하는 일</h2></header>
    <p class="lead">버튼을 누르면 판매자 화면이 받은 증명만 보고 알아내요. 무엇을 눌렀는지는 전달되지 않아요.</p>
    <p class="did" role="status"><span>${busy && doing ? "진행 중" : "방금 한 일"}</span>${esc(busy && doing ? doing : did)}</p>
    <h3>정상 영업</h3>
    <div class="acts row">${b("day")}${b("close")}${b("payout")}</div>
    <h3>속여 보기</h3>
    <div class="acts">${b("hide", "cheat")}${b("lower", "cheat")}${b("embezzle", "cheat")}${b("window", "cheat")}${b("liquidate", "cheat")}</div>
    ${e ? `<div class="inside">
      <h3>${e.epoch}회차 장부 기준 예치 비율 <small>판매자는 못 봐요</small></h3>
      <div class="gauge ${ratio >= 60 ? "ok" : "bad"}"><i style="width:${Math.min(100, Math.max(0, ratio))}%"></i><u></u></div>
      <p class="gauge-text"><b>${Math.floor(ratio)}%</b><span>의무 60%</span></p>
      <dl><div><dt>판매자에게 줄 돈</dt><dd>${won(e.total)}</dd></div><div><dt>은행 예치금</dt><dd>${won(e.balance)}</dd></div>
      ${e.returned ? `<div><dt>빼 썼다가 채운 돈(제외)</dt><dd>-${won(e.returned)}</dd></div>` : ""}</dl></div>` : ""}
  </section>`;
}

function judgeView(): string {
  return `<section class="judge" aria-labelledby="judge-title">
    <div><h2 id="judge-title">증거 파일 판정기</h2>
    <p>분쟁이 나면 제3자가 증거 파일을 넣어 보는 곳이에요. 서버에 묻지 않고 이 브라우저에서 서명만 보고 판정해요.</p></div>
    <label class="pick"><input id="file" type="file" accept="application/json" /><span>증거 파일 고르기</span></label>
    <div id="verdict" role="status"></div>
  </section>`;
}

const intro = `<header class="top"><p class="brand">Settle-Proof</p><p>결제대행사가 내 정산금을 빼돌리면, 판매자의 브라우저가 스스로 알아내요.</p></header>`;

function render() {
  if (!demo || !shop || !seller) {
    app.innerHTML = `${intro}<main class="wait"><p>${error ? esc(error) : "장부를 불러오는 중이에요."}</p>${judgeView()}</main>`;
  } else {
    app.innerHTML = `${intro}${error ? `<p class="error" role="alert">${esc(error)}</p>` : ""}<main>${stage()}${sellerView()}${judgeView()}</main>`;
  }
  bind();
}

function bind() {
  document.querySelectorAll<HTMLButtonElement>("[data-shop]").forEach((x) => x.addEventListener("click", () => {
    if (busy || x.dataset.shop === shop!.id) return;
    choose(demo!.shops.find((s) => s.id === x.dataset.shop)!);
    void run(async () => {});
  }));
  document.querySelector("#sync")?.addEventListener("click", () => run(async () => {}));
  document.querySelectorAll<HTMLButtonElement>("[data-epoch]").forEach((x) => x.addEventListener("click", () => {
    picked = Number(x.dataset.epoch);
    render();
    document.querySelector<HTMLButtonElement>(`[data-epoch="${picked}"]`)?.focus();
  }));
  document.querySelector("#evidence")?.addEventListener("click", () => {
    const c = seller!.checked.find((x) => x.epoch === picked) ?? seller!.checked.at(-1)!;
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([JSON.stringify(c.evidence, null, 2)], { type: "application/json" }));
    a.download = `증거-${seller!.seller}-${c.epoch}회차.json`;
    a.click();
    URL.revokeObjectURL(a.href);
  });
  document.querySelectorAll<HTMLButtonElement>("[data-act]").forEach((x) => x.addEventListener("click", () => run(() => act(x.dataset.act!), x.dataset.act)));
  document.querySelector<HTMLInputElement>("#file")?.addEventListener("change", async (e) => {
    const f = (e.target as HTMLInputElement).files?.[0];
    if (!f) return;
    await loadVerifier();
    const v = judgeFile(await f.text());
    const title: Record<string, string> = {
      pgFault: "결제대행사 잘못이에요", consistent: "장부에 문제가 없어요",
      invalidEvidence: "증거로 쓸 수 없어요", pgMustProduceReceipt: "결제대행사가 영수증을 내야 해요",
    };
    document.querySelector("#verdict")!.innerHTML =
      `<div class="headline ${v.outcome === "pgFault" ? "bad" : v.outcome === "consistent" ? "ok" : "warn"}"><span class="badge">${ICON[v.outcome === "pgFault" ? "bad" : v.outcome === "consistent" ? "ok" : "warn"]}</span><div><h1>${title[v.outcome]}</h1><p>${esc(plain(v))}${v.shortfall ? ` 빠진 돈은 ${won(v.shortfall)}이에요.` : ""}</p></div></div>`;
  });
}

async function post(path: string) {
  const r = await fetch(`${PG_URL}/demo/${path}`, { method: "POST" });
  if (!r.ok) throw new Error((await r.json().catch(() => null))?.message ?? `요청 실패 (${r.status})`);
}

async function act(name: string) {
  const q = `seller=${encodeURIComponent(shop!.id)}`;
  const steps: Record<string, string[]> = {
    day: ["day"], close: ["close"], payout: [`payout?${q}`],
    hide: [`sale?${q}`, `cheat/hide?${q}`, "close"],
    lower: [`sale?${q}`, `cheat/lower?${q}`, "close"],
    embezzle: ["embezzle", "close"],
    window: ["embezzle", "refill", "close"],
    liquidate: ["liquidate"],
  };
  for (const s of steps[name]) await post(s);
}

function choose(s: Shop) {
  shop = s;
  seller = new SellerApp(s.id, s.token);
  payout = null;
  picked = null;
}

async function run(work: () => Promise<void>, name?: string) {
  if (busy) return;
  busy = true;
  doing = name ? ACTS[name][0] : "";
  error = "";
  render();
  try {
    await work();
    if (doing) did = doing;
  } catch (e) {
    error = (e as Error).message;
  }
  try {
    const r = await fetch(`${PG_URL}/demo/state`);
    if (!r.ok) throw new Error("결제대행사 서버를 demo 프로필로 켜야 해요.");
    demo = await r.json();
    if (!shop) choose(demo!.shops[0]);
    await seller!.sync();
    payout = await seller!.payout();
    picked = null;
  } catch (e) {
    error ||= e instanceof TypeError ? "서버에 연결하지 못했어요. 서버가 켜져 있는지 확인해 주세요." : (e as Error).message;
  }
  busy = false;
  render();
  // 좁은 화면에서는 결과가 버튼보다 위에 있어 보이지 않으므로 데려간다.
  if (name && matchMedia("(max-width: 960px)").matches) document.querySelector(".phone")?.scrollIntoView();
}

render();
void run(async () => {});
