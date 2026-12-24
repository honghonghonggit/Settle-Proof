// 시연 영상의 장면을 찍는다. scripts/demo.sh reset 뒤: node scripts/record-demo.cjs 출력폴더
// 이어서: ffmpeg -framerate 1/3.5 -i 출력폴더/%02d.png -r 30 -pix_fmt yuv420p -vf scale=1920:-2 docs/demo.mp4
// docs/images/demo.gif는 02~04번 장면(정상, 지우기 직전, 지운 뒤)이다.
const { chromium } = require("playwright");
const out = process.argv[2];

(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1280, height: 1080 }, deviceScaleFactor: 2 });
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
    await page.evaluate((x) => (document.querySelector(`[data-act=${x}]`).style.outline = "4px solid #1f4fd1"), name);
    await shot(before);
    await page.click(`[data-act=${name}]`);
    await idle();
    await page.mouse.move(5, 5);
    await shot(after);
  };
  await page.goto("http://localhost:5173/");
  await idle();
  await shot("결제대행사가 되어 속여 보고, 가게 앱이 알아채는지 보는 화면이에요.");
  await act("honest", "먼저 정직하게 마감해 볼게요.", "장부와 내 영수증이 같아서 정상이에요.");
  await act("hide", "이번에는 들꽃상점의 새 매출을 몰래 지워요.", "은행 잔액은 멀쩡해 보이지만, 앱은 빠진 금액까지 알아내요.");
  await page.click("#judge-now");
  await page.evaluate(() => scrollTo(0, document.body.scrollHeight));
  await shot("증거만 있으면 누구든 누구 잘못인지 판정할 수 있어요.");
  await page.evaluate(() => scrollTo(0, 0));
  await act("window", "맡긴 돈을 빼 쓰다가 검사 직전에만 채워 놔요.", "잔액은 100%지만, 잠깐 채운 돈을 빼고 계산해 들통나요.");
  await act("embezzle", "아예 절반을 빼 간 채로 마감해요.", "60%를 맡겼다는 증명을 만들 수 없어요.");
  await act("liquidate", "결국 결제대행사가 파산해요.", "마지막 장부를 기준으로 남은 돈을 나눠 받아요.");
  await browser.close();
})().catch((e) => { console.error(e); process.exit(1); });
