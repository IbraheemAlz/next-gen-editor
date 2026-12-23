/* Issue #426 - per-tab session identity for the event log.
 *
 * Before this module every tab opened the SAME `engine-log` database, so a
 * second tab's boot treated the first tab's live, unsaved log as "a previous
 * generation's" (archived it, then `INIT` cleared it under the first tab's
 * feet). Now every page generation claims a session at boot:
 *
 *   - a TAB TOKEN lives in `sessionStorage` (per tab, survives reloads, and
 *     is NOT shared with other tabs). A duplicated tab copies it, so a
 *     heartbeat `instance` tells "my own previous page" from "a live twin":
 *     a twin gets a fresh token;
 *   - Issue #645 - a WEB LOCK per token (`nge-tab-live.<token>`), held by
 *     the running page for its whole life: the browser releases it when
 *     the page dies (closed, crashed, discarded), and never because the
 *     page is hidden, throttled (a background tab's timers fire once a
 *     minute) or frozen (no timers at all). Peers test it with
 *     `navigator.locks.query()` - held or waited for = a page of that tab
 *     is running;
 *   - a HEARTBEAT per token in `localStorage` (`nge.tab-hb.<token>`: the
 *     page instance, the last beat, and `left` once `pagehide` ran). With
 *     Web Locks it only says "this page just left" (a reload, protected by
 *     a short grace) and covers a running page that holds no lock (one
 *     from a build before #645); without Web Locks it is the fallback
 *     liveness signal, with a stale bound above the throttled timer
 *     period. `isTabGone` is the single liveness rule;
 *   - the PRIMARY database (`engine-log`) belongs to ONE tab at a time
 *     (`nge.log-owner`); any other live tab opens its own database
 *     `engine-log-<token>`. A boot therefore only ever archives (and then
 *     clears) a log whose owning tab is gone - its own previous page, or a
 *     tab that has since closed. A closed secondary tab's database is swept
 *     by the next boot: unsaved content joins the archive ring, then the
 *     database is deleted.
 *
 * The claim runs under a Web Lock so two tabs booting together cannot both
 * take the primary. Everything here is best effort: with storage blocked
 * the page falls back to the primary database, i.e. the pre-#426 behaviour. */
import {
    PRIMARY_DB,
    SECONDARY_DB_PREFIX,
    archiveLog,
    deleteLogDb,
    inspectActiveLog,
    listSecondaryDbs,
} from './event-log';

const TAB_KEY = 'nge.tab';
const BEAT_PREFIX = 'nge.tab-hb.';
const OWNER_KEY = 'nge.log-owner';
const LOCK_NAME = 'nge-tab-claim';
/** Issue #645 - prefix of the per-tab liveness lock (`+ token`). */
export const TAB_LOCK_PREFIX = 'nge-tab-live.';

/** Heartbeat period of a live page. */
export const TAB_BEAT_MS = 2000;
/** A beat this fresh proves its page ran a moment ago (it missed fewer
 *  than three beats). With Web Locks it keeps a page that holds no lock
 *  (a build before #645) live; it never declares a lock holder gone. */
export const TAB_STALE_MS = 6000;
/** Issue #645 - without Web Locks the heartbeat is the only signal, and a
 *  hidden page's timers fire as rarely as once a minute (Chrome's intensive
 *  throttling): a beat is stale only past that period, with margin. A
 *  frozen page beats not at all - the reason Web Locks are the primary
 *  signal. */
export const TAB_FALLBACK_STALE_MS = 90_000;
/** A page that said `pagehide` may be mid-reload: its own successor is
 *  recognised by token, but OTHER tabs wait this long before treating the
 *  tab as closed and taking its log. */
export const TAB_LEAVE_GRACE_MS = 4000;

export interface TabSession {
    /** This tab's identity (stable across reloads of the tab). */
    token: string;
    /** The database this page generation logs into. */
    db: string;
    /** Archive entries created at boot from tabs that are gone. */
    sweptArchives: number;
    /** Stop this page's heartbeat and release its liveness lock - what
     *  the page's death does (tests; the page itself never calls it). */
    release(): void;
}

export interface Beat {
    at: number;
    instance: string;
    left?: boolean;
}

function newId(): string {
    return globalThis.crypto?.randomUUID?.() ?? `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
}

function readBeat(token: string): Beat | undefined {
    try {
        const raw = globalThis.localStorage?.getItem(BEAT_PREFIX + token);
        if (!raw) return undefined;
        const b = JSON.parse(raw) as Partial<Beat>;
        return typeof b.at === 'number' && typeof b.instance === 'string'
            ? { at: b.at, instance: b.instance, ...(b.left === true ? { left: true } : {}) }
            : undefined;
    } catch {
        return undefined;
    }
}

function writeBeat(token: string, beat: Beat): void {
    try {
        globalThis.localStorage?.setItem(BEAT_PREFIX + token, JSON.stringify(beat));
    } catch {
        /* storage blocked: peers see this tab as gone */
    }
}

/**
 * The one liveness rule. `locked` is what Web Locks say about the tab's
 * liveness lock: `true` = held or waited for by one of its pages, `false`
 * = nobody holds it, `undefined` = no Web Locks API (heartbeat only).
 *
 * - A held lock is a running page, however stale its beat (#645: a hidden,
 *   throttled or frozen page is alive).
 * - A `left` beat is a page that just went away - mid-reload for the
 *   `TAB_LEAVE_GRACE_MS` grace, gone after it.
 * - No lock: only a beat fresher than `TAB_STALE_MS` is a running page (one
 *   that holds no lock: a build before #645). Without Web Locks the beat
 *   decides alone, stale past `TAB_FALLBACK_STALE_MS`.
 */
export function isTabGone(
    beat: Beat | undefined,
    now: number,
    locked?: boolean,
): boolean {
    if (locked === true) return false;
    if (!beat) return true;
    const age = now - beat.at;
    if (beat.left) return age > TAB_LEAVE_GRACE_MS;
    return age > (locked === false ? TAB_STALE_MS : TAB_FALLBACK_STALE_MS);
}

function lockManager(): LockManager | undefined {
    const locks = (globalThis.navigator as Navigator | undefined)?.locks;
    return typeof locks?.request === 'function' && typeof locks.query === 'function'
        ? locks
        : undefined;
}

/** Issue #645 - the names of every lock some page of this origin holds or
 *  waits for; `undefined` when Web Locks are unavailable (or the query
 *  failed): the heartbeat then decides alone. */
async function liveLockNames(): Promise<Set<string> | undefined> {
    const locks = lockManager();
    if (!locks) return undefined;
    try {
        const snap = await locks.query();
        const names = new Set<string>();
        for (const l of [...(snap.held ?? []), ...(snap.pending ?? [])]) {
            if (l.name) names.add(l.name);
        }
        return names;
    } catch {
        return undefined;
    }
}

/** Issue #645 - the tab's liveness lock as `isTabGone` takes it. */
function lockedIn(names: Set<string> | undefined, token: string): boolean | undefined {
    return names === undefined ? undefined : names.has(TAB_LOCK_PREFIX + token);
}

/** Issue #645 - hold `token`'s liveness lock until `release` (or the
 *  page's death). Not awaited: a reload's successor page queues behind its
 *  predecessor's lock, and a queued request already counts as live. */
function holdTabLock(token: string): () => void {
    const locks = lockManager();
    if (!locks) return () => undefined;
    let release: () => void = () => undefined;
    const held = new Promise<void>((resolve) => (release = resolve));
    void locks
        .request(TAB_LOCK_PREFIX + token, { mode: 'exclusive' }, () => held)
        .catch((e: unknown) => console.warn('[event-log] tab liveness lock not held', e));
    return release;
}

function readStored(): { token: string; db: string | undefined } | undefined {
    try {
        const raw = globalThis.sessionStorage?.getItem(TAB_KEY);
        if (!raw) return undefined;
        const t = JSON.parse(raw) as { token?: unknown; db?: unknown };
        if (typeof t.token !== 'string') return undefined;
        return { token: t.token, db: typeof t.db === 'string' ? t.db : undefined };
    } catch {
        return undefined;
    }
}

function secondaryName(token: string): string {
    return SECONDARY_DB_PREFIX + token;
}

function tokenOf(dbName: string): string {
    return dbName.slice(SECONDARY_DB_PREFIX.length);
}

function withLock<T>(fn: () => Promise<T>): Promise<T> {
    const locks = lockManager();
    return locks ? (locks.request(LOCK_NAME, fn) as Promise<T>) : fn();
}

/** Claim this page generation's session: pick the database to log into,
 *  take the tab's liveness lock, start the heartbeat and sweep the tabs
 *  that are gone. */
export async function claimTabSession(): Promise<TabSession> {
    const instance = newId();
    return withLock(async () => {
        const now = Date.now();
        /* One snapshot of who is running, taken under the claim lock: a tab
           that claimed before us already holds (or waits for) its lock. */
        const live = await liveLockNames();
        const stored = readStored();
        let token = stored?.token;
        /* A live page already runs under this token: a duplicated tab
           (sessionStorage is copied). It must not share the log. */
        if (token !== undefined) {
            const beat = readBeat(token);
            /* A `left` beat is this tab's own previous page (a reload) - the
               grace only protects it from OTHER tabs. Issue #645: a twin
               whose beat went stale (hidden, frozen) is still running when
               it holds the token's lock. */
            const twin =
                beat !== undefined
                    ? beat.instance !== instance &&
                      !beat.left &&
                      !isTabGone(beat, now, lockedIn(live, token))
                    : lockedIn(live, token) === true;
            if (twin) token = undefined;
        }
        const fresh = token === undefined || token !== stored?.token;
        token ??= newId();
        const owner = globalThis.localStorage?.getItem(OWNER_KEY) ?? undefined;
        const ownerLive =
            owner !== undefined &&
            owner !== token &&
            !isTabGone(readBeat(owner), now, lockedIn(live, owner));
        let db: string;
        if (!fresh && stored?.db === PRIMARY_DB) {
            /* Mine before the reload - unless a live tab has since taken it. */
            db = ownerLive ? secondaryName(token) : PRIMARY_DB;
        } else if (!fresh && stored?.db !== undefined) {
            db = stored.db;
        } else {
            db = ownerLive ? secondaryName(token) : PRIMARY_DB;
        }
        if (db === PRIMARY_DB) {
            try {
                globalThis.localStorage?.setItem(OWNER_KEY, token);
            } catch {
                /* storage blocked */
            }
        }
        try {
            globalThis.sessionStorage?.setItem(TAB_KEY, JSON.stringify({ token, db }));
        } catch {
            /* storage blocked: the next reload claims afresh */
        }
        writeBeat(token, { at: now, instance });
        /* Issue #645 - held for the page's life, before the claim lock is
           released: the next tab to claim sees this one running. */
        const releaseLock = holdTabLock(token);
        const stopBeat = startHeartbeat(token, instance);
        const sweptArchives = await sweepGoneTabs(token, live).catch((e: unknown) => {
            console.warn('[event-log] sweeping closed tabs failed', e);
            return 0;
        });
        return {
            token,
            db,
            sweptArchives,
            release: () => {
                stopBeat();
                releaseLock();
            },
        };
    });
}

/** Beat every `TAB_BEAT_MS` until `pagehide` (or the returned stop). */
function startHeartbeat(token: string, instance: string): () => void {
    const g = globalThis;
    const beat = (left = false): void =>
        writeBeat(token, { at: Date.now(), instance, ...(left ? { left: true } : {}) });
    let timer: ReturnType<typeof setInterval> | undefined = setInterval(() => beat(), TAB_BEAT_MS);
    const stop = (): void => {
        if (timer !== undefined) clearInterval(timer);
        timer = undefined;
        g.removeEventListener?.('pagehide', onHide);
        g.removeEventListener?.('pageshow', onShow);
    };
    const onHide = (): void => {
        if (timer !== undefined) clearInterval(timer);
        timer = undefined;
        beat(true);
    };
    /* Back from the bfcache: the page is running again. */
    const onShow = (e: Event): void => {
        if ((e as PageTransitionEvent).persisted && timer === undefined) {
            beat();
            timer = setInterval(() => beat(), TAB_BEAT_MS);
        }
    };
    g.addEventListener?.('pagehide', onHide);
    g.addEventListener?.('pageshow', onShow);
    return stop;
}

/** Archive (when unsaved) and delete the databases of tabs that are gone.
 *  Returns how many archive entries were created. */
async function sweepGoneTabs(selfToken: string, live: Set<string> | undefined): Promise<number> {
    const now = Date.now();
    let archived = 0;
    for (const name of await listSecondaryDbs()) {
        const token = tokenOf(name);
        if (token === selfToken || !isTabGone(readBeat(token), now, lockedIn(live, token))) {
            continue;
        }
        try {
            const status = await inspectActiveLog(name);
            if (status.clean === false && status.hasContent) {
                await archiveLog(name);
                archived += 1;
            }
            await deleteLogDb(name);
            globalThis.localStorage?.removeItem(BEAT_PREFIX + token);
        } catch (e: unknown) {
            console.warn(`[event-log] could not sweep ${name}`, e);
        }
    }
    return archived;
}
