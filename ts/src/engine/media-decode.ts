/* Issues #506 / #1179 - the pictures of the pages, decoded by the browser
 * between the commands of the worker. Kept out of `engine.worker.ts` (which
 * imports the wasm engine and cannot be loaded by vitest), so that the order of
 * things is unit-tested.
 *
 * The Canvas2D backend paints a picture from a decoded `ImageBitmap` and a grey
 * placeholder while there is none. Which pictures are wanted, how large, and
 * which bitmap goes when there is no room, the engine says
 * (`engine-wasm/src/page_pictures.rs`): only what the pages with a canvas show.
 * A document of fifty photos used to be decoded whole, inside the turn of the
 * command that opened it: for seconds no key was answered.
 *
 * So each step here is a turn of its own in the worker's queue, the decoding
 * itself is none, and after every picture the engine is asked anew: by then
 * another page may be in view, or the picture gone. */

/** A picture file of the document (`Engine.media_entries()`). */
export interface MediaEntry {
    rel_id: string;
    mime: string;
    bytes: Uint8Array;
}

/** A picture a page shows and the engine has no sharp bitmap for
 *  (`Engine.wanted_pictures()`). */
export interface WantedPicture {
    name: string;
    /** Which file the name means: a name is given again (issue #674). */
    sign: string;
    width: number;
    height: number;
}

/** What the browser decodes, and at which size; 0: as it is. */
export interface PictureFile {
    mime: string;
    bytes: Uint8Array;
    width: number;
    height: number;
}

export interface PictureLoaderIo<Bitmap> {
    /** Run `step` in its turn among the commands. */
    turn<T>(step: () => T | Promise<T>): Promise<T>;
    /** The pictures the pages want, the most urgent first. In a turn. */
    wanted(): readonly WantedPicture[];
    /** In a turn, like the two behind it. */
    file(picture: WantedPicture): PictureFile | undefined;
    register(picture: WantedPicture, file: PictureFile, bitmap: Bitmap): void;
    /** Bring the pages up to date. */
    paint(): Promise<void>;
    decode(file: PictureFile): Promise<Bitmap>;
    now(): number;
    warn(message: string, error: unknown): void;
}

/** The first picture is on the page at once, more of them at most this often: a
 *  page of small ones is not painted anew for each. */
const PAINT_EVERY_MS = 80;

/** Decodes what the pages want, one picture after the other. */
export class PictureLoader<Bitmap> {
    /** What the browser cannot decode: the engine goes on wanting it. */
    private readonly failed = new Set<string>();
    private running: Promise<void> | undefined;

    constructor(private readonly io: PictureLoaderIo<Bitmap>) {}

    /** Another document has other pictures. */
    reset(): void {
        this.failed.clear();
    }

    /** The pages may show other pictures now, or the same at another size. In a
     *  turn, behind the paint; returns at once. */
    look(): void {
        if (this.running || !this.next()) return;
        const run = this.run()
            .catch((e: unknown) => this.io.warn('[worker] the pictures stopped:', e))
            .finally(() => this.ended(run));
        this.running = run;
    }

    /** Once everything the pages show is painted, as far as it can be. Never
     *  wait for it inside a turn. */
    async settled(): Promise<void> {
        while (this.running) await this.running;
    }

    private ended(run = this.running): void {
        if (this.running === run) this.running = undefined;
    }

    private next(): WantedPicture | undefined {
        return this.io.wanted().find((p) => !this.failed.has(signOf(p)));
    }

    private async run(): Promise<void> {
        const { io } = this;
        let painted = -Infinity;
        let unseen = false;
        for (;;) {
            const job = await io.turn(async () => {
                if (unseen && (!this.next() || io.now() - painted >= PAINT_EVERY_MS)) {
                    unseen = false;
                    await io.paint();
                    painted = io.now();
                }
                const picture = this.next();
                /* Still in the turn: the next command that looks starts anew. */
                if (!picture) this.ended();
                return picture && { picture, file: this.fileOf(picture) };
            });
            if (!job) return;
            const { picture, file } = job;
            if (!file) continue;
            let bitmap: Bitmap;
            try {
                bitmap = await io.decode(file);
            } catch (e: unknown) {
                this.giveUp(picture, e);
                continue;
            }
            await io.turn(() => io.register(picture, file, bitmap));
            unseen = true;
        }
    }

    private fileOf(picture: WantedPicture): PictureFile | undefined {
        const file = this.io.file(picture);
        if (!file) this.giveUp(picture, 'no browser reads this file');
        return file;
    }

    /** Said once; the renderer keeps the placeholder for it. */
    private giveUp(picture: WantedPicture, why: unknown): void {
        this.failed.add(signOf(picture));
        this.io.warn(`[worker] image decode failed (${picture.name}):`, why);
    }
}

const signOf = ({ name, sign }: WantedPicture): string => `${sign} ${name}`;
