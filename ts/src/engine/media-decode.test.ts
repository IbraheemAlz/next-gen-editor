/* Issues #506 / #1179 - the pictures of the pages are decoded between the
 * commands, one after the other, and only while a page wants them. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
    PictureLoader,
    type PictureFile,
    type PictureLoaderIo,
    type WantedPicture,
} from './media-decode';

const name = (i: number): string => `p${i}`;

/** A worker with a queue and an engine that knows which pictures are on the
 *  pages; time moves only while something is decoded. */
class Desk implements PictureLoaderIo<string> {
    log: string[] = [];
    decoded: string[] = [];
    bitmaps = new Map<string, string>();
    warnings: string[] = [];
    clock = 0;
    decodeMs = 100;
    decodeFails = new Set<string>();
    /** What the pages show, the page in view first. */
    pages: string[] = [];
    private queue: Promise<unknown> = Promise.resolve();
    private gate: (() => void) | undefined;
    readonly loader = new PictureLoader<string>(this);

    constructor(private media: Map<string, string>) {}

    turn = <T>(step: () => T | Promise<T>): Promise<T> => {
        const run = this.queue.then(step);
        this.queue = run.catch(() => undefined);
        return run;
    };
    /** A command of the user: it runs in its turn, and looks behind it. */
    command = (what: string, act: () => void = () => undefined): Promise<void> =>
        this.turn(() => {
            this.log.push(what);
            act();
            this.loader.look();
        });

    wanted = (): WantedPicture[] =>
        this.pages
            .filter((n) => this.media.has(n) && this.bitmaps.get(n) !== this.media.get(n))
            .map((n) => ({ name: n, sign: this.media.get(n)!, width: 600, height: 450 }));
    file = (p: WantedPicture): PictureFile | undefined =>
        this.media.has(p.name)
            ? { mime: 'image/jpeg', bytes: new TextEncoder().encode(p.sign), width: 600, height: 450 }
            : undefined;
    register = (p: WantedPicture, _: PictureFile, bitmap: string): void => {
        this.log.push(`register ${p.name}`);
        if (this.media.get(p.name) === p.sign) this.bitmaps.set(p.name, bitmap);
    };
    paint = async (): Promise<void> => {
        this.log.push('paint');
    };
    decode = async (file: PictureFile): Promise<string> => {
        const sign = new TextDecoder().decode(file.bytes);
        this.decoded.push(sign);
        if (this.held) await new Promise<void>((go) => (this.gate = go));
        this.clock += this.decodeMs;
        if (this.decodeFails.has(sign)) throw new Error('no picture');
        return sign;
    };
    now = (): number => this.clock;
    warn = (message: string): void => {
        this.warnings.push(message);
    };

    /** The browser takes its time, until `release`. */
    held = false;
    async waiting(): Promise<void> {
        await vi.waitFor(() => expect(this.gate).toBeDefined());
    }
    release(): void {
        this.held = false;
        this.gate?.();
        this.gate = undefined;
    }
    change(n: string, sign: string): void {
        this.media.set(n, sign);
    }
}

const desk = (count: number, pages: number[]): Desk => {
    const d = new Desk(new Map(Array.from({ length: count }, (_, i) => [name(i), `bytes ${i}`])));
    d.pages = pages.map(name);
    return d;
};

afterEach(() => vi.useRealTimers());

describe('PictureLoader', () => {
    it('of a hundred pictures only the three on the pages are decoded', async () => {
        const d = desk(100, [40, 41, 50]);
        await d.command('open');
        await d.loader.settled();
        expect(d.decoded).toEqual(['bytes 40', 'bytes 41', 'bytes 50']);
        expect(d.warnings).toEqual([]);
    });

    it('a page without pictures costs nothing', async () => {
        const d = desk(3, []);
        await d.command('type');
        await d.loader.settled();
        expect(d.log).toEqual(['type']);
    });

    it('keys that come while the browser decodes are answered first', async () => {
        const d = desk(2, [0, 1]);
        d.held = true;
        await d.command('open');
        await d.waiting();
        await d.command('a');
        await d.command('b');
        expect(d.log).toEqual(['open', 'a', 'b']);
        d.release();
        await d.loader.settled();
        expect(d.log).toEqual(['open', 'a', 'b', 'register p0', 'paint', 'register p1', 'paint']);
    });

    it('who scrolls on gets the pictures of the page in view, not those of the way', async () => {
        const d = desk(100, [0, 1, 2, 3]);
        d.held = true;
        await d.command('open');
        await d.waiting();
        await d.command('scroll', () => (d.pages = [name(90), name(91)]));
        d.release();
        await d.loader.settled();
        expect(d.decoded).toEqual(['bytes 0', 'bytes 90', 'bytes 91']);
    });

    it('the first picture is there at once, small ones behind it together', async () => {
        const d = desk(6, [0, 1, 2, 3, 4, 5]);
        d.decodeMs = 20;
        await d.command('open');
        await d.loader.settled();
        const paints = d.log.map((l) => (l === 'paint' ? '|' : '.')).join('');
        /* open, 0 | 1 2 3 4 | 5 | */
        expect(paints).toBe('..|....|.|');
    });

    it('one that cannot be decoded is said once and never asked for again', async () => {
        const d = desk(3, [0, 1, 2]);
        d.decodeFails.add('bytes 1');
        await d.command('open');
        await d.loader.settled();
        await d.command('type');
        await d.loader.settled();
        expect(d.decoded).toEqual(['bytes 0', 'bytes 1', 'bytes 2']);
        expect(d.warnings).toHaveLength(1);
        expect(d.warnings[0]).toContain('p1');
        /* Another picture under the same name is another matter (#674) ... */
        d.change('p1', 'good');
        await d.command('undo');
        await d.loader.settled();
        expect(d.bitmaps.get('p1')).toBe('good');
        /* ... and so is another document. */
        d.change('p1', 'bytes 1');
        d.loader.reset();
        await d.command('open');
        await d.loader.settled();
        expect(d.warnings).toHaveLength(2);
    });

    it('a picture that is replaced while the browser decodes it is decoded again', async () => {
        const d = desk(1, [0]);
        d.held = true;
        await d.command('insert');
        await d.waiting();
        await d.command('undo, insert another', () => d.change('p0', 'other'));
        d.release();
        await d.loader.settled();
        expect(d.decoded).toEqual(['bytes 0', 'other']);
        expect(d.bitmaps.get('p0')).toBe('other');
    });

    it('whoever waits for the pages waits for every picture, also a new one', async () => {
        const d = desk(2, [0]);
        d.held = true;
        await d.command('open');
        await d.waiting();
        let settled = false;
        const wait = d.loader.settled().then(() => (settled = true));
        await d.command('scroll', () => (d.pages = [name(0), name(1)]));
        expect(settled).toBe(false);
        d.release();
        await wait;
        expect(d.bitmaps.size).toBe(2);
        expect(d.log.at(-1)).toBe('paint');
    });

    it('a command right behind the last picture starts anew', async () => {
        const d = desk(2, [0]);
        await d.command('open');
        /* Queued behind the turn that finds nothing more to do. */
        const later = d.loader.settled();
        for (let i = 0; i < 20 && !d.log.includes('paint'); i++) await Promise.resolve();
        await d.command('scroll', () => (d.pages = [name(1)]));
        await later;
        await d.loader.settled();
        expect(d.bitmaps.size).toBe(2);
    });

    it('an engine that throws ends the run with a word, not the worker', async () => {
        const d = desk(1, [0]);
        d.file = () => {
            throw new Error('busy');
        };
        await d.command('open');
        await d.loader.settled();
        expect(d.warnings).toHaveLength(1);
    });
});
