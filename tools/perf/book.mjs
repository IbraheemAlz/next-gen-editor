/**
 * A book of 300 pages, measured (`node run.mjs --book`; no gate).
 *
 * `run.mjs` times a letter in a document that holds one paragraph over and
 * over. This asks what the rest of a day with a thesis costs: the book of
 * `ts/e2e/helpers/book.ts`, each action near its beginning and near page 200 in
 * turns, the middle one of the rounds.
 *
 * On a machine that does other things as well the clock on the wall says
 * little. So each action is also given in processor time, of the engine's
 * worker and of the page (Linux: `/proc/<pid>/task/<tid>/schedstat`), and in
 * what it made the page ask of the engine: how many commands, how many
 * paragraphs were laid out.
 */
import { readdirSync, readFileSync } from 'node:fs';
import { chromium } from 'playwright';
import { makeBook } from '../../ts/e2e/helpers/book.ts';

/* ------------------------------------------------------ processor time -- */

const read = (file) => {
    try {
        return readFileSync(file, 'utf8');
    } catch {
        return '';
    }
};

/** The parent of a process, `undefined` when it is gone. */
const parentOf = (pid) => {
    const stat = read(`/proc/${pid}/stat`);
    return stat === '' ? undefined : Number(stat.slice(stat.lastIndexOf(')') + 2).split(' ')[1]);
};

/** The pages below the browser process `root` that run an engine, each with
 *  the threads that do its work: its main thread and the engine's worker. */
function enginePages(root) {
    const parents = new Map();
    for (const d of readdirSync('/proc')) if (/^\d+$/.test(d)) parents.set(Number(d), parentOf(d));
    const below = (pid) => {
        for (let p = pid, i = 0; p && i < 8; p = parents.get(p), i += 1) if (p === root) return true;
        return false;
    };
    const found = [];
    for (const pid of parents.keys()) {
        if (!below(pid) || !read(`/proc/${pid}/cmdline`).includes('--type=renderer')) continue;
        const workers = readdirSync(`/proc/${pid}/task`).filter((tid) =>
            read(`/proc/${pid}/task/${tid}/comm`).startsWith('DedicatedWorker'),
        );
        if (workers.length > 0) found.push({ page: [`/proc/${pid}/task/${pid}`], engine: workers.map((t) => `/proc/${pid}/task/${t}`) });
    }
    return found;
}

/** The threads of `page`: of the pages with an engine the one whose main thread
 *  runs while this one is kept busy. */
export async function threadsOf(root, page) {
    const all = enginePages(root);
    const before = all.map((t) => spent(t.page).ran);
    await page.evaluate(() => {
        for (const until = performance.now() + 60; performance.now() < until; );
    });
    const ran = all.map((t, i) => spent(t.page).ran - before[i]);
    const most = ran.indexOf(Math.max(...ran));
    if (most < 0) throw new Error('no page with an engine below the browser');
    return all[most];
}

/** Milliseconds a set of threads ran, and waited for a processor. */
const spent = (tasks) => {
    let ran = 0;
    let waited = 0;
    for (const task of tasks) {
        const [run, wait] = read(`${task}/schedstat`).split(' ').map(Number);
        ran += (run || 0) / 1e6;
        waited += (wait || 0) / 1e6;
    }
    return { ran, waited };
};

const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/* ---------------------------------------------------------- the editor -- */

/** Runs in the page before anything else: which commands are sent, which are
 *  still waiting for their answer, when the first input of an action came. */
export function watch() {
    const waiting = new Map();
    const w = (window.__book = { sent: {}, waiting, since: undefined, events: {} });
    const Own = window.Worker;
    window.Worker = class extends Own {
        constructor(...args) {
            super(...args);
            super.addEventListener('message', (e) => {
                waiting.delete(e.data?.id);
                const type = e.data?.evt?.type;
                if (type) w.events[type] = (w.events[type] ?? 0) + 1;
            });
        }
        postMessage(message, ...rest) {
            const type = message?.cmd?.type;
            if (type) {
                w.sent[type] = (w.sent[type] ?? 0) + 1;
                waiting.set(message.id, type);
            }
            return super.postMessage(message, ...rest);
        }
    };
    for (const type of ['keydown', 'beforeinput', 'pointerdown', 'wheel', 'change', 'compositionstart']) {
        window.addEventListener(type, () => (w.since ??= performance.now()), true);
    }
    const frame = () => new Promise((done) => requestAnimationFrame(done));
    /** Nothing waits for an answer, and two frames later nothing does either:
     *  how long ago the first input of this action was. */
    w.calm = async () => {
        for (;;) {
            while (waiting.size > 0) await new Promise((done) => setTimeout(done, 4));
            await frame();
            await frame();
            if (waiting.size === 0) return w.since === undefined ? 0 : performance.now() - w.since;
        }
    };
    w.begin = () => {
        w.since = undefined;
        w.sent = {};
        w.events = {};
    };
}

export class Editor {
    static async start(origin) {
        const server = await chromium.launchServer({
            channel: 'chrome',
            headless: true,
            args: ['--disable-blink-features=FileSystemAccessLocal'],
        });
        const browser = await chromium.connect(server.wsEndpoint());
        const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
        const page = await context.newPage();
        const editor = new Editor();
        Object.assign(editor, { server, browser, context, page, problems: [] });
        page.on('pageerror', (e) => editor.problems.push(String(e).slice(0, 300)));
        page.on('console', (m) => {
            if (m.type() === 'error') editor.problems.push(m.text().slice(0, 300));
        });
        await page.addInitScript(watch);
        await page.goto(origin, { waitUntil: 'load', timeout: 120_000 });
        await page.waitForFunction(() => window.__paintIdle === true, undefined, { timeout: 120_000 });
        editor.threads = await threadsOf(server.process().pid, page);
        return editor;
    }

    processor() {
        const engine = spent(this.threads.engine);
        const page = spent(this.threads.page);
        return { engine: engine.ran, page: page.ran, waited: engine.waited + page.waited };
    }

    send(command) {
        return this.page.evaluate(async (c) => {
            const reply = await window.__dispatch(c);
            if (reply.type === 'ERROR') throw new Error(`${c.type}: ${reply.kind} ${reply.message}`);
            return reply;
        }, command);
    }

    calm() {
        return this.page.evaluate(() => window.__book.calm());
    }

    /** Until neither the engine nor the page has anything left to do. */
    async quiet(limit = 120_000) {
        const until = Date.now() + limit;
        await this.calm();
        for (let still = 0, last = this.processor(); still < 2 && Date.now() < until; ) {
            await sleep(120);
            const now = this.processor();
            const busy = now.engine - last.engine + (now.page - last.page) + (now.waited - last.waited);
            still = busy < 6 ? still + 1 : 0;
            last = now;
        }
    }

    stats() {
        return this.send({ type: 'REQUEST_STATS' });
    }

    /** What `act` costs: until its answers are on the page, and until nothing
     *  that follows from it runs any more. */
    async cost(act) {
        await this.quiet();
        const laid = await this.stats();
        await this.page.evaluate(() => window.__book.begin());
        const before = this.processor();
        const started = performance.now();
        const answer = await act(this.page, this);
        const shown = (await this.calm()) || performance.now() - started;
        const inputs = this.processor();
        await this.quiet();
        const after = this.processor();
        const { sent, events } = await this.page.evaluate(() => {
            const { sent, events } = window.__book;
            return { sent: { ...sent }, events: { ...events } };
        });
        const now = await this.stats();
        delete sent.REQUEST_STATS;
        return {
            answer,
            shown,
            engine: after.engine - before.engine,
            page: after.page - before.page,
            firstEngine: inputs.engine - before.engine,
            waited: after.waited - before.waited,
            laidOut: now.paragraph_cache_misses - laid.paragraph_cache_misses,
            asked: now.paragraph_cache_hits - laid.paragraph_cache_hits,
            sent,
            events,
            heapMb: now.wasm_heap_bytes / 1048576,
        };
    }

    async open(bytes, name = 'book.docx') {
        await this.page
            .locator('.nge-fm input[type="file"]')
            .setInputFiles({
                name,
                mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
                buffer: Buffer.from(bytes),
            });
        await this.page.waitForFunction(() => window.__book.events.DOCUMENT_LOADED > 0, undefined, { timeout: 300_000 });
    }

    async close() {
        await this.browser.close();
        await this.server.close();
    }
}

export const middle = (list) => [...list].sort((a, b) => a - b)[Math.floor(list.length / 2)];

export { makeBook };

/* ------------------------------------------------------ what is measured -- */

const key = (name) => (page) => page.keyboard.press(name);
const undo = key('Control+z');
const send = (command) => (_page, editor) => editor.send(command);

/** What one does near the beginning and near page 200, in turns: `rounds`
 *  times, each time taken back with `after`. */
const IN_PLACE = [
    { name: 'a letter', rounds: 5, act: (page) => page.keyboard.type('x'), after: undo },
    /* What every letter asks for besides, while the document has a picture (#1163). */
    { name: 'the places of the pictures', rounds: 5, act: send({ type: 'GET_IMAGE_RECTS' }) },
    { name: '60 letters without a pause', rounds: 1, act: (page) => page.keyboard.type('x'.repeat(60)), after: undo },
    { name: 'arrow right', rounds: 5, act: key('ArrowRight') },
    { name: 'arrow down', rounds: 5, act: key('ArrowDown') },
    { name: 'Enter', rounds: 3, act: key('Enter'), after: undo },
    { name: 'a page break (Ctrl+Enter)', rounds: 3, act: key('Control+Enter'), after: undo },
    { name: 'its undo', rounds: 3, before: key('Control+Enter'), act: undo },
    { name: 'mark a page (Shift+PageDown)', rounds: 3, act: key('Shift+PageDown'), after: key('ArrowLeft') },
    { name: 'a footnote', rounds: 1, act: send({ type: 'INSERT_FOOTNOTE' }), after: undo },
    { name: 'PageDown', rounds: 3, act: key('PageDown') },
];

/** What one does with the whole book, once. */
const WHOLE = [
    { name: 'Ctrl+End', act: key('Control+End') },
    { name: 'Ctrl+Home', act: key('Control+Home') },
    { name: 'mark everything (Ctrl+A)', act: key('Control+a') },
    { name: 'bold on everything', act: key('Control+b') },
    { name: 'its undo', act: undo },
    { name: 'all fields (F9)', act: key('F9') },
    { name: 'its undo', act: undo },
    {
        name: 'margins of the whole document',
        act: send({ type: 'SET_PAGE_SETUP', apply_to: 'WholeDocument', margins: { left_pt: 90, right_pt: 90 } }),
    },
    { name: 'its undo', act: undo },
    { name: 'Replace All (2,000 places)', act: replaceAll },
    { name: 'its undo', act: undo },
    { name: 'save (.docx)', act: send({ type: 'SAVE_DOCUMENT', format: 'docx' }) },
    { name: 'PDF', act: send({ type: 'EXPORT_PDF', conformance: 'A1b' }) },
    { name: '.html', act: send({ type: 'SAVE_DOCUMENT', format: 'html' }) },
];

function replaceAll(_page, editor) {
    const query = { text: editor.facts.word, match_case: false, whole_words: false };
    return editor.send({ type: 'REPLACE_ALL_MATCHES', query, replacement: 'seaport' });
}

const focus = (page) =>
    page.evaluate(() => document.querySelector('textarea[data-nge-hidden-input]').focus());

/** The caret behind `word`, which stands in the book once. */
async function goBehind(editor, word) {
    const query = { text: word, match_case: true, whole_words: false };
    const { range } = await editor.send({ type: 'GO_TO_MATCH', query, to: { type: 'NEXT' } });
    const { end } = range;
    await editor.send({ type: 'SET_SELECTION', range: { start: end, end }, caret: end });
    await focus(editor.page);
}

const round = (x) => Math.round(x * 10) / 10;
const middleOf = (costs, what) => round(middle(costs.map((c) => c[what])));

/**
 * The book opened at `origin` and worked in; one line per action, printed when
 * it is done. `engine` and `page` are processor time of the engine's worker and
 * of the page until nothing runs any more, `shown` is the time on the clock
 * until every answer is on the page.
 */
export async function measureBook(origin, options = {}) {
    const { bytes, facts } = makeBook(options);
    const editor = await Editor.start(origin);
    editor.facts = facts;
    const row = (name, where, costs) =>
        console.log(
            `  ${name.padEnd(34)} ${where.padEnd(10)}` +
                ` engine ${String(middleOf(costs, 'engine')).padStart(8)} ms` +
                ` page ${String(middleOf(costs, 'page')).padStart(8)} ms` +
                ` shown ${String(middleOf(costs, 'shown')).padStart(9)} ms` +
                ` | paragraphs asked ${String(middleOf(costs, 'asked')).padStart(6)}` +
                ` laid out ${String(middleOf(costs, 'laidOut')).padStart(6)}` +
                ` | heap ${Math.round(Math.max(...costs.map((c) => c.heapMb)))} MiB`,
        );
    try {
        row('open', 'first page', [await editor.cost(() => editor.open(bytes))]);
        const all = send({ type: 'EXPAND_LAYOUT', target_y: 1e9 });
        row('lay out the rest', '', [await editor.cost(all)]);
        const places = [
            ['page 10', facts.places[0]],
            ['page 183', facts.places[7]],
        ];
        for (const { name, rounds, before, act, after } of IN_PLACE) {
            const costs = places.map(() => []);
            for (let n = 0; n < rounds; n += 1) {
                for (const [i, [, word]] of places.entries()) {
                    await goBehind(editor, word);
                    if (before) await before(editor.page, editor);
                    costs[i].push(await editor.cost(act));
                    if (after) await after(editor.page, editor);
                }
            }
            for (const [i, [where]] of places.entries()) row(name, where, costs[i]);
        }
        await goBehind(editor, facts.places[7]);
        for (const { name, act } of WHOLE) {
            if (name !== 'its undo') await focus(editor.page);
            row(name, '', [await editor.cost(act)]);
        }
        const { pages, words } = await editor.page.evaluate(() => ({
            pages: document.querySelector('.nge-page-counter')?.textContent,
            words: document.querySelector('.nge-statusbar__stat[title^="Words"]')?.textContent,
        }));
        console.log(`  at the end: ${pages}, ${words}; ${editor.problems.length} errors on the console`);
        for (const problem of editor.problems) console.log(`    ${problem}`);
    } finally {
        await editor.close();
    }
}
