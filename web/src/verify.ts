// 판매자 기기에서 도는 검증. 서버가 "정상"이라고 말해 주는 값은 하나도 쓰지 않는다.
import init, { check_epoch, check_receipt, judge_case, payout_ticket } from "./wasm/settle_wasm";

export const PG_URL = import.meta.env.VITE_PG_URL ?? "http://localhost:8460";

export interface Receipt {
  pg: string; seller: string; seq: number; kind: string; amount: number;
  balance: number; at: number; reference: string; prev: string;
}
export interface SignedReceipt { receipt: Receipt; sig: string }
interface Root { epoch: number; closedAt: number; hash: string }
interface Attestation {
  root: Root; rootSig: string; custodySig: string;
  custody: { balance: number; returned: number };
}
export interface Verdict { outcome: string; code: string; reason: string; shortfall: number | null }
export interface Checked {
  epoch: number;
  closedAt: number;
  /** 내 금액 판정. 가입 전 회차면 null. */
  mine: Verdict | null;
  /** 장부에 적힌 내 금액. */
  amount: number | null;
  custody: { ok: boolean; code: string; reason: string };
  returned: number;
  evidence: object | null;
  salt: string | null;
  siblings: string[];
}
interface Saved { keys: { pg: string; bank: string } | null; receipts: SignedReceipt[]; checked: Checked[]; problem: string | null }
export interface Payout { claim: number; paid: number }

let ready: Promise<unknown> | null = null;
export const loadVerifier = () => (ready ??= init());

async function get<T>(url: string, headers: Record<string, string> = {}): Promise<T | null> {
  const r = await fetch(url, { headers });
  if (r.status === 404) return null;
  if (!r.ok) throw new Error(`${new URL(url, location.href).pathname} 응답 ${r.status}`);
  return r.json();
}

export class SellerApp {
  private state: Saved;
  private slot: string;

  constructor(readonly seller: string, private token: string) {
    // 영수증은 판매자 기기에 둔다. PG 서버에만 있으면 분쟁 때 PG가 지울 수 있다.
    this.slot = `settle-proof:${seller}`;
    const empty: Saved = { keys: null, receipts: [], checked: [], problem: null };
    this.state = JSON.parse(localStorage.getItem(this.slot) ?? "null") ?? empty;
  }

  get receipts() { return this.state.receipts; }
  get checked() { return this.state.checked; }
  get problem() { return this.state.problem; }
  get balance() { return this.state.receipts.at(-1)?.receipt.balance ?? 0; }

  /** 새 영수증을 받고, 앱을 안 열어 밀린 회차까지 모두 검사한다. */
  async sync(): Promise<void> {
    await loadVerifier();
    const info = (await get<{ pg: string; requiredRatio: number }>(`${PG_URL}/public/info`))!;
    // 공개키와 루트는 PG가 아니라 은행에서 받는다.
    const keys = (await get<{ pg: string; bank: string }>(`/public/${info.pg}/keys`))!;
    const s = this.state;
    if (s.keys && (s.keys.pg !== keys.pg || s.keys.bank !== keys.bank)) {
      s.problem = "서명 키가 전에 본 것과 달라요. 확인을 멈췄어요.";
      this.save();
      return;
    }
    s.keys = keys;

    const auth = { Authorization: `Bearer ${this.token}` };
    for (;;) {
      const after = s.receipts.at(-1)?.receipt.seq ?? 0;
      const page = (await get<SignedReceipt[]>(`${PG_URL}/me/receipts?after=${after}`, auth))!;
      for (const r of page) {
        const prev = s.receipts.at(-1);
        const bad = check_receipt(JSON.stringify(r), prev && JSON.stringify(prev), keys.pg);
        if (bad || r.receipt.seller !== this.seller) {
          s.problem = `${r.receipt.seq}번 영수증 오류: ${bad || "다른 판매자의 영수증"}`;
          this.save();
          return;
        }
        s.receipts.push(r);
      }
      if (page.length === 0) break;
    }

    for (;;) {
      const from = (s.checked.at(-1)?.epoch ?? 0) + 1;
      const page = (await get<Attestation[]>(`/public/${info.pg}/epochs?from=${from}`))!;
      if (page.length === 0) break;
      for (const a of page) s.checked.push(await this.checkEpoch(a, info, keys, auth));
      this.save();
    }
    s.problem = null;
    this.save();
  }

  private async checkEpoch(
    a: Attestation, info: { pg: string; requiredRatio: number },
    keys: { pg: string; bank: string }, auth: Record<string, string>,
  ): Promise<Checked> {
    const epoch = a.root.epoch;
    const solvency = await get<object>(`${PG_URL}/public/epochs/${epoch}/solvency`);
    const custody = JSON.parse(check_epoch(JSON.stringify({
      pg: info.pg, pgKey: keys.pg, bankKey: keys.bank, requiredRatio: info.requiredRatio,
      root: a.root, rootSig: a.rootSig, custody: a.custody, custodySig: a.custodySig, solvency,
    })));
    const out: Checked = {
      epoch, closedAt: a.root.closedAt, mine: null, amount: null, custody,
      returned: a.custody.returned, evidence: null, salt: null, siblings: [],
    };
    const r = await fetch(`${PG_URL}/me/proofs/${epoch}`, { headers: auth });
    if (!r.ok) {
      const traded = this.state.receipts.some((x) => x.receipt.at <= a.root.closedAt);
      if (traded) {
        out.mine = { outcome: "refused", code: "NO_PROOF", reason: "거래가 있는데 결제대행사가 증명을 주지 않음", shortfall: null };
      }
      return out;
    }
    // 서명은 원문에 붙어 있으므로 받은 글자 그대로 보관한다.
    const proofJson = await r.text();
    const receipts = this.state.receipts.filter((x) => x.receipt.at <= a.root.closedAt).slice(-20);
    const evidence = {
      pg: info.pg, pgKey: keys.pg, seller: this.seller, root: a.root, rootSig: a.rootSig,
      proofJson, proofSig: r.headers.get("X-Proof-Signature") ?? "", receipts,
    };
    out.mine = JSON.parse(judge_case(JSON.stringify(evidence)));
    const p = JSON.parse(proofJson);
    out.amount = p.amount;
    out.salt = p.salt;
    out.siblings = p.siblings.map((x: { c: string }) => x.c);
    if (out.mine!.outcome !== "consistent") out.evidence = evidence;
    return out;
  }

  /** 청산이 시작됐으면 배분표에서 내 줄을 찾는다. */
  async payout(): Promise<Payout | null> {
    const pg = this.receipts[0]?.receipt.pg;
    const salt = this.checked.at(-1)?.salt;
    if (!pg || !salt) return null;
    return get<Payout>(`/public/${pg}/liquidation/${payout_ticket(this.seller, salt)}`);
  }

  private save() { localStorage.setItem(this.slot, JSON.stringify(this.state)); }
}

export function judgeFile(text: string): Verdict {
  return JSON.parse(judge_case(text));
}
