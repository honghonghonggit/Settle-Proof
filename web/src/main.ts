import "pretendard/dist/web/variable/pretendardvariable-dynamic-subset.css";
import "./style.css";
import { judgeFile, loadVerifier, PG_URL, SellerApp, type Checked, type Payout } from "./verify";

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

const mineBad = (c: Checked) => c.mine !== null && c.mine.outcome !== "consistent";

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
    return { tone: "bad", title: gap ? `장부에서 ${won(gap)}이 빠졌어요` : "장부가 내 영수증과 달라요", body: last.mine!.reason };
  }
  if (!last.custody.ok) {
    return {
      tone: "bad", title: "맡겨 둔 돈이 모자라요",
      body: last.returned > 0
        ? `결제대행사가 ${won(last.returned)}을 빼 썼다가 마감 전에 채웠어요. 이 돈을 빼면 의무 비율에 못 미쳐요.`
        : last.custody.reason,
    };
  }
  const past = s.checked.filter((c) => mineBad(c) || !c.custody.ok);
  if (past.length) {
    const p = past.at(-1)!;
    return { tone: "warn", title: `지금은 맞지만 ${p.epoch}회차에 문제가 있었어요`, body: mineBad(p) ? p.mine!.reason : "그 회차에 맡겨 둔 돈이 모자랐어요." };
  }
  return { tone: "ok", title: `${won(last.amount ?? 0)}이 장부에 들어 있어요`, body: `${last.epoch}회차까지 영수증과 장부, 은행 예치금을 이 기기에서 직접 확인했어요.` };
}

function cell(ok: boolean | null, label: string) {
  return `<span class="mark ${ok === null ? "none" : ok ? "ok" : "bad"}" title="${label}" aria-label="${label}: ${ok === null ? "해당 없음" : ok ? "예" : "아니오"}">${ok === null ? "–" : ok ? "✓" : "✕"}</span>`;
}

function sellerView(): string {
  const s = seller!;
  const h = headline();
  const sel = s.checked.find((c) => c.epoch === picked) ?? s.checked.at(-1);
  const kinds: Record<string, string> = { SALE: "판매", REFUND: "환불", PAYOUT: "정산 받음" };
  return `
  <section class="phone" aria-live="polite">
    <header class="who">
      <select id="shop" aria-label="가게 선택">${demo!.shops.map((x) => `<option value="${x.id}" ${x.id === shop!.id ? "selected" : ""}>${esc(x.name)}</option>`).join("")}</select>
      <button id="sync" class="plain">다시 확인</button>
    </header>
    <div class="headline ${h.tone}"><h1>${esc(h.title)}</h1><p>${esc(h.body)}</p></div>
    <p class="owed"><span>영수증으로 계산한 받을 돈</span><b>${won(s.balance)}</b></p>
    <h2>회차별 확인</h2>
    <table class="epochs">
      <thead><tr><th>회차</th><th>마감</th><th class="num">장부의 내 금액</th><th class="c">일치</th><th class="c">예치금</th></tr></thead>
      <tbody>${s.checked.slice(-6).reverse().map((c) => `
        <tr data-epoch="${c.epoch}" class="${c.epoch === sel?.epoch ? "on" : ""}" tabindex="0">
          <td>${c.epoch}</td><td>${time(c.closedAt)}</td>
          <td class="num">${c.amount === null ? "–" : won(c.amount)}</td>
          <td class="c">${cell(c.mine && !mineBad(c), "영수증과 일치")}</td><td class="c">${cell(c.custody.ok, "예치금 충분")}</td>
        </tr>`).join("")}</tbody>
    </table>
    ${sel ? detail(sel) : ""}
    <h2>최근 영수증</h2>
    <ul class="receipts">${s.receipts.slice(-5).reverse().map((r) => `
      <li><span>${kinds[r.receipt.kind]}</span><time>${time(r.receipt.at)}</time><b class="num">${r.receipt.amount > 0 ? "+" : ""}${won(r.receipt.amount)}</b></li>`).join("")}</ul>
  </section>`;
}

function detail(c: Checked): string {
  return `<div class="detail">
    <p>${c.mine ? esc(c.mine.reason) : "이 회차에는 내 거래가 없었어요."}</p>
    <p>${esc(c.custody.reason)}${c.returned > 0 ? ` · 빼 썼다가 채운 돈 ${won(c.returned)}` : ""}</p>
    ${c.evidence ? `<button id="evidence" class="danger">증거 파일 저장</button>` : ""}
    ${c.siblings.length ? `<details><summary>다른 판매자 금액은 이렇게 가려져 보여요</summary><code>${c.siblings.slice(0, 3).join("<br>")}<br>외 ${c.siblings.length - 3}개</code></details>` : ""}
  </div>`;
}

function stage(): string {
  const rows = demo!.epochs.slice(-6).reverse();
  const armed = Object.keys(demo!.armed).includes(shop!.id);
  const b = (id: string, label: string, note: string, cls = "") =>
    `<button data-act="${id}" class="act ${cls}" ${busy ? "disabled" : ""}><b>${label}</b><small>${note}</small></button>`;
  return `
  <section class="stage">
    <h2>결제대행사 쪽에서 벌어지는 일</h2>
    <p class="lead">판매자 화면은 여기서 무슨 버튼을 눌렀는지 듣지 못해요. 받은 증명만 보고 알아내요.</p>
    <div class="acts">
      ${b("day", "하루 장사", "모든 가맹점에 거래가 생겨요")}
      ${b("close", "장부 마감", "증명을 만들고 은행 확인을 받아요", "primary")}
      ${b("payout", "정산금 지급", `${esc(shop!.name)}에 전액을 보내요`)}
    </div>
    <h3>부정행위</h3>
    <div class="acts">
      ${b("hide", "새 거래 빼고 마감", `${esc(shop!.name)}의 새 거래를 장부에서 빼요`, "cheat")}
      ${b("lower", "금액 줄이고 마감", `${esc(shop!.name)}의 금액을 10분의 1로 적어요`, "cheat")}
      ${b("embezzle", "예치금 빼 쓰고 마감", "정산금의 절반을 자기 계좌로 옮겨요", "cheat")}
      ${b("window", "빼 쓰고 마감 직전에 채우기", "은행 잔액만 보면 정상이에요", "cheat")}
      ${b("liquidate", "결제대행사 파산", "예치금을 판매자에게 나눠요. 되돌릴 수 없어요", "cheat")}
    </div>
    ${armed ? `<p class="lead">다음 마감에 조작이 들어가요.</p>` : ""}
    <h3>결제대행사 내부 장부 <small>판매자에게는 공개되지 않아요</small></h3>
    <table><thead><tr><th>회차</th><th class="num">줄 돈 합계</th><th class="num">은행 예치금</th><th class="num">빼 썼다 채운 돈</th></tr></thead>
      <tbody>${rows.map((r) => `<tr><td>${r.epoch}</td><td class="num">${won(r.total)}</td><td class="num">${won(r.balance)}</td><td class="num">${r.returned ? won(r.returned) : "–"}</td></tr>`).join("")}</tbody></table>
  </section>`;
}

function judgeView(): string {
  return `<section class="judge">
    <h2>증거 파일 판정</h2>
    <p class="lead">판매자가 저장한 증거 파일을 제3자가 넣어 보는 곳이에요. 어느 서버에도 묻지 않고 이 브라우저에서 서명만 보고 판정해요.</p>
    <label class="drop">증거 파일 고르기<input id="file" type="file" accept="application/json" /></label>
    <div id="verdict" role="status"></div>
  </section>`;
}

function render() {
  if (!demo || !shop || !seller) {
    app.innerHTML = `<main class="wait"><p>${error ? esc(error) : "장부를 불러오는 중이에요."}</p>${judgeView()}</main>`;
  } else {
    app.innerHTML = `${error ? `<p class="error" role="alert">${esc(error)}</p>` : ""}<main>${sellerView()}<div>${stage()}${judgeView()}</div></main>`;
  }
  bind();
}

function bind() {
  document.querySelector<HTMLSelectElement>("#shop")?.addEventListener("change", (e) => {
    choose(demo!.shops.find((s) => s.id === (e.target as HTMLSelectElement).value)!);
    void run(async () => {});
  });
  document.querySelector("#sync")?.addEventListener("click", () => run(async () => {}));
  document.querySelectorAll<HTMLTableRowElement>("tr[data-epoch]").forEach((tr) => {
    const pick = () => { picked = Number(tr.dataset.epoch); render(); };
    tr.addEventListener("click", pick);
    tr.addEventListener("keydown", (e) => { if (e.key === "Enter") pick(); });
  });
  document.querySelector("#evidence")?.addEventListener("click", () => {
    const c = seller!.checked.find((x) => x.epoch === picked) ?? seller!.checked.at(-1)!;
    const a = document.createElement("a");
    a.href = URL.createObjectURL(new Blob([JSON.stringify(c.evidence, null, 2)], { type: "application/json" }));
    a.download = `증거-${seller!.seller}-${c.epoch}회차.json`;
    a.click();
    URL.revokeObjectURL(a.href);
  });
  document.querySelectorAll<HTMLButtonElement>("[data-act]").forEach((x) => x.addEventListener("click", () => run(() => act(x.dataset.act!))));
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
      `<div class="headline ${v.outcome === "pgFault" ? "bad" : v.outcome === "consistent" ? "ok" : "warn"}"><h1>${title[v.outcome]}</h1><p>${esc(v.reason)}${v.shortfall ? ` · 빠진 돈 ${won(v.shortfall)}` : ""}</p></div>`;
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

async function run(work: () => Promise<void>) {
  if (busy) return;
  busy = true;
  error = "";
  render();
  try {
    await work();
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
}

render();
void run(async () => {});
