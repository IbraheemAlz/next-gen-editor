#!/usr/bin/env node
/**
 * Our side of the comparison: node export.mjs <folder with .docx> <folder for .pdf> [name ...]
 *
 * Opens each file in the real editor (File > Open) and saves what File > Export > PDF gives, the way a user would: the
 * menu waits until every font of the document has arrived. The editor is served by the harnesses' own helper, on this
 * checkout's port, from the wasm that lies in `crates/engine-wasm/pkg`.
 */
import { createRequire } from 'node:module';
import { mkdirSync, readdirSync } from 'node:fs';
import { basename, join, resolve } from 'node:path';
import { ensureDevServerOrExit, REPO_ROOT } from '../lib/dev-server.mjs';

const { chromium } = createRequire(join(REPO_ROOT, 'ts', 'package.json'))('@playwright/test');
const [from, to, ...only] = process.argv.slice(2);
if (!from || !to) {
    console.error('usage: node export.mjs <folder with .docx> <folder for .pdf> [name ...]');
    process.exit(2);
}
mkdirSync(to, { recursive: true });
const files = readdirSync(from).filter(
    (f) => f.endsWith('.docx') && (only.length === 0 || only.some((o) => f.includes(o))),
);

const server = await ensureDevServerOrExit({ label: 'layout-compare' });
const browser = await chromium.launch({ headless: true, channel: 'chrome' });
let failed = 0;
try {
    for (const file of files) {
        const started = Date.now();
        const page = await browser.newPage({ viewport: { width: 1400, height: 900 }, acceptDownloads: true });
        try {
            await page.goto(`${server.origin}/`, { waitUntil: 'domcontentloaded', timeout: 120_000 });
            await page.waitForFunction(() => window.__engineReady === true && window.__paintIdle === true, null, { timeout: 120_000 });
            /* The answer to the open command, or the engine's words for refusing it. */
            await page.evaluate(() => {
                window.__opened = new Promise((done) => {
                    window.__engineClient.subscribe((evt) => evt.type === 'DOCUMENT_LOADED' && done('ok'));
                });
            });
            await page.locator('.nge-fm input[type="file"]').setInputFiles(resolve(from, file));
            await page.evaluate(() => window.__opened);
            const [download] = await Promise.all([
                page.waitForEvent('download', { timeout: 180_000 }),
                (async () => {
                    await page.locator('.nge-fm__trigger').click();
                    await page.getByRole('menuitem', { name: 'Export', exact: true }).click();
                    await page.getByRole('menuitem', { name: 'PDF…', exact: true }).click();
                    await page.locator('.nge-fm__item[data-nge-command="EXPORT_PDF"]', { hasText: 'PDF/A-2u' }).click();
                })(),
            ]);
            await download.saveAs(join(to, `${basename(file, '.docx')}.pdf`));
            console.log(`${file}: ${((Date.now() - started) / 1000).toFixed(1)} s`);
        } catch (e) {
            failed += 1;
            console.error(`${file}: FAILED ${e instanceof Error ? e.message.split('\n')[0] : e}`);
        } finally {
            await page.close();
        }
    }
} finally {
    await browser.close();
    await server.stop();
}
process.exit(failed ? 1 : 0);
