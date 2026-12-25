/* Issue #1370 - a page goes while its engine is behind: what the client leaves,
 * and what the next page, another tab and a second reload make of it. A scripted
 * worker, fake-indexeddb, and a page of events. */
import { IDBFactory, IDBKeyRange } from 'fake-indexeddb';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command, Event as Told } from '../../../crates/engine-wasm/pkg/engine_wasm.js';

vi.mock('./tab-session', () => ({
    claimTabSession: async () => ({ token: 't', db: 'engine-log', sweptArchives: 0 }),
    keepSweeping: () => ({ look: async () => undefined, stop: () => undefined }),
    makeRoom: async () => undefined,
    waitingSessions: async () => 0,
}));

/** However busy the machine is. */
const soon = <T,>(look: () => T | Promise<T>): Promise<T> =>
    vi.waitFor(look, { timeout: 30_000 });

interface Sent {
    id: number;
    type?: string;
    cmd?: Command;
    [k: string]: unknown;
}

class FakeWorker {
    static last: FakeWorker;
    onmessage: ((ev: { data: unknown }) => void) | null = null;
    sent: Sent[] = [];
    constructor() {
        FakeWorker.last = this;
    }
    postMessage(msg: Sent): void {
        this.sent.push(msg);
    }
    terminate(): void {}
    /** Answers `msg`, as the engine does. */
    answer(msg: Sent, extra: object = {}, evt?: object): void {
        this.onmessage?.({ data: { id: msg.id, ok: true, ...(evt ? { evt } : {}), ...extra } });
    }
    tell(evt: object): void {
        this.onmessage?.({ data: { evt } });
    }
    /** Its files are there. */
    up(): void {
        this.onmessage?.({ data: { up: true } });
    }
    asked(type: string): Promise<Sent> {
        return soon(() => {
            const msg = this.sent.find((m) => m.type === type);
            if (!msg) throw new Error(`no ${type} yet`);
            return msg;
        });
    }
}

const insert = (text: string): Command => ({ type: 'INSERT_TEXT', text }) as Command;
const click = { type: 'PLACE_CARET_AT_POINT', page_index: 0, x: 1, y: 2 } as unknown as Command;
const scaled = (scale: number): Command => ({ type: 'SET_DEVICE_SCALE', scale });
const said = { type: 'SELECTION_CHANGED' } as unknown as Told;

type Client = import('./engine-client').EngineClient;

/** A page of the browser's own, with fresh modules: only the storage stays. */
async function openPage() {
    vi.resetModules();
    const document = Object.assign(new EventTarget(), { visibilityState: 'visible' });
    const window = new EventTarget();
    vi.stubGlobal('document', document);
    for (const name of ['addEventListener', 'removeEventListener'] as const) {
        vi.stubGlobal(name, window[name].bind(window));
    }
    const log = await import('./event-log');
    const { EngineClient } = await import('./engine-client');
    const canvas = {} as OffscreenCanvas;
    let mounted: Promise<unknown> = Promise.resolve();
    const client: Client = new EngineClient('doc', () => {
        mounted = client.recover(canvas).catch(() => undefined);
    });
    let stored = 0;

    const page = {
        client,
        log,
        async start(): Promise<void> {
            const boot = client.init(canvas);
            const init = await FakeWorker.last.asked('INIT');
            await log.startLog('doc', init['log'] as import('./event-log').LogStart);
            FakeWorker.last.answer(init, { renderer: 'canvas2d', logOpen: true });
            await boot;
        },
        /** Typed; nobody has answered. */
        type(text: string): void {
            client.dispatch(insert(text)).catch(() => undefined);
        },
        clicks(): void {
            client.dispatch(click).catch(() => undefined);
        },
        /** The engine comes to the next `count` commands, and stores their rows. */
        async works(count: number): Promise<void> {
            const { sent } = FakeWorker.last;
            for (const msg of sent.filter((m) => m.cmd).slice(stored, stored + count)) {
                stored += 1;
                await log.appendCommand(stored, msg.cmd!);
                FakeWorker.last.answer(msg, { row: stored, documentChanged: true }, said);
            }
            if (count > 0) await log.writeCleanMarker(false);
        },
        /** What the worker does once the page is gone: nobody hears it. */
        async worksOn(count: number): Promise<void> {
            FakeWorker.last.onmessage = null;
            await page.works(count);
        },
        shown(visibilityState: 'visible' | 'hidden'): void {
            document.visibilityState = visibilityState;
            document.dispatchEvent(new Event('visibilitychange'));
        },
        fire: (type: string) => window.dispatchEvent(new Event(type)),
        /** The page goes, as Chrome lets it: what it times now never runs, not even
         *  in the middle of the next test. */
        goes(): void {
            const timed = vi.spyOn(globalThis, 'setTimeout').mockReturnValue(0 as never);
            page.fire('beforeunload');
            page.fire('pagehide');
            page.shown('hidden');
            timed.mockRestore();
        },
        /** Presses Recover, and gives what the next engine is told. */
        async recovers(): Promise<Sent> {
            const old = FakeWorker.last;
            void client.recoverPreviousSession().catch(() => undefined);
            old.answer(await old.asked('RETIRE'));
            await soon(() => expect(FakeWorker.last).not.toBe(old));
            return FakeWorker.last.asked('RECOVER');
        },
        /** The next engine has done it, with the pages as they were but for `how`. */
        async recovered(recover: Sent, how: object = {}): Promise<void> {
            const evt = {
                type: 'RECOVERED',
                renderer: 'canvas2d',
                zoom: 1,
                device_scale: 1,
                document_restored: true,
            };
            FakeWorker.last.answer(recover, { restored: true, ...how }, evt);
            await mounted;
        },
    };
    return page;
}

const texts = (recover: Sent): string =>
    (recover['commands'] as { cmd: { type: string; text?: string } }[])
        .map(({ cmd }) => cmd.text ?? `<${cmd.type}>`)
        .join('');
/** What the engine that is up now was told to do. */
const told = (): Command[] => FakeWorker.last.sent.flatMap(({ cmd }) => cmd ?? []);

let store: Map<string, string>;
const note = (): string | undefined => store.get('nge.page-tail.engine-log');

function storage(): object {
    const map = new Map<string, string>();
    return Object.assign(
        {
            getItem: (k: string) => map.get(k) ?? null,
            setItem: (k: string, v: string) => void map.set(k, v),
            removeItem: (k: string) => void map.delete(k),
        },
        { map },
    );
}

beforeEach(() => {
    vi.stubGlobal('indexedDB', new IDBFactory());
    vi.stubGlobal('IDBKeyRange', IDBKeyRange);
    vi.stubGlobal('Worker', FakeWorker);
    const local = storage() as { map: Map<string, string> };
    store = local.map;
    vi.stubGlobal('localStorage', local);
    vi.stubGlobal('sessionStorage', storage());
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
});
afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
});

/** A page in which "M" was typed and stored, and "in" still waits. */
async function busyPage() {
    const page = await openPage();
    await page.start();
    page.type('M');
    await page.works(1);
    page.type('i');
    page.type('n');
    return page;
}

describe('a page that goes while the engine is behind', () => {
    it('is offered, and every letter comes back, none twice', async () => {
        const gone = await busyPage();
        gone.goes();
        await gone.worksOn(1); // "i" got into the log after all.

        const next = await openPage();
        await next.start();
        expect(note(), 'it is in the log now').toBeUndefined();
        const [offer] = next.client.previousSessions;
        expect(offer).not.toHaveProperty('lastWordsMissing');
        const recover = await next.recovers();
        expect(texts(recover)).toBe('Min');
        expect(recover['unstored'], 'only "n" is new').toEqual([3]);
        await next.recovered(recover);
        expect(next.client.lastRecovery).toMatchObject({ cause: 'session-restore' });
        expect(next.client.lastRecovery?.lostCommands ?? 0).toBe(0);
    });

    it('is offered though the log says that all is saved: the engine had read nothing', async () => {
        const gone = await openPage();
        await gone.start();
        gone.type('first words');
        expect(gone.client.hasUnsavedChanges, 'told by answers only').toBe(false);
        expect(gone.client.changesUnderWay, 'so the browser asks').toBe(true);
        gone.goes();

        const next = await openPage();
        await next.start();
        expect(next.client.previousSessions).toMatchObject([{ firstWords: 'first words' }]);
        expect(texts(await next.recovers())).toBe('first words');
    });

    it('says before and after how much nobody can bring back', async () => {
        const gone = await busyPage();
        gone.type('x'.repeat(300_000)); // More than a note takes.
        gone.goes();

        const next = await openPage();
        await next.start();
        expect(next.client.previousSessions).toMatchObject([{ lastWordsMissing: true }]);
        const recover = await next.recovers();
        expect(texts(recover)).toBe('Min');
        await next.recovered(recover);
        expect(next.client.lastRecovery).toMatchObject({ lostCommands: 1 });
    });

    it('is offered, and all others with it, when a pasted page was too large for the note', async () => {
        const gone = await busyPage();
        const html = `<p>${'word '.repeat(60_000)}</p>`;
        gone.client.dispatch({ type: 'PASTE_HTML', html } as Command).catch(() => undefined);
        gone.type('!');
        gone.goes();

        const next = await openPage();
        await next.start();
        expect(next.client.previousSessions).toMatchObject([{ lastWordsMissing: true }]);
        const recover = await next.recovers();
        expect(texts(recover)).toBe('Min!');
        await next.recovered(recover);
        expect(next.client.lastRecovery).toMatchObject({ lostCommands: 1 });
    });

    it('counts keys that no command was made of yet', async () => {
        const gone = await busyPage();
        gone.client.typedAhead = () => [undefined];
        gone.goes();
        const next = await openPage();
        await next.start();
        expect(next.client.previousSessions).toMatchObject([{ lastWordsMissing: true }]);
    });

    it('brings the keys, too, that had no engine to go to (#1273)', async () => {
        const gone = await busyPage();
        const keys = [insert('u'), insert('t'), undefined, insert('e')];
        gone.client.typedAhead = () => keys;
        gone.goes();
        const next = await openPage();
        await next.start();
        const recover = await next.recovers();
        expect(texts(recover), 'as far as anybody can say what they are').toBe('Minut');
        await next.recovered(recover);
        expect(next.client.lastRecovery).toMatchObject({ lostCommands: 2 });
    });

    it('may go again before the next engine is done, and once more: then it is without', async () => {
        (await busyPage()).goes();
        for (const [round, expected] of ['Min', 'Min', 'M'].entries()) {
            const page = await openPage();
            await page.start();
            const recover = await page.recovers();
            FakeWorker.last.up();
            expect(texts(recover), `engine ${round + 1}`).toBe(expected);
            if (round < 2) page.goes();
            else {
                await page.recovered(recover);
                expect(page.client.lastRecovery).toMatchObject({ lostCommands: 2 });
            }
        }
    });

    it('may go as often as it likes while the files of the engine do not come', async () => {
        (await busyPage()).goes();
        for (let round = 1; round <= 4; round++) {
            const page = await openPage();
            await page.start();
            expect(texts(await page.recovers()), `page ${round}`).toBe('Min');
            page.goes();
        }
    });

    it('may be loaded anew twice, the second time before an engine has the log', async () => {
        (await busyPage()).goes();
        const second = await openPage();
        void second.client.init({} as OffscreenCanvas).catch(() => undefined);
        await FakeWorker.last.asked('INIT');
        expect(note(), 'set aside with the log, which is still there').toBeUndefined();
        second.goes();

        const third = await openPage();
        await third.start();
        expect(third.client.previousSessions).toHaveLength(1);
        expect(texts(await third.recovers())).toBe('Min');
    });

    it('goes into the copy when another session takes its place', async () => {
        (await busyPage()).goes();
        const page = await openPage();
        await page.start();
        const hangs = FakeWorker.last;
        hangs.up();
        for (const letter of 'new') page.type(letter);
        /* Recover is pressed, and the engine hangs: it is given 3 s to end. */
        vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
        void page.client.recoverPreviousSession().catch(() => undefined);
        await vi.advanceTimersByTimeAsync(6000);
        vi.useRealTimers();
        await soon(() => expect(FakeWorker.last).not.toBe(hangs));
        const recover = await FakeWorker.last.asked('RECOVER');
        expect(texts(recover)).toBe('Min');
        await page.recovered(recover);
        expect(note()).toBeUndefined();

        expect(page.client.previousSessions).toMatchObject([{ lastWordsMissing: true }]);
        const back = await page.recovers();
        expect(texts(back), 'all but the one it hangs in').toBe('ew');
        await page.recovered(back);
        expect(page.client.lastRecovery).toMatchObject({ lostCommands: 1 });
    });

    it('leaves nothing when nothing would be lost', async () => {
        const page = await openPage();
        await page.start();
        page.goes();
        expect(note()).toBeUndefined();
        /* Typed for the document that is on its way: the browser has asked. */
        page.client.dispatch({ type: 'CLOSE_DOCUMENT' } as Command).catch(() => undefined);
        page.type('of the next one');
        page.goes();
        expect(note()).toBeUndefined();
    });
});

/* Issue #1386 - only pages say where a click goes, and the replay of a log has none. */
describe('what was typed behind a click', () => {
    /** The page that brings "Min" back, and with it a click and "there" behind it.
     *  `letGo`: the button had come up, too. */
    async function broughtBack(how?: object, letGo = false) {
        const gone = await busyPage();
        gone.clicks();
        if (letGo) gone.client.clicked(click);
        gone.type('there');
        gone.goes();
        const page = await openPage();
        await page.start();
        expect(page.client.previousSessions[0]).not.toHaveProperty('lastWordsMissing');
        const reports: (number | undefined)[] = [];
        page.client.onRecovery((report) => reports.push(report.lostCommands));
        page.client.onMoreLost((report) => reports.push(report.lostCommands));
        const recover = await page.recovers();
        expect(texts(recover)).toBe('Min');
        await page.recovered(recover, how);
        return { ...page, reports };
    }

    it('is posted once the pages are there', async () => {
        const { client, reports } = await broughtBack();
        expect(client.waitsForPages).toBe(true);
        expect(client.hasUnsavedChanges).toBe(true);
        expect(told()).toEqual([]);
        client.pagesStand(1);
        expect(told()).toEqual([click, insert('there')]);
        expect(client.waitsForPages).toBe(false);
        client.pagesStand(1);
        expect(told(), 'once').toHaveLength(2);
        expect(reports).toEqual([0]);
    });

    it('goes where it was clicked, on a screen with other pixels too', async () => {
        const { client } = await broughtBack();
        client.pagesStand(2);
        expect(told()).toEqual([scaled(1), click, insert('there'), scaled(2)]);
    });

    it('is told to be lost where the pages are others', async () => {
        const later = await broughtBack();
        later.client.pagesStand(undefined);
        expect(later.reports).toEqual([0, 1]);
        expect(later.client.lastRecovery).toMatchObject({ lostCommands: 1 });
        expect([later.client.waitsForPages, told()]).toEqual([false, []]);
    });

    it.each([{ tailDropped: true }, { packageLost: true }, { journalGap: 1 }])(
        'is told so at once when the document is another one: %o',
        async (how) => {
            const { client, reports } = await broughtBack(how);
            expect(client.waitsForPages).toBe(false);
            expect(reports).toEqual([1]);
        },
    );

    it('is not typed into the document that is opened meanwhile', async () => {
        const { client, reports } = await broughtBack();
        client.dispatch({ type: 'CLOSE_DOCUMENT' } as Command).catch(() => undefined);
        client.pagesStand(1);
        expect(told()).toEqual([{ type: 'CLOSE_DOCUMENT' }]);
        expect(reports).toEqual([0, 1]);
    });

    it('is still there when that page goes as well, before the pages are', async () => {
        const second = await broughtBack();
        second.client.typedAhead = () => [insert('!')];
        second.goes();
        const third = await openPage();
        await third.start();
        await third.recovered(await third.recovers());
        third.client.pagesStand(1);
        expect(told()).toEqual([click, insert('there'), insert('!')]);
    });

    describe('on a check box (#1465)', () => {
        const place = { path: { steps: [] }, offset: 7 };
        const hit = {
            type: 'SELECTION_CHANGED',
            control: { clicked: true, kind: { type: 'CHECK_BOX' }, range: { start: place } },
        } as unknown as Told;
        const tick = { type: 'SET_CONTROL_VALUE', at: place, value: { type: 'CHECK' } };
        const asked = (): Sent =>
            FakeWorker.last.sent.findLast(({ cmd }) => cmd?.type === 'PLACE_CARET_AT_POINT')!;

        it('is typed once the box is ticked', async () => {
            const { client } = await broughtBack(undefined, true);
            const stand = client.pagesStand(2);
            expect(told()).toEqual([scaled(1), click]);
            FakeWorker.last.answer(asked(), {}, hit);
            await stand;
            expect(told()).toEqual([scaled(1), click, tick, insert('there'), scaled(2)]);
        });

        it('is still there, and the box to be ticked, when that engine dies as well', async () => {
            const { client, recovered } = await broughtBack(undefined, true);
            const stand = client.pagesStand(1);
            const dead = FakeWorker.last;
            dead.onmessage?.({ data: { trap: true } });
            await stand;
            await soon(() => expect(FakeWorker.last).not.toBe(dead));
            await recovered(await FakeWorker.last.asked('RECOVER'));
            const again = client.pagesStand(1);
            expect(told()).toEqual([click]);
            FakeWorker.last.answer(asked(), {}, hit);
            await again;
            expect(told()).toEqual([click, tick, insert('there')]);
        });

        it('is not ticked in the document that is opened meanwhile', async () => {
            const { client } = await broughtBack(undefined, true);
            const stand = client.pagesStand(1);
            client.dispatch({ type: 'CLOSE_DOCUMENT' } as Command).catch(() => undefined);
            FakeWorker.last.answer(asked(), {}, hit);
            await stand;
            expect(told()).toEqual([click, { type: 'CLOSE_DOCUMENT' }]);
        });
    });
});

/* Issue #1464 - nobody runs the click again that an engine died in. */
describe('what was typed while the next engine started, behind a click that is lost', () => {
    const at = (offset: number) => ({ path: { steps: [] }, offset });
    const selected = (from: number, to: number) => ({
        type: 'SELECTION_CHANGED',
        range: { start: at(from), end: at(to) },
        selection_kind: { kind: 'LINEAR' },
    });
    const beside = {
        type: 'SET_SELECTION',
        range: { start: at(5), end: at(5) },
        caret: at(5),
    };

    /** The engine dies in a click, and the next one is not up yet. */
    async function diedInAClick() {
        const page = await openPage();
        await page.start();
        page.clicks();
        const dead = FakeWorker.last;
        dead.tell(selected(2, 5));
        const { id } = dead.sent.find(({ cmd }) => cmd !== undefined)!;
        dead.onmessage?.({ data: { id, trap: true } });
        await soon(() => expect(FakeWorker.last).not.toBe(dead));
        const recover = await FakeWorker.last.asked('RECOVER');
        const reports: object[] = [];
        page.client.onMoreLost((report) => reports.push(report));
        return { ...page, recover, reports };
    }

    it('is said to stand where the cursor was, and takes the place of nothing', async () => {
        const { client, reports, recovered, recover } = await diedInAClick();
        await recovered(recover);
        client.typedAhead = () => [insert('x')];
        client.keysGo();
        expect(told()).toEqual([beside]);
        expect(reports).toMatchObject([{ typedElsewhere: 'click', lostCommands: 0 }]);
        client.keysGo();
        expect(reports, 'once').toHaveLength(1);
    });

    it('nothing was typed: nothing is said, and what was selected stays so', async () => {
        const { client, reports, recovered, recover } = await diedInAClick();
        await recovered(recover);
        client.keysGo();
        expect([told(), reports]).toEqual([[], []]);
    });

    it('is typed there by the next page, too, and that one says it', async () => {
        const gone = await diedInAClick();
        gone.client.typedAhead = () => [insert('x')];
        gone.goes();
        const next = await openPage();
        await next.start();
        const recover = await next.recovers();
        expect((recover['commands'] as Sent[]).map(({ cmd }) => cmd)).toEqual([beside, insert('x')]);
        await next.recovered(recover);
        next.client.keysGo();
        expect(next.client.lastRecovery).toMatchObject({
            typedElsewhere: 'click',
            lostCommands: 0,
        });
    });
});

/** The page behind a reload that carries the document: what its engine is told. */
async function carriedOver() {
    const page = await openPage();
    void page.client.init({} as OffscreenCanvas).catch(() => undefined);
    const first = FakeWorker.last;
    await soon(() => expect(FakeWorker.last).not.toBe(first));
    return { page, recover: await FakeWorker.last.asked('RECOVER') };
}

describe('a reload that carries the document', () => {
    it('out of an engine that hangs goes on behind the command it hangs in', async () => {
        const page = await busyPage();
        vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
        const prepared = page.client.prepareCarryOver();
        await vi.advanceTimersByTimeAsync(3000);
        vi.useRealTimers();
        await prepared;
        expect(page.client.changesUnderWay, 'nobody is asked: all of it goes along').toBe(false);
        page.goes();

        const { page: next, recover } = await carriedOver();
        expect(texts(recover)).toBe('Mn');
        await next.recovered(recover);
        await soon(() =>
            expect(next.client.lastRecovery).toMatchObject({
                cause: 'page-reload',
                lostCommands: 1,
            }),
        );
    });

    it('out of an engine that was only slow leaves out nothing', async () => {
        const page = await busyPage();
        vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
        const prepared = page.client.prepareCarryOver();
        await vi.advanceTimersByTimeAsync(3000);
        vi.useRealTimers();
        await prepared;
        await page.works(1); // It comes to "i" before the page is gone.
        page.goes();

        const { page: next, recover } = await carriedOver();
        expect(texts(recover)).toBe('Min');
        await next.recovered(recover);
        await soon(() => expect(next.client.lastRecovery).toMatchObject({ lostCommands: 0 }));
    });

    it('out of a crash brings what was typed behind it, too (#1273)', async () => {
        const page = await busyPage();
        /* It died between two commands: none of them is to blame. */
        const dead = FakeWorker.last;
        dead.onmessage?.({ data: { trap: true } } as MessageEvent);
        await soon(() => expect(FakeWorker.last).not.toBe(dead));
        await FakeWorker.last.asked('RECOVER');
        page.client.typedAhead = () => [insert('u'), insert('t')];
        await page.client.prepareCarryOver();
        page.goes();

        const { page: next, recover } = await carriedOver();
        expect(texts(recover)).toBe('Minut');
        await next.recovered(recover);
        await soon(() => expect(next.client.lastRecovery).toMatchObject({ lostCommands: 0 }));
    });
});

describe('a page that stays', () => {
    it('takes its note back', async () => {
        const page = await busyPage();
        page.shown('hidden');
        expect(note()).toBeDefined();
        page.shown('visible');
        expect(note()).toBeUndefined();

        vi.useFakeTimers();
        page.fire('beforeunload');
        expect(note(), 'the browser asks').toBeDefined();
        vi.advanceTimersByTime(2000);
        expect(note(), 'and somebody has said no').toBeUndefined();
    });

    it('out of sight it goes on with its note as long as the engine is behind', async () => {
        const page = await busyPage();
        vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
        const timed = vi.spyOn(globalThis, 'setTimeout');
        page.shown('hidden');
        const first = note();
        await page.works(1);
        vi.advanceTimersByTime(2000);
        expect(note()).toBeDefined();
        expect(note()).not.toBe(first);
        await page.works(1);
        FakeWorker.last.onmessage?.({ data: { stored: 3 } });
        vi.advanceTimersByTime(2000);
        expect(note(), 'the log has it all').toBeUndefined();
        const looks = timed.mock.calls.filter(([, ms]) => ms === 2000);
        expect(looks, 'one is asked for by each that found something').toHaveLength(2);
    });
});

/** All that a stranger finds in the note `text`. */
function unread(text: string): string {
    const { tail } = JSON.parse(text);
    return text + atob(typeof tail === 'string' ? tail : tail.box);
}

describe('a document with a password', () => {
    it('leaves nothing readable, and comes back in its own tab', async () => {
        const gone = await busyPage();
        FakeWorker.last.tell({ type: 'DOCUMENT_PASSWORD', state: 'Set' });
        gone.type('geheim');
        await soon(() => {
            gone.goes();
            expect(JSON.parse(note()!)).toHaveProperty('tail');
        });
        expect(unread(note()!)).not.toMatch(/geheim|INSERT/);

        const next = await openPage();
        await next.start();
        expect(texts(await next.recovers())).toBe('Mingeheim');

        /* No engine has said yet that the document has a password. */
        next.client.typedAhead = () => [insert('wort')];
        await soon(() => {
            next.goes();
            expect(JSON.parse(note()!)).toHaveProperty('tail');
        });
        expect(unread(note()!)).not.toMatch(/geheim|wort|INSERT/);
        const third = await openPage();
        await third.start();
        expect(texts(await third.recovers())).toBe('Mingeheimwort');
    });

    it('is stored unreadable, too, where no engine starts for it', async () => {
        const gone = await busyPage();
        const [, typed] = FakeWorker.last.sent.filter((m) => m.cmd);
        FakeWorker.last.answer(typed!, { row: 2, documentChanged: true }, said); // Its row is not stored.
        FakeWorker.last.tell({ type: 'DOCUMENT_PASSWORD', state: 'Set' });
        await soon(() => {
            gone.goes();
            expect(JSON.parse(note()!)).toHaveProperty('tail');
        });

        const next = await openPage();
        await next.start();
        const recover = await next.recovers();
        FakeWorker.last.answer(recover, { ok: false, error: 'the engine file did not come' });
        await soon(async () => {
            const { commands } = await next.log.loadRecoveryLog();
            expect(commands).toMatchObject([{ seq: 1 }, { seq: 2, cmd: insert('i') }]);
            expect(commands[1]).toHaveProperty('sealed', true);
        });
    });
});
