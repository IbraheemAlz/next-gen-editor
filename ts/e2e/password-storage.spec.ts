import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test, expect, type Page } from '@playwright/test';
import { answerBoxes, useDisk } from './helpers/disk';
import { documentXml, storedDocx } from './helpers/docx';
import { copied } from './helpers/clipboard';
import { boot, documentText, settle } from './helpers/editor';
import {
    bootWithoutSnapshots,
    crash,
    eventLog,
    logged,
    snapshotted,
} from './helpers/event-log';
import { waitForImages } from './helpers/images';
import { MIB, heavyPng, insertPicture, keptPictures } from './helpers/large-pictures';
import { replyTo } from './helpers/replies';

/* Issue #446 - the event log is a copy of the document in the browser's
 * storage. While the document has a password, only the tab it is open in can
 * read that copy: a crash or a reload costs nothing, and nobody reads it, or is
 * offered it, once the tab is closed.
 *
 * These specs read all the browser stores for the page, and first show that
 * they would find a document that has no password. */

const SECRET = readFileSync(
    fileURLToPath(new URL('./fixtures/encrypted_agile.docx', import.meta.url)),
);
const TEXT = 'Top secret: the password is pass.';
const REPORT = storedDocx(documentXml('<w:p><w:r><w:t>The report</w:t></w:r></w:p>'));

/** The first bytes of a .docx (the command that opened it), and of what the
 *  engine hands out to be stored: snapshots, source packages, selections. */
const PACKAGE = 'PK\u0003\u0004';
const ENGINE = 'NGES';
const BANNER = '.nge-recovery-banner[data-kinds~="previous-session"]';

/** What of `needles` (ASCII) can be read, and where: `store: needle`. */
async function readable(page: Page, needles: string[]): Promise<string[]> {
    return page.evaluate(async (needles) => {
        const found = new Set<string>();
        const read = (value: unknown, where: string): void => {
            if (value instanceof ArrayBuffer) return read(new Uint8Array(value), where);
            if (ArrayBuffer.isView(value)) return read(new TextDecoder('latin1').decode(value), where);
            if (typeof value === 'string') {
                for (const n of needles) if (value.includes(n)) found.add(`${where}: ${n}`);
            } else if (typeof value === 'object' && value !== null) {
                for (const part of Object.values(value)) read(part, where);
            }
        };
        const done = <T>(request: IDBRequest<T>) =>
            new Promise<T>((resolve, reject) => {
                request.onsuccess = () => resolve(request.result);
                request.onerror = () => reject(request.error);
            });
        for (const { name } of await indexedDB.databases()) {
            const db = await done(indexedDB.open(name!));
            for (const store of db.objectStoreNames) {
                read(await done(db.transaction(store).objectStore(store).getAll()), store);
            }
            db.close();
        }
        read({ ...localStorage }, 'localStorage');
        read({ ...sessionStorage }, 'sessionStorage');
        return [...found].sort();
    }, needles);
}

async function fileMenu(page: Page, item: RegExp): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: item }).click();
}

/** File > Open. */
async function open(page: Page, name: string, password?: string): Promise<void> {
    await answerBoxes(page, name);
    await replyTo(page, ['OPEN_DOCUMENT'], async () => {
        await fileMenu(page, /^Open/);
        if (password === undefined) return;
        await page.getByLabel('Document password').fill(password);
        await page.keyboard.press('Enter');
    });
    await settle(page);
}

/** Types at the start of the document; the browser has stored it then. */
async function type(page: Page, text: string): Promise<void> {
    await logged(page, text.length, async () => {
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press('ControlOrMeta+Home');
        await page.keyboard.type(text);
        await settle(page);
    });
}

test('what is stored of a document with a password cannot be read, and a crash brings it back', async ({
    page,
}) => {
    await useDisk(page, { 'Secret.docx': SECRET });
    await boot(page);
    await open(page, 'Secret.docx', 'pass');
    await type(page, 'Zebra. ');
    await snapshotted(page);
    await type(page, 'Okapi. ');
    const log = await eventLog(page);
    expect(log.snapshots.length, 'a snapshot is stored').toBeGreaterThan(0);
    expect(log.packages, 'so is the package').toHaveLength(1);
    const needles = ['Zebra', 'Okapi', 'Top secret', 'Secret.docx', PACKAGE, ENGINE];
    expect(await readable(page, needles)).toEqual([]);

    expect(await crash(page)).toMatchObject({
        restored: true,
        tailDropped: false,
        packageLost: false,
        journalGap: 0,
    });
    expect(await documentText(page)).toBe(`Okapi. Zebra. ${TEXT}`);
    await type(page, 'Bongo. ');
    expect(await readable(page, [...needles, 'Bongo'])).toEqual([]);
});

test('the password itself is not stored, nor encrypted either', async ({ page }) => {
    await useDisk(page, { 'Secret.docx': SECRET });
    await bootWithoutSnapshots(page);
    await open(page, 'Secret.docx', 'pass');
    await type(page, 'Zebra. ');
    /* The stored commands as this tab reads them. */
    const commands = await page.evaluate(async () => {
        const { key } = JSON.parse(sessionStorage.getItem('nge.row-key')!) as { key: string };
        const raw = Uint8Array.from(atob(key), (c) => c.charCodeAt(0));
        const aes = await crypto.subtle.importKey('raw', raw, 'AES-GCM', false, ['decrypt']);
        const rows = await new Promise<any[]>((resolve, reject) => {
            const open = indexedDB.open('engine-log');
            open.onerror = () => reject(open.error);
            open.onsuccess = () => {
                const all = open.result.transaction('commands').objectStore('commands').getAll();
                all.onerror = () => reject(all.error);
                all.onsuccess = () => {
                    open.result.close();
                    resolve(all.result);
                };
            };
        });
        const sealed = rows.map((row) => row.cmd).filter((cmd) => cmd.sealedBy !== undefined);
        return Promise.all(
            sealed.map(async ({ iv, box }) => {
                const plain = await crypto.subtle.decrypt({ name: 'AES-GCM', iv }, aes, box);
                const json = new Uint8Array(plain, 4, new DataView(plain).getUint32(0));
                return new TextDecoder().decode(json);
            }),
        );
    });
    /* The first try, before the password was asked for, may be among them. */
    const opens = commands.filter((cmd) => cmd.includes('"OPEN_DOCUMENT"'));
    expect(opens.length).toBeGreaterThan(0);
    expect(opens.filter((cmd) => !cmd.includes('Secret.docx'))).toEqual([]);
    expect(commands.join()).toContain('"Z"');
    expect(commands.filter((cmd) => cmd.includes('pass'))).toEqual([]);
});

/** File > Encrypt with password. */
async function encrypt(page: Page, word: string): Promise<void> {
    await fileMenu(page, /^Encrypt with password/);
    const box = page.getByRole('dialog', { name: 'Encrypt Document' });
    await box.getByLabel('Password', { exact: true }).fill(word);
    await box.getByLabel('Reenter password').fill(word);
    await page.keyboard.press('Enter');
    await expect(box).toBeHidden();
}

test('a document that gets a password takes what was stored of it out', async ({ page }) => {
    await useDisk(page, { 'Report.docx': REPORT });
    await boot(page);
    await open(page, 'Report.docx');
    await type(page, 'Zebra. ');
    await snapshotted(page);
    const needles = ['Zebra', PACKAGE, ENGINE, 'Sesame'];
    const plain = [`packages: ${ENGINE}`, `snapshots: ${ENGINE}`, 'snapshots: Zebra'];
    expect(await readable(page, needles)).toEqual([
        `commands: ${ENGINE}`,
        `commands: ${PACKAGE}`,
        'meta: Zebra',
        ...plain,
    ]);
    const name = () => readable(page, ['Report.docx']);
    expect(await name(), 'what it is called (#1258)').toContain('meta: Report.docx');

    await encrypt(page, 'Sesame');
    await expect.poll(() => readable(page, needles)).toEqual([]);
    expect(await name()).toEqual([]);
    await type(page, 'Okapi. ');
    expect(await readable(page, [...needles, 'Okapi'])).toEqual([]);
    expect(await crash(page)).toMatchObject({ restored: true, tailDropped: false });
    expect(await documentText(page)).toBe('Okapi. Zebra. The report');
    expect(await readable(page, [...needles, 'Okapi']), 'after a crash').toEqual([]);

    /* And back: a document without a password is stored as every other. */
    await fileMenu(page, /^Encrypt with password… On$/);
    const box = page.getByRole('dialog', { name: 'Encrypt Document' });
    await box.getByRole('button', { name: 'Remove password' }).click();
    await expect(box).toBeHidden();
    await expect.poll(() => readable(page, needles)).toEqual(['meta: Zebra', ...plain]);
    expect(await name()).toContain('meta: Report.docx');
    expect(await crash(page)).toMatchObject({ restored: true, tailDropped: false });
    expect(await documentText(page)).toBe('Okapi. Zebra. The report');
});

test('the same where the browser cannot store a snapshot of it', async ({ page }) => {
    /* As for a document that is too large for it (issue #1071). */
    await bootWithoutSnapshots(page);
    await logged(page, 1, async () => {
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.insertText('Zebra');
        await settle(page);
    });
    expect(await readable(page, ['Zebra'])).toEqual(['commands: Zebra', 'meta: Zebra']);
    await encrypt(page, 'Sesame');
    await expect.poll(() => readable(page, ['Zebra'])).toEqual([]);
    const text = await documentText(page);
    expect(text).toContain('Zebra');
    /* From the encrypted commands alone. */
    expect(await crash(page)).toMatchObject({ restored: false, tailDropped: false });
    expect(await documentText(page)).toBe(text);
    expect(await readable(page, ['Zebra']), 'after a crash').toEqual([]);
});

test('a picture copied out of it is not kept where every tab can read it', async ({
    page,
    context,
}) => {
    test.setTimeout(120_000);
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await boot(page);
    await type(page, 'Zebra. ');
    await insertPicture(page, heavyPng(160, 100, [0xd0, 0x20, 0x20], 17 * MIB));
    await waitForImages(page, 1);
    const copy = async (): Promise<string> => {
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press('ControlOrMeta+a');
        await settle(page);
        const clip = await copied(page, () => page.keyboard.press('ControlOrMeta+c'));
        return String(clip['text/html']);
    };
    expect(await copy()).toContain('data-nge-media="too-large"');
    await expect.poll(() => keptPictures(page), 'as of every other document').toHaveLength(1);

    await encrypt(page, 'Sesame');
    await expect.poll(() => keptPictures(page), 'the one from before').toEqual([]);
    await copy();
    /* The page holds this lock until the copy is where it belongs. */
    await page.waitForFunction(async () => {
        const { held } = await navigator.locks.query();
        return !held!.some((lock) => lock.name!.startsWith('nge-copy.'));
    });
    expect(await keptPictures(page), 'nor a new one').toEqual([]);
    /* The document itself has it. */
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.press('ControlOrMeta+v');
    await waitForImages(page, 2);
});

test('once its tab is closed nobody else is offered a document with a password', async ({
    context,
}) => {
    test.setTimeout(120_000);
    const other = await context.newPage();
    await boot(other);
    const tab = await context.newPage();
    await useDisk(tab, { 'Secret.docx': SECRET });
    await boot(tab);
    await open(tab, 'Secret.docx', 'pass');
    await type(tab, 'Zebra. ');
    const key = await tab.evaluate(() => sessionStorage.getItem('nge.row-key'));
    await tab.close({ runBeforeUnload: false });

    /* The next page to start sets aside what a closed tab left behind. A tab
     * counts as closed some seconds after its last sign of life. */
    const restart = async () => {
        await other.evaluate(() => {
            const { token } = JSON.parse(sessionStorage.getItem('nge.tab')!) as { token: string };
            for (const k of Object.keys(localStorage)) {
                if (!k.startsWith('nge.tab-hb.') || k.endsWith(token)) continue;
                const beat = JSON.parse(localStorage.getItem(k)!) as object;
                localStorage.setItem(k, JSON.stringify({ ...beat, at: 0 }));
            }
        });
        await other.reload();
        await other.waitForFunction(() => (window as any).__paintIdle === true);
    };
    const setAside = () =>
        other.evaluate(
            () =>
                new Promise<number>((resolve, reject) => {
                    const open = indexedDB.open('engine-log');
                    open.onerror = () => reject(open.error);
                    open.onsuccess = () => {
                        const db = open.result;
                        const store = db.transaction('archive').objectStore('archive');
                        /* The rows of its log are in there too, behind their entry (#1404). */
                        const count = store.count(IDBKeyRange.upperBound([], true));
                        count.onsuccess = () => {
                            db.close();
                            resolve(count.result);
                        };
                    };
                }),
        );
    await restart();
    expect(await setAside(), 'the session is kept').toBe(1);
    await expect(other.locator(BANNER)).toHaveCount(0);
    expect(await readable(other, ['Zebra', 'Top secret', PACKAGE])).toEqual([]);

    /* The browser gives a closed tab its session storage back when it is opened
     * again: with the key in it the document is offered. */
    await other.evaluate((key) => sessionStorage.setItem('nge.row-key', key!), key);
    await restart();
    await other.locator(`${BANNER} .nge-recovery-banner__recover`).click();
    await expect(other.locator('.a11y-mirror')).toContainText('Zebra.', { timeout: 30_000 });
    expect(await documentText(other)).toBe(`Zebra. ${TEXT}`);
});
