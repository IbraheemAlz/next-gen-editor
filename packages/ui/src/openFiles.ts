/**
 * Issue #1058 - is the document's file open in another tab of the editor, too?
 *
 * Every tab has a document of its own and shows nothing of what is changed in
 * another one. Whoever opens a file a second time should hear so right then,
 * not from the question the first save would ask (`saveFlow.ts`).
 *
 * The tabs ask one another over a `BroadcastChannel`. A tab that takes a file
 * says so and sends the browser's own handle, the only thing that knows whether
 * two of them are one file (a name may be there twice); a tab that has the same
 * one answers. Both tabs say it, and both stop when one lets go of the file.
 */
import { createRoot, createSignal, type Accessor } from 'solid-js';
import type { EngineHandle } from '@nge/core';

/** What the tabs need of the browser's `FileSystemFileHandle`. */
export interface SharedFile {
    readonly name: string;
    isSameEntry?(other: SharedFile): Promise<boolean>;
}

export interface OpenFiles {
    /** The document in this window is in `file` from now on (none: in no
     *  file). */
    hold(file: SharedFile | undefined): void;
    /** The name of that file while another tab has it open. */
    readonly elsewhere: Accessor<string | undefined>;
}

interface Message {
    /** The tab that speaks. */
    readonly from: string;
    /** The file it has; none: it has let go. */
    readonly file?: SharedFile | undefined;
    /** It has just taken it and does not know yet who else has it. */
    readonly asks?: boolean;
}

/** What is used of a `BroadcastChannel`. */
export interface TabChannel {
    postMessage(message: unknown): void;
    onmessage: ((message: { data: unknown }) => void) | null;
}

export function createOpenFiles(connect: () => TabChannel | undefined): OpenFiles {
    const me = crypto.randomUUID();
    let mine: SharedFile | undefined;
    const others = new Set<string>();
    const [elsewhere, setElsewhere] = createSignal<string | undefined>();
    const show = () => setElsewhere(others.size > 0 ? mine?.name : undefined);

    let channel: TabChannel | undefined;
    const say = (message: Omit<Message, 'from'>) => {
        try {
            channel?.postMessage({ from: me, ...message });
        } catch {
            /* A handle that is not the browser's own cannot be sent. */
        }
    };

    const isMine = async (file: SharedFile | undefined): Promise<boolean> => {
        if (file === undefined) return false;
        try {
            return (await mine?.isSameEntry?.(file)) === true;
        } catch {
            return false;
        }
    };
    const hear = async ({ from, file, asks }: Message): Promise<void> => {
        const held = mine;
        const same = await isMine(file);
        /* This window has another file by now, and has asked about that one. */
        if (mine !== held) return;
        if (same) others.add(from);
        else others.delete(from);
        show();
        if (same && asks) say({ file: mine });
    };
    /* In the order they were said: comparing two files takes a moment, and
     * "I have it" must not come after "I let go". */
    let heard: Promise<void> = Promise.resolve();
    const listen = () => {
        const connected = connect();
        if (connected === undefined) return undefined;
        connected.onmessage = ({ data }) => {
            heard = heard.then(() => hear(data as Message));
        };
        /* Best effort: a tab that crashes says nothing. */
        globalThis.addEventListener?.('pagehide', () => say({}));
        return connected;
    };

    return {
        elsewhere,
        hold(file) {
            if (file === mine) return;
            mine = file;
            others.clear();
            show();
            if (file !== undefined) channel ??= listen();
            say({ file, asks: file !== undefined });
        },
    };
}

const all = new WeakMap<EngineHandle, OpenFiles>();

export function openFilesFor(engine: EngineHandle): OpenFiles {
    const existing = all.get(engine);
    if (existing) return existing;
    const files = createRoot(() =>
        createOpenFiles(() =>
            typeof BroadcastChannel === 'undefined'
                ? undefined
                : (new BroadcastChannel('nge-open-files') as TabChannel),
        ),
    );
    all.set(engine, files);
    return files;
}
