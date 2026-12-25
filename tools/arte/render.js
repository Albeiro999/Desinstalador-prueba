const { chromium } = require('playwright'); const fs = require('fs');
(async () => {
  const dir = process.argv[2]; const b = await chromium.launch(); const p = await b.newPage();
  for (const f of fs.readdirSync(dir).filter(f => f.endsWith('.svg'))) {
    const s = parseInt(f); const k = s <= 256 ? 8 : 2;
    const svg = fs.readFileSync(`${dir}/${f}`, 'utf8').replace(/width="\d+" height="\d+" viewBox/, `width="${s*k}" height="${s*k}" viewBox`);
    await p.setViewportSize({ width: s * k, height: s * k });
    await p.setContent(`<body style="margin:0;background:transparent">${svg}</body>`);
    await p.screenshot({ path: `${dir}/${s}@.png`, omitBackground: true, clip: { x: 0, y: 0, width: s * k, height: s * k } });
  }
  await b.close();
})();
