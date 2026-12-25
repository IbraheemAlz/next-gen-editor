/* Issue #675 — what is typed behind a paste goes behind it.
 *
 * The engine takes commands in the order they are posted, and a key posts its
 * own at once. A paste often cannot: a picture file is read and measured first,
 * and without a `paste` event (the Paste button) the browser is asked for the
 * clipboard. So a paste takes its PLACE in the order when it is asked for and
 * posts there later; what the keys post meanwhile waits behind it.
 *
 * Never for long. A browser may ask the user for leave first, and a question
 * nobody answers must not hold the keyboard: after `LONGEST_WAIT_MS` the keys go
 * ahead, and the paste goes where the caret is by then. Where nobody is asked
 * (any more) the data only takes its time, a large picture on a slow machine for
 * example: the paste says that it is `coming`, and the keys stay behind it.
 *
 * Issue #98 — and all of it waits while there is no engine to post to (`hold`):
 * it crashed, and somebody who is typing does not stop for that. Issue #1273 — a
 * page that goes away then takes along what waits (`ahead`). */
import type { Command } from '../engine/types';

/** How long a place keeps the others waiting while the browser may be asking the
 *  user. */
export const LONGEST_WAIT_MS = 2_000;

/** How long it does once what belongs there is on its way: only a browser that
 *  never comes back from a read should reach the end of it. */
export const LONGEST_READ_MS = 20_000;

type Post<T> = () => Promise<T>;

/** A place in the order. */
export interface Place {
    /** Post here: at once when nothing in front is still awaited. `cmd`: what is
     *  posted, where that is one command. */
    run<T>(post: Post<T>, cmd?: Command): Promise<T>;
    /** Nothing more comes here: whatever waits behind it goes. */
    leave(): void;
}

/** The place of a paste: the others do not wait behind it for ever. */
export interface PastePlace extends Place {
    /** Nobody is asked anything (any more), and what is pasted is being read. */
    coming(): void;
    /** Issue #1493 — it was taken behind the OK of a dialog, and the dialog has
     *  to stay: nobody gets what was typed since. */
    drop(): void;
}

export interface PostOrder {
    /** Post now, or behind the paste that is still reading. `cmd`: as in
     *  {@link Place.run}. */
    run<T>(post: Post<T>, cmd?: Command): Promise<T>;
    /** Take a place now, to post in it later. */
    place(): PastePlace;
    /** Post nothing until `release`; everything keeps its order. */
    hold(): void;
    release(): void;
    /** Whether a post would have to wait. */
    readonly waiting: boolean;
    /** Issue #259 — a place the others wait behind however long it takes: for
     *  another document that is on its way. Somebody has to leave it. */
    patientPlace(): Place;
    /** The posts that wait, in their order: nothing but this page has them.
     *  `undefined`: nobody can say what it would do to this document. It is more
     *  than one command, or stands behind a paste that is still being read or
     *  another document that is on its way. */
    readonly ahead: ReadonlyArray<Command | undefined>;
    /** Issue #1436 — how many of them are for that other document. */
    readonly forNext: number;
}

interface Row {
    readonly posts: Array<{ go: () => void; cmd: Command | undefined }>;
    open: boolean;
    /** The place of a document that is on its way. */
    readonly next?: true;
}

export function createPostOrder(longestWait = LONGEST_WAIT_MS): PostOrder {
    const rows: Row[] = [];
    let held = false;

    /** Everything up to the first place that is still awaited, its own posts
     *  included. */
    const go = (): void => {
        if (held) return;
        for (let row = rows[0]; row !== undefined; row = rows[0]) {
            for (const post of row.posts.splice(0)) post.go();
            if (row.open) return;
            rows.shift();
        }
    };
    const add = <T>(row: Row, post: Post<T>, cmd: Command | undefined): Promise<T> => {
        const inOrder = rows.includes(row);
        if (!held && (rows[0] === row || !inOrder)) return post();
        if (!inOrder) rows.push(row);
        return new Promise<T>((resolve, reject) => {
            row.posts.push({ go: () => void post().then(resolve, reject), cmd });
        });
    };

    const take = (row: Row): Place => {
        rows.push(row);
        return {
            run: (post, cmd) => add(row, post, cmd),
            leave() {
                if (!row.open) return;
                row.open = false;
                go();
            },
        };
    };

    return {
        get waiting() {
            return held || rows.length > 0;
        },
        get ahead() {
            const first = rows.findIndex((row) => row.open);
            return rows.flatMap(({ posts }, i) =>
                posts.map(({ cmd }) => (first < 0 || i <= first ? cmd : undefined)),
            );
        },
        get forNext() {
            const next = rows.findIndex((row) => row.next && row.open);
            return next < 0 ? 0 : rows.slice(next + 1).flatMap(({ posts }) => posts).length;
        },
        hold() {
            held = true;
        },
        release() {
            held = false;
            go();
        },
        run(post, cmd) {
            if (!held && rows.length === 0) return post();
            const row: Row = { posts: [], open: false };
            rows.push(row);
            return add(row, post, cmd);
        },
        place() {
            const row: Row = { posts: [], open: true };
            const place = take(row);
            let timer: ReturnType<typeof setTimeout> | undefined;
            const leave = (): void => {
                clearTimeout(timer);
                timer = undefined;
                place.leave();
            };
            timer = setTimeout(leave, longestWait);
            return {
                run: place.run,
                leave,
                coming() {
                    if (timer === undefined) return;
                    clearTimeout(timer);
                    timer = setTimeout(leave, LONGEST_READ_MS);
                },
                drop() {
                    const behind = rows.indexOf(row);
                    if (behind >= 0) {
                        /* A paste asked for since keeps its own place. */
                        for (const { open, posts } of rows.slice(behind + 1)) {
                            if (!open) posts.length = 0;
                        }
                    }
                    leave();
                },
            };
        },
        patientPlace: () => take({ posts: [], open: true, next: true }),
    };
}
