// 화면까지 포함한 전체 흐름 점검. scripts/demo.sh reset으로 켠 뒤 실행한다: node scripts/e2e.cjs [스크린샷 폴더]
const { chromium } = require("playwright");
const fs = require("fs");
const assert = require("assert");

const URL = "http://localhost:5173/";
const shots = process.argv[2];

(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 1000 }, deviceScaleFactor: 2 });
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  const title = () => page.locator(".phone .headline h1").innerText();
  const body = () => page.locator(".phone .headline p").innerText();
  const idle = () => page.waitForFunction(() => document.querySelector("[data-act]") && !document.querySelector("[data-act]:disabled"), null, { timeout: 60000 });
  const act = async (name) => { await page.click(`[data-act=${name}]`); await idle(); };
  const shot = async (name) => { if (shots) await page.screenshot({ path: `${shots}/${name}.png`, fullPage: true }); };
  const step = async (name, f) => { const t = Date.now(); await f(); console.log(`통과 ${name} (${Date.now() - t}ms)`); };
  const download = async () => {
    const [d] = await Promise.all([page.waitForEvent("download"), page.click("#evidence")]);
    return fs.readFileSync(await d.path(), "utf8");
  };
  const judge = async (text, expected) => {
    await page.setInputFiles("#file", { name: "e.json", mimeType: "application/json", buffer: Buffer.from(text) });
    // 판정은 파일을 읽은 뒤에 그려지므로 원하는 문구가 나올 때까지 기다린다.
    await page.locator("#verdict", { hasText: expected }).waitFor({ timeout: 10000 });
  };

  await page.goto(URL);
  await idle();
  await step("첫 화면은 정상", async () => { assert.match(await title(), /그대로 있어요/); await shot("1-ok"); });
  await step("정직하게 마감하면 정상", async () => { await act("honest"); assert.match(await title(), /그대로 있어요/); });
  await step("하루 장사 뒤 마감해도 정상", async () => { await act("day"); await act("close"); assert.match(await title(), /그대로 있어요/); });

  let evidence;
  await step("새 거래를 빼면 빠진 금액까지 안다", async () => {
    await act("hide");
    assert.match(await title(), /[\d,]+원이 빠졌어요/);
    await shot("2-hidden");
    evidence = await download();
  });
  await step("제3자가 증거 파일만으로 판정한다", async () => {
    await judge(evidence, "결제대행사 잘못");
    await shot("3-judge");
    await page.click("#judge-now");
    assert.match(await page.locator("#verdict").innerText(), /결제대행사 잘못/);
    const e = JSON.parse(evidence);
    e.receipts.at(-1).receipt.balance += 100000;
    await judge(JSON.stringify(e), "증거로 쓸 수 없어요");
  });
  await step("다음 회차에 되돌려 놓아도 기록이 남는다", async () => { await act("close"); assert.match(await title(), /지금은 맞지만 4번째/); });
  await step("금액을 줄여 적으면 안다", async () => { await act("lower"); assert.match(await title(), /빠졌어요/); assert.match(await body(), /영수증으로는/); await act("close"); });
  await step("밀린 회차도 나중에 모두 검사한다", async () => {
    // 다른 기기에서 처음 여는 상황: 저장된 것이 없어도 지난 회차의 조작을 찾는다.
    const other = await browser.newContext();
    const p2 = await other.newPage();
    await p2.goto(URL);
    await p2.waitForFunction(() => /지금은 맞지만/.test(document.querySelector(".headline h1")?.textContent ?? ""), null, { timeout: 60000 });
    await other.close();
  });
  await step("검사 직전에만 채운 예치금을 잡는다", async () => {
    await act("window");
    assert.match(await title(), /맡긴 돈이 모자라요/);
    assert.match(await body(), /마감 전에 채웠어요/);
    await shot("4-window");
    await act("close");
    assert.match(await title(), /지금은 맞지만/);
  });
  await step("예치금을 빼 쓰면 잡는다", async () => { await act("embezzle"); assert.match(await title(), /맡긴 돈이 모자라요/); });
  await step("파산하면 판매자가 자기 몫을 찾는다", async () => {
    await act("liquidate");
    assert.match(await title(), /돌려받아요/);
    await shot("5-payout");
    const [paid, claim] = [await title(), await body()].map((s) => Number(s.match(/([\d,]+)원/)[1].replace(/,/g, "")));
    assert(paid > 0 && paid < claim, `${paid} / ${claim}`);
  });
  await step("청산 뒤에는 새 회차를 받지 않는다", async () => { await act("close"); assert.match(await page.locator(".error").innerText(), /이미 파산해서/); });
  await step("휴대폰 너비에서 가로로 넘치지 않는다", async () => {
    await page.setViewportSize({ width: 375, height: 800 });
    const over = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    assert(over <= 0, `${over}px 넘침`);
    await shot("6-mobile");
  });
  assert.deepStrictEqual(errors, []);
  await browser.close();
  console.log("전체 통과");
})().catch((e) => { console.error("실패:", e); process.exit(1); });
