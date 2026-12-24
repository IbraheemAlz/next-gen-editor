import type { Page } from '@playwright/test';
import { engineWorker } from './event-log';

/* Issue #1128 - a page that starts while the browser does not let the engine
 * into its session log. The worker, and the page when it is asked for, is
 * patched before its own code runs: what goes wrong here goes wrong in the
 * first step. */

/** `open`: the database cannot be opened (the site's data is blocked, it is
 *  damaged). `silent`: nobody says whether it can. `taken`: it opens, and another
 *  tab keeps its rows to itself, for good. `write`: what is in it can be read,
 *  nothing can be written (the disk is full). */
export type LogTrouble = 'open' | 'silent' | 'taken' | 'write';

const patch = (trouble: LogTrouble) => `
{
    self.__logTrouble = ${JSON.stringify(trouble)};
    const isLog = (name) => String(name).startsWith('engine-log');
    const open = IDBFactory.prototype.open;
    IDBFactory.prototype.open = function (name, ...rest) {
        if (self.__logTrouble === 'open' && isLog(name)) {
            throw new DOMException('Access is denied for this document.', 'SecurityError');
        }
        if (self.__logTrouble === 'silent' && isLog(name)) {
            const request = {};
            (self.__unanswered ??= []).push(() => {
                const real = open.call(this, name, ...rest);
                for (const on of ['onupgradeneeded', 'onsuccess', 'onerror']) {
                    real[on] = (e) => {
                        const { error, transaction } = real;
                        Object.assign(request, { error, transaction }, error ? {} : { result: real.result });
                        request[on]?.(e);
                    };
                }
            });
            return request;
        }
        return open.call(this, name, ...rest);
    };
    const transaction = IDBDatabase.prototype.transaction;
    const nobody = new Proxy(() => undefined, { get: () => nobody, apply: () => nobody, set: () => true });
    IDBDatabase.prototype.transaction = function (...of) {
        return self.__logTrouble === 'taken' && isLog(this.name) ? nobody : transaction.apply(this, of);
    };
    for (const method of ['put', 'add', 'clear', 'delete']) {
        const write = IDBObjectStore.prototype[method];
        IDBObjectStore.prototype[method] = function (...row) {
            if (self.__logTrouble === 'write' && isLog(this.transaction.db.name)) {
                throw new DOMException('The quota has been exceeded.', 'QuotaExceededError');
            }
            return write.apply(this, row);
        };
    }
}
`;

/** Every worker that starts from now on has this trouble with the log, and with
 *  `everywhere` every page: then nobody can look at what it holds. */
export async function troubleLog(
    page: Page,
    trouble: LogTrouble,
    where: 'worker' | 'everywhere' = 'worker',
): Promise<void> {
    if (where === 'everywhere') await page.addInitScript({ content: patch(trouble) });
    await page.route(/engine\.worker/, async (route) => {
        const response = await route.fetch();
        await route.fulfill({ response, body: patch(trouble) + (await response.text()) });
    });
}

/** The trouble is over, for the worker that runs and for those to come. */
export async function endTrouble(page: Page): Promise<void> {
    await page.unroute(/engine\.worker/);
    for (const realm of [page, await engineWorker(page)]) {
        await realm.evaluate(() => {
            const g = globalThis as any;
            g.__logTrouble = undefined;
            for (const answer of g.__unanswered?.splice(0) ?? []) answer();
        });
    }
}
