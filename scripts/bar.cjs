// The top bar's controls for the checks (M25): a control that gave way to the "⋯" menu
// (app/web/lite/layout.js) is clicked there, the menu opened for it and closed after.
async function reveal(page, sel) {
  return page.evaluate((s) => {
    const el = document.querySelector(s);
    const menu = document.getElementById('more-menu');
    if (!el || !menu?.contains(el) || !menu.hidden) return false;
    window.ripple.layout.open();
    return true;
  }, sel);
}

async function barClick(page, sel) {
  const opened = await reveal(page, sel);
  await page.click(sel);
  if (opened) await page.evaluate(() => window.ripple.layout.close());
}

async function barSelect(page, sel, value) {
  const opened = await reveal(page, sel);
  await page.selectOption(sel, value);
  if (opened) await page.evaluate(() => window.ripple.layout.close());
}

module.exports = { barClick, barSelect };
