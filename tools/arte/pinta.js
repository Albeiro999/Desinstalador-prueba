const { chromium } = require('playwright'); const fs = require('fs');
(async () => {
  const b = await chromium.launch(); const p = await b.newPage({ viewport: { width: 1200, height: 1100 } });
  for (const f of process.argv.slice(2)) { await p.setContent(`<body style="margin:0;background:transparent">${fs.readFileSync(f, 'utf8')}</body>`); await (await p.$('svg')).screenshot({ path: f.replace('.svg', '.png'), omitBackground: true }); }
  await b.close();
})();
