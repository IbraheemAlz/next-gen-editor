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
 *     tab that has since closed;
 *   - issue #443 - the logs of closed tabs are looked for by every start and,
 *     once a minute, by the tab somebody is looking at (`keepSweeping`): what
 *     was not saved is offered there. The archive ring offers the latest few;
 *     older ones wait in databases of their own until it has room again.
 *
 * The claim runs under a Web Lock so two tabs booting together cannot both
 * take the primary. Everything here is best effort: with storage blocked
 * the page falls back to the primary database, i.e. the pre-#426 behaviour. */
import {
    ARCHIVE_RING_SIZE,
    PRIMARY_DB,
    SECONDARY_DB_PREFIX,
    archiveLog,
    deleteLogDb,
    inspectActiveLog,
    isLogReadable,
    listArchive,
    listSecondaryDbs,
    noteGaveWay,
    restoreArchive,
    type ArchiveInfo,
} from './event-log';
import { dropPageNote } from './page-note';
import { ANSWER_MS, SESSION_MS, within } from './time-limit';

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
/** Issue #443 - how often the tab somebody looks at looks for closed ones. */
export const TAB_SWEEP_MS = 60_000;
/** ... and how soon after it came up or into view: a tab closed just before
 *  that is past its grace by then. */
export const TAB_FIRST_SWEEP_MS = TAB_LEAVE_GRACE_MS + 1000;
/** Issue #443 - databases beside the primary, those of running tabs among them:
 *  beyond that the longest closed session goes, and the banner says so. */
export const TAB_DBS_MAX = 8;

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
    /** Issue #443 - the page holds its liveness lock, so nobody holding it means
     *  that the page is dead, however fresh the beat. */
    lock?: boolean;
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
            ? {
                  at: b.at,
                  instance: b.instance,
                  ...(b.left === true ? { left: true } : {}),
                  ...(b.lock === true ? { lock: true } : {}),
              }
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
 * - No lock: gone, if its beat says that it held one. A tab that crashed and
 *   was reloaded at once took its own dead page for a running one, and nobody
 *   offered what was typed in it (#443). Else only a beat fresher than
 *   `TAB_STALE_MS` is a running page (one that holds no lock: a build before
 *   #645). Without Web Locks the beat decides alone, stale past
 *   `TAB_FALLBACK_STALE_MS`.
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
    if (locked === false && beat.lock) return true;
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
        const snap = await within(ANSWER_MS, 'the locks of the tabs', locks.query());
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

interface TabLock {
    /** The lock is this page's, or will be once the page before it is gone. */
    held: boolean;
    release(): void;
}

/** Issue #645 - hold `token`'s liveness lock until `release` (or the
 *  page's death). Not awaited: a reload's successor page queues behind its
 *  predecessor's lock, and a queued request already counts as live. */
function holdTabLock(token: string): TabLock {
    const lock: TabLock = { held: false, release: () => undefined };
    const locks = lockManager();
    if (!locks) return lock;
    const until = new Promise<void>((resolve) => (lock.release = resolve));
    lock.held = true;
    void locks
        .request(TAB_LOCK_PREFIX + token, { mode: 'exclusive' }, () => until)
        .catch((e: unknown) => {
            lock.held = false;
            console.warn('[event-log] tab liveness lock not held', e);
        });
    return lock;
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

async function withLock<T>(fn: () => Promise<T>): Promise<T> {
    const locks = lockManager();
    if (!locks) return fn();
    /* Issue #1128 - a tab that keeps it for that long is stuck, or it copies a
       large session, which asks whether the tab is back before it deletes. */
    const patience = new AbortController();
    const limit = setTimeout(() => patience.abort(), 2 * ANSWER_MS + 1000);
    let granted = false;
    try {
        return (await locks.request(LOCK_NAME, { signal: patience.signal }, () => {
            granted = true;
            clearTimeout(limit);
            return fn();
        })) as T;
    } catch (e: unknown) {
        if (granted || !patience.signal.aborted) throw e;
        console.warn('[event-log] another tab does not give the lock back; going on without it');
        return fn();
    } finally {
        clearTimeout(limit);
    }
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
        /* Issue #645 - held for the page's life, before the claim lock is
           released: the next tab to claim sees this one running. */
        const lock = holdTabLock(token);
        const stopBeat = startHeartbeat(token, instance, lock);
        const sweep = sweepGoneTabs({ token, db }, live, ANSWER_MS);
        const sweptArchives = await sweep.catch((e: unknown) => {
            console.warn('[event-log] sweeping closed tabs failed', e);
            return 0;
        });
        return {
            token,
            db,
            sweptArchives,
            release: () => {
                stopBeat();
                lock.release();
            },
        };
    });
}

/** Beat now and every `TAB_BEAT_MS` until `pagehide` (or the returned stop). */
function startHeartbeat(token: string, instance: string, lock: TabLock): () => void {
    const g = globalThis;
    const beat = (left = false): void =>
        writeBeat(token, {
            at: Date.now(),
            instance,
            ...(left ? { left: true } : {}),
            ...(lock.held ? { lock: true } : {}),
        });
    beat();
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

/** A closed tab's log with changes in it that were never saved. */
export interface ClosedLog {
    name: string;
    /** When its page was last there. */
    closedAt: number;
}

/** Issue #443 - the closed logs that become an offer now, the latest one last:
 *  those among the `size` latest of them and of what is `offered` (when it was
 *  closed) already. The others wait. */
export function planSweep(
    closed: readonly ClosedLog[],
    offered: readonly number[],
    size = ARCHIVE_RING_SIZE,
): ClosedLog[] {
    return [
        ...offered.map((at) => ({ at, log: undefined })),
        ...closed.map((log) => ({ at: log.closedAt, log })),
    ]
        .sort((a, b) => b.at - a.at)
        .slice(0, size)
        .flatMap(({ log }) => log ?? [])
        .reverse();
}

/** The offers that hold a place in the ring, the latest closed first. A document
 *  that was saved as a download gives its own up (#1022). */
async function offers(): Promise<ArchiveInfo[]> {
    return (await listArchive()).filter((a) => !a.replaced);
}

const isStillGone = async (token: string): Promise<boolean> =>
    isTabGone(readBeat(token), Date.now(), lockedIn(await liveLockNames(), token));

/** The databases of tabs that are gone, the longest closed first. */
async function goneTabs(self: string, live: Set<string> | undefined): Promise<ClosedLog[]> {
    const now = Date.now();
    return (await listSecondaryDbs())
        .map((name) => ({ name, token: tokenOf(name), beat: readBeat(tokenOf(name)) }))
        .filter(({ token, beat }) => token !== self && isTabGone(beat, now, lockedIn(live, token)))
        .map(({ name, beat }) => ({ name, closedAt: beat?.at ?? 0 }))
        .sort((a, b) => a.closedAt - b.closedAt);
}

/** The latest `n` offers stay in the ring. Each other one moves into a database of
 *  its own, with the beat of a tab whose page is dead. */
async function keepOffers(n: number): Promise<void> {
    for (const { id, closedAt } of (await offers()).slice(n)) {
        const token = newId();
        writeBeat(token, { at: closedAt, instance: token, lock: true });
        await restoreArchive(id, secondaryName(token));
    }
}

/** Issue #443 - a session is about to join the ring: nobody has to go for it. */
export async function makeRoom(): Promise<void> {
    await withLock(() =>
        within(SESSION_MS, 'the oldest offer', keepOffers(ARCHIVE_RING_SIZE - 1)),
    );
}

/** Issue #443 - how many sessions of closed tabs wait for a place among the
 *  offers. The last look deleted every other database of a closed tab. */
export async function waitingSessions(self: Pick<TabSession, 'token'>): Promise<number> {
    return (await goneTabs(self.token, await liveLockNames())).length;
}

/** Offer what closed tabs left unsaved ({@link planSweep}) and delete the
 *  databases nobody needs. Under the claim lock: no tab may be coming up on one
 *  of them. Returns how many offers there are more. Issue #1128 - it stops after
 *  `ms`: a page that starts waits for it. The next look does the rest. */
async function sweepGoneTabs(
    self: Pick<TabSession, 'token' | 'db'>,
    live: Set<string> | undefined,
    ms: number,
): Promise<number> {
    const turn = { over: false };
    const sweep = sweepWhile(turn, self, live);
    try {
        const found = (await within(ms, 'the logs of closed tabs', sweep)) + foundLate;
        foundLate = 0;
        return found;
    } catch (e: unknown) {
        turn.over = true;
        void sweep.then(
            (found) => (foundLate += found),
            () => undefined,
        );
        throw e;
    }
}

/** What a sweep has set aside after its time: the next one tells of it. */
let foundLate = 0;

async function sweepWhile(
    turn: { readonly over: boolean },
    self: Pick<TabSession, 'token' | 'db'>,
    live: Set<string> | undefined,
): Promise<number> {
    const gone = await goneTabs(self.token, live);
    /* The primary is offered by the next tab that takes it. Until then there may
       be only tabs with databases of their own to see that its owner is gone. */
    const owner = globalThis.localStorage?.getItem(OWNER_KEY) ?? undefined;
    if (self.db !== PRIMARY_DB && owner !== undefined && owner !== self.token) {
        const beat = readBeat(owner);
        if (isTabGone(beat, Date.now(), lockedIn(live, owner))) {
            gone.push({ name: PRIMARY_DB, closedAt: beat?.at ?? 0 });
        }
    }
    const drop = async (name: string): Promise<void> => {
        if (name === PRIMARY_DB) return;
        /* The lock may be gone by now, and its tab back. */
        if (!(await isStillGone(tokenOf(name)))) return;
        await deleteLogDb(name);
        globalThis.localStorage?.removeItem(BEAT_PREFIX + tokenOf(name));
        dropPageNote(name);
    };
    const setAside = ({ name, closedAt }: ClosedLog): Promise<string> =>
        archiveLog(name, { closedAt, empty: name === PRIMARY_DB, spare: true });
    const closed: ClosedLog[] = [];
    for (const log of gone) {
        if (turn.over) return 0;
        try {
            const status = await inspectActiveLog(log.name);
            const unsaved = status.clean === false && status.hasContent;
            if (unsaved && (await isLogReadable(log.name))) {
                closed.push(log);
                continue;
            }
            /* Issue #446 - one that only its own tab can read, should the browser
               open it again, takes a place that is free: nobody goes, or waits,
               for it. */
            if (unsaved) await setAside(log);
            await drop(log.name);
        } catch (e: unknown) {
            console.warn(`[event-log] could not look into ${log.name}`, e);
        }
    }
    if (closed.length === 0) return 0;

    /* Issue #1404 - the ring holds one more for a moment: a copy that fails costs no
       offer its place, and the next closed tab gets the one it was planned for. */
    let archived = 0;
    while (!turn.over) {
        const offered = (await offers()).map((a) => a.closedAt);
        const [log] = planSweep(closed, offered);
        if (!log) break;
        closed.splice(closed.indexOf(log), 1);
        try {
            await setAside(log);
            archived += 1;
            await drop(log.name);
            await keepOffers(ARCHIVE_RING_SIZE);
        } catch (e: unknown) {
            console.warn(`[event-log] could not sweep ${log.name}`, e);
        }
    }
    if (turn.over) return archived;
    const over = Math.max(0, (await listSecondaryDbs()).length - TAB_DBS_MAX);
    for (const { name } of (await goneTabs(self.token, live)).slice(0, over)) {
        console.warn(`[event-log] too many closed tabs: ${name} is given up`);
        await noteGaveWay();
        await drop(name);
    }
    return archived;
}

export interface Sweeper {
    /** Look now: an offer was decided on, so there is room for another. */
    look(): Promise<void>;
    stop(): void;
}

/**
 * Issue #443 - look for closed tabs while this one runs, and call `onOffer` when
 * their unsaved sessions joined the archive. Only the tab somebody looks at does
 * it, soon after it came into view: a tab closed by mistake is offered where the
 * user is then, a few seconds later.
 */
export function keepSweeping(
    session: Pick<TabSession, 'token' | 'db'>,
    onOffer: () => void | Promise<void>,
): Sweeper {
    const page = globalThis.document as Document | undefined;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const look = async (): Promise<void> => {
        try {
            const found = await withLock(async () =>
                sweepGoneTabs(session, await liveLockNames(), SESSION_MS),
            );
            if (found > 0) await onOffer();
        } catch (e: unknown) {
            console.warn('[event-log] looking for closed tabs failed', e);
        }
    };
    const stop = (): void => {
        if (timer !== undefined) clearTimeout(timer);
        timer = undefined;
    };
    const lookIn = (ms: number): void => {
        stop();
        timer = setTimeout(() => {
            lookIn(TAB_SWEEP_MS);
            void look();
        }, ms);
    };
    const onVisibility = (): void => {
        if (page?.visibilityState === 'hidden') stop();
        else lookIn(TAB_FIRST_SWEEP_MS);
    };
    page?.addEventListener('visibilitychange', onVisibility);
    onVisibility();
    return {
        look,
        stop: () => {
            page?.removeEventListener('visibilitychange', onVisibility);
            stop();
        },
    };
}
