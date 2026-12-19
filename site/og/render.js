// Renders site/og/og-image.html to site/dist/og-image.png at 1200x630.
// Usage: node site/og/render.js   (needs Playwright with Chromium)
const path = require("path");
const { chromium } = require("playwright");

(async () => {
  const browser = await chromium.launch({ channel: process.env.PW_CHANNEL });
  const page = await browser.newPage({ viewport: { width: 1200, height: 630 } });
  await page.goto("file://" + path.join(__dirname, "og-image.html"));
  await page.evaluate(() => document.fonts.ready);
  await page.waitForFunction(() => [...document.images].every(img => img.naturalWidth));
  await page.screenshot({ path: path.join(__dirname, "..", "dist", "og-image.png") });
  await browser.close();
})();
