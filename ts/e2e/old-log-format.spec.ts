import { test, expect, type Page } from '@playwright/test';
import { boot, documentText } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { eventLog, snapshotted } from './helpers/event-log';
import { openFile, saveFile } from './helpers/files';
import { appendStoredEntry } from './zip-append';

/* Issue #316 - whoever closed the page with unsaved work, and opens it again in a
 * newer build, has a log of the build before in the browser's storage. Snapshot
 * format 1 named the package of the opened file by its length and an FNV hash; it
 * is read as long as `engine::snapshot::MIN_SUPPORTED_VERSION` is 1. When that
 * goes up, this test goes. */

/** Spells this tab's log as format 1 did. */
async function asFormat1(page: Page): Promise<void> {
    await page.evaluate(async () => {
        const done = <T>(r: IDBRequest<T>) =>
            new Promise<T>((resolve, reject) => {
                r.onsuccess = () => resolve(r.result);
                r.onerror = () => reject(r.error);
            });
        const tab = JSON.parse(sessionStorage.getItem('nge.tab') ?? '{}') as { db?: string };
        const db = await done(indexedDB.open(tab.db ?? 'engine-log'));
        const tx = db.transaction(['snapshots', 'packages'], 'readwrite');
        const packages = tx.objectStore('packages');
        const snapshots = tx.objectStore('snapshots');
        const oldKeys = new Map<string, string>();
        for (const row of await done(packages.getAll())) {
            const bytes: Uint8Array = row.bytes.slice();
            bytes[4] = 1;
            let fnv = 0xcbf29ce484222325n;
            for (const b of bytes) fnv = BigInt.asUintN(64, (fnv ^ BigInt(b)) * 0x100000001b3n);
            const hash = `pkg-${bytes.length.toString(16)}-${fnv.toString(16).padStart(16, '0')}`;
            oldKeys.set(row.hash, hash);
            packages.delete(row.hash);
            packages.put({ ...row, hash, bytes });
        }
        for (const row of await done(snapshots.getAll())) {
            const bytes: number[] = Array.from(row.bytes);
            bytes[4] = 1;
            const oldKey = oldKeys.get(row.packageHash);
            if (oldKey !== undefined) {
                /* MessagePack: 0xd9 and the length before a string of up to 255
                   bytes, 0xa0 + the length before one of up to 31. */
                const codes = (s: string) => Array.from(s, (c) => c.charCodeAt(0));
                const key = [0xd9, row.packageHash.length, ...codes(row.packageHash)];
                const at = bytes.findIndex((_, i) => key.every((b, k) => bytes[i + k] === b));
                if (at < 0) throw new Error('the snapshot does not name its package');
                bytes.splice(at, key.length, 0xa0 + oldKey.length, ...codes(oldKey));
                row.packageHash = oldKey;
            }
            snapshots.put({ ...row, bytes: new Uint8Array(bytes) });
        }
        await new Promise<void>((resolve, reject) => {
            tx.oncomplete = () => resolve();
            tx.onerror = () => reject(tx.error);
        });
        db.close();
    });
}

test('unsaved work of the build before is recovered, with every part of its file', async ({
    page,
}) => {
    const part = 'customXml/item1.xml';
    const xml = documentXml('<w:p><w:r><w:t xml:space="preserve">From a file, </w:t></w:r></w:p>');
    const file = appendStoredEntry(storedDocx(xml), part, new TextEncoder().encode('<kept/>'));
    await boot(page);
    await openFile(page, {
        name: 'old.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(file),
    });
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.type('changed and not saved');
    await snapshotted(page);
    expect((await eventLog(page)).packages).toEqual([expect.stringMatching(/^sha256-/)]);
    await asFormat1(page);
    expect((await eventLog(page)).packages).toEqual([expect.stringMatching(/^pkg-/)]);

    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    await page.evaluate(() => ((window as any).__recovered = false));
    await page.locator('[data-kind="previous-session"]').getByRole('button', { name: 'Recover' }).click();
    await page.waitForFunction(() => (window as any).__recovered === true);
    /* From the snapshot itself: nothing older, nothing replayed. */
    expect(await page.evaluate(() => (window as any).__engineClient.lastRecovery)).toMatchObject({
        restored: true,
        snapshotFallbacks: 0,
        appliedCommands: 0,
        packageLost: false,
    });
    expect(await documentText(page)).toBe('From a file, changed and not saved');
    expect(readZipEntry(await saveFile(page), part)).toBe('<kept/>');

    /* And what is stored from now on has the new form. */
    await page.keyboard.type('!');
    await snapshotted(page);
    expect((await eventLog(page)).packages).toContainEqual(expect.stringMatching(/^sha256-/));
});
