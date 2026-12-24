// 시연 영상의 장면을 찍는다. scripts/demo.sh reset 뒤: node scripts/record-demo.cjs 출력폴더
// 이어서: ffmpeg -framerate 1/3.5 -i 출력폴더/%02d.png -r 30 -pix_fmt yuv420p -vf scale=1920:-2 docs/demo.mp4
const { chromium } = require("playwright");
const out = process.argv[2];

(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 960 }, deviceScaleFactor: 2 });
  let n = 0;
  const idle = () => page.waitForFunction(() => document.querySelector("[data-act]") && !document.querySelector("[data-act]:disabled"));
  const shot = async (caption) => {
    await page.evaluate((c) => {
      document.querySelector("#cap")?.remove();
      const d = document.createElement("div");
      d.id = "cap";
      d.textContent = c;
      d.style.cssText = "position:fixed;left:0;right:0;bottom:0;padding:18px 40px;background:#14202e;color:#fff;font-size:24px;font-weight:600;text-align:center;word-break:keep-all";
      document.body.append(d);
      document.body.style.paddingBottom = "90px";
      if (scrollY > 0) scrollTo(0, document.body.scrollHeight);
    }, caption);
    await page.screenshot({ path: `${out}/${String(n++).padStart(2, "0")}.png` });
  };
  const act = async (name, before, after) => {
    await page.hover(`[data-act=${name}]`);
    await page.evaluate((x) => (document.querySelector(`[data-act=${x}]`).style.outline = "4px solid #b3261e"), name);
    await shot(before);
    await page.click(`[data-act=${name}]`);
    await idle();
    await page.mouse.move(5, 5);
    await shot(after);
  };
  await page.goto("http://localhost:5173/");
  await idle();
  await shot("왼쪽은 결제대행사가 하는 일, 오른쪽은 판매자가 보는 화면이에요.");
  await act("day", "가맹점 203곳이 하루 장사를 해요.", "영수증이 바로 판매자에게 쌓여요. 장부는 아직 마감 전이에요.");
  await act("close", "장부를 마감해요.", "판매자 브라우저가 증명을 직접 계산해 확인했어요.");
  await act("hide", "이번에는 새 거래를 몰래 빼고 마감해요.", "빠진 금액까지 바로 드러나요.");
  const [d] = await Promise.all([page.waitForEvent("download"), page.click("#evidence")]);
  await page.setInputFiles("#file", { name: "evidence.json", mimeType: "application/json", buffer: require("fs").readFileSync(await d.path()) });
  await page.waitForSelector("#verdict .headline");
  await page.locator("#verdict").scrollIntoViewIfNeeded();
  await page.evaluate(() => scrollTo(0, document.body.scrollHeight));
  await shot("증거 파일만 있으면 제3자도 누구 잘못인지 판정할 수 있어요.");
  await page.evaluate(() => scrollTo(0, 0));
  await act("window", "예치금을 빼 쓰고 마감 직전에만 채워요.", "은행 잔액은 정상이지만, 되돌린 돈을 빼고 계산해 들통나요.");
  await act("embezzle", "예치금 절반을 빼 간 채로 마감해요.", "의무 비율을 못 맞춰 증명을 만들 수 없어요.");
  await act("liquidate", "결국 결제대행사가 파산해요.", "마지막 장부로 청구권을 확정하고 남은 예치금을 나눠 받아요.");
  await browser.close();
})().catch((e) => { console.error(e); process.exit(1); });
