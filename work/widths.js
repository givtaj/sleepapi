// The box near the end of the homepage at each window width: its edges, lines and distances, and whether the page scrolls sideways.
const { chromium } = require("playwright");
(async () => {
  const browser = await chromium.launch({ channel: process.env.PW_CHANNEL });
  for (const width of [320, 340, 360, 375, 390, 414, 480, 540, 600, 700, 740, 768, 820, 900, 901, 1000, 1024, 1100, 1120, 1121, 1200, 1280, 1366, 1440, 1536, 1680, 1920, 2560]) {
    const page = await browser.newPage({ viewport: { width, height: 800 } });
    await page.goto(process.argv[2]); await page.evaluate(() => document.fonts.ready);
    console.log(await page.evaluate(() => {
      const at = (s) => document.querySelector(s).getBoundingClientRect(), r = Math.round;
      const lines = (e) => { const x = document.createRange(); x.selectNodeContents(e); return new Set([...x.getClientRects()].map((b) => r(b.bottom / 6))).size; };
      const box = at(".questions"), docs = at(".doc-links"), foot = at(".footer"), parts = [...document.querySelectorAll(".questions > *")];
      return `${innerWidth} box ${r(box.left)}-${r(box.right)} docs ${r(docs.left)}-${r(docs.right)} high ${r(box.height)} above ${r(box.top - docs.bottom)} below ${r(foot.top - box.bottom)} lines ${parts.map(lines)} title ${getComputedStyle(parts[0]).fontSize}${document.documentElement.scrollWidth > innerWidth ? " SCROLLS" : ""}`;
    }));
    if (process.env.SHOTS && [320, 768, 1440].includes(width)) await page.locator(".questions").screenshot({ path: `${process.env.SHOTS}-${width}.png` });
    await page.close();
  }
  await browser.close();
})();
