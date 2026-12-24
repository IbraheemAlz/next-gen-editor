/* Issues #445 / #446 - the password of a document, on its way through the page.
 *
 * A password never reaches the browser's storage: the log says that a command
 * brought one (`journal-safe.ts`), not which. A replay needs it, though: an
 * open cannot be repeated without it, and the document that comes back is to
 * be saved with it. So the page keeps the passwords it has sent, in its memory
 * and nowhere else, each under a random id; the log's rows name the id. An id
 * says which document a password belongs to, so a recovery that ends in another
 * document (an older session, an open whose row was not written yet) never
 * saves that one with the wrong password.
 *
 * After a reload the page knows none: the document comes back from its snapshot
 * with its password `Forgotten`, and the first save asks for it.
 *
 * A pure module (no wasm, no DOM), covered by vitest. */
import type { FilePasswordState } from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import type { LoggedCommand, RecoveryCandidate, RowKeeping } from './event-log';
import type { Command } from './types';

/** The password `cmd` gives the document. An empty one is none. */
export function passwordOf(cmd: Command): string | undefined {
    if (cmd.type !== 'OPEN_DOCUMENT' && cmd.type !== 'SET_DOCUMENT_PASSWORD') return undefined;
    return cmd.password === '' ? undefined : cmd.password;
}

/** Issue #446 - how the log keeps a row about a document whose password is
 *  `state`: the worker's rows, and those the page writes when no worker is left. */
export function sealedFor(state: FilePasswordState | undefined): Pick<RowKeeping, 'sealed'> {
    return (state ?? 'None') === 'None' ? {} : { sealed: true };
}

/** The passwords this page has sent (`EngineClient`). */
export class KnownPasswords {
    private readonly byId = new Map<string, string>();

    /** `cmd` goes to the engine: the id of the password it brings. */
    sent(cmd: Command): string | undefined {
        const password = passwordOf(cmd);
        if (password === undefined) return undefined;
        const id = crypto.randomUUID();
        this.byId.set(id, password);
        return id;
    }

    /** The command was refused: its password is nobody's. */
    refused(id: string): void {
        this.byId.delete(id);
    }

    /** For the worker that replays the log. */
    all(): ReadonlyMap<string, string> {
        return this.byId;
    }
}

/** The id of the password the document has after a command that `brought` one
 *  (`undefined`: it brought none, or was refused). */
export function passwordIdNow(
    before: string | undefined,
    state: FilePasswordState,
    brought: string | undefined,
): string | undefined {
    if (state === 'None') return undefined;
    return state === 'Set' && brought !== undefined ? brought : before;
}

/** What a recovery replays. */
export interface ReplayedLog {
    candidates: RecoveryCandidate[];
    commands: LoggedCommand[];
}

/**
 * The log with its passwords, as far as the page still knows them.
 *
 * An open whose password nobody knows any more cannot be repeated, and what
 * was typed after it belongs into a document that would not be there: a base in
 * front of such an open comes back without its tail.
 */
export function withPasswords(
    log: ReplayedLog,
    known: ReadonlyMap<string, string> | undefined,
): ReplayedLog {
    let closed = 0;
    const commands = log.commands.map((row): LoggedCommand => {
        if (row.passwordId === undefined) return row;
        const password = known?.get(row.passwordId);
        if (row.cmd.type === 'OPEN_DOCUMENT') {
            if (password !== undefined) return { ...row, cmd: { ...row.cmd, password } };
            closed = row.seq;
        } else if (row.cmd.type === 'SET_DOCUMENT_PASSWORD' && password !== undefined) {
            return { ...row, cmd: { type: row.cmd.type, password } };
        }
        return row;
    });
    if (closed === 0) return { candidates: log.candidates, commands };
    return {
        candidates: log.candidates.map((c) => (c.seq < closed ? { ...c, tailComplete: false } : c)),
        commands,
    };
}

/** The id of the password that the document recovered from `base` had. */
export function recoveredPasswordId(
    base: RecoveryCandidate,
    commands: readonly LoggedCommand[],
): string | undefined {
    if (base.tailComplete === false) return base.passwordId;
    return (
        commands.findLast((row) => row.seq > base.seq && row.passwordId !== undefined)?.passwordId ??
        base.passwordId
    );
}
