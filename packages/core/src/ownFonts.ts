/**
 * Issue #1307 — the font files the user has added: the list, the way in and the
 * way out. The engine reads a file before anything is kept, so what is damaged
 * or no font at all is refused in words. They serve the text that names them
 * alone (their ids begin with `own:`).
 *
 * `createFontRegistry` loads them: with the first fonts (so a page never
 * changes its lines when they come), the largest ones when a text names them.
 */
import { createSignal, type Accessor } from 'solid-js';
import { familyId } from './fontChoices';
import { fontsIn } from './fontCollection';
import { namedFaces } from './namedFaces';
import {
    dropOwnFaces,
    keepOwnFace,
    listOwnFaces,
    readOwnFile,
    type OwnFace,
} from './ownFontStore';
import type { Command, Event } from './types';

/** The largest file; a font of all Chinese characters has 20 MB. */
export const MAX_OWN_FONT_BYTES = 64 * 1024 * 1024;
/** What is loaded before a document names it. */
export const OWN_AT_START_BYTES = 16 * 1024 * 1024;
/** The start does not wait longer for a browser that does not answer. */
const LIST_PATIENCE_MS = 1_000;

export type FontProblem =
    /** Over {@link MAX_OWN_FONT_BYTES}. */
    | 'too-large'
    /** Not a font, or a damaged one. */
    | 'unreadable'
    /** Usable now, gone when the page is closed: the browser keeps nothing. */
    | 'not-kept';

/** What became of one file, or of one font in a file of several. */
export interface AddedFont {
    file: string;
    family?: string;
    problem?: FontProblem;
}

export interface OwnFonts {
    /** Reactive: by family, the regular face first. */
    faces: Accessor<OwnFace[]>;
    /** The face ids the start loads. Never rejects. */
    atStart: () => Promise<string[]>;
    /** The face ids of this family. */
    of: (family: string) => string[];
    file: (id: string) => Promise<Uint8Array>;
    add: (files: readonly File[]) => Promise<AddedFont[]>;
    remove: (family: string) => Promise<void>;
}

const inOrder = (faces: readonly OwnFace[]): OwnFace[] => {
    const style = (f: OwnFace): number => Number(f.bold) + 2 * Number(f.italic);
    return [...faces].sort((a, b) => a.family.localeCompare(b.family) || style(a) - style(b));
};

/** `changed`: these faces are in the engine now, those are not any more. */
export function createOwnFonts(
    dispatch: (cmd: Command, transfer?: Transferable[]) => Promise<Event>,
    changed: (here: readonly string[], gone: readonly string[]) => Promise<void>,
): OwnFonts {
    const [faces, setFaces] = createSignal<OwnFace[]>([]);
    /* Faces the browser would not keep: their files are here. */
    const unkept = new Map<string, Uint8Array>();
    const storage = typeof indexedDB !== 'undefined';
    const others = storage ? new BroadcastChannel('nge-own-fonts') : undefined;

    const read = async (): Promise<void> => {
        if (!storage) return;
        const kept = await listOwnFaces();
        const here = faces().filter((f) => unkept.has(f.id));
        const next = inOrder([...kept, ...here]);
        const gone = faces().filter((f) => !next.some((n) => n.id === f.id));
        setFaces(next);
        await takeAway(gone.map((f) => f.id));
    };
    /* Read before the start asks, or the list would open without them. */
    const listed = read().catch((e: unknown) =>
        console.warn('[@nge/core] the list of added fonts:', e),
    );
    others?.addEventListener('message', () => {
        void read()
            .then(() => changed([], []))
            .catch(() => undefined);
    });

    const send = (id: string, bytes: Uint8Array): Promise<Event> =>
        dispatch({ type: 'LOAD_FONT', id, bytes }, [bytes.buffer as ArrayBuffer]);
    const takeAway = async (ids: readonly string[]): Promise<void> => {
        if (ids.length === 0) return;
        await Promise.all(ids.map((id) => send(id, new Uint8Array())));
        await changed([], ids);
    };

    const addOne = async (file: string, bytes: Uint8Array): Promise<AddedFont> => {
        const id = `own:${crypto.randomUUID()}`;
        const evt = await send(id, bytes.slice());
        if (evt.type !== 'FONT_LOADED') return { file, problem: 'unreadable' };
        if (!evt.face) {
            await send(id, new Uint8Array());
            return { file, problem: 'unreadable' };
        }
        const face: OwnFace = { id, ...evt.face, size: bytes.length };
        const same = (f: OwnFace): boolean =>
            familyId(f.family) === familyId(face.family) &&
            f.bold === face.bold &&
            f.italic === face.italic;
        const instead = faces()
            .filter(same)
            .map((f) => f.id);
        const added: AddedFont = { file, family: face.family };
        try {
            await keepOwnFace(face, bytes, instead);
        } catch {
            unkept.set(id, bytes);
            added.problem = 'not-kept';
        }
        setFaces((all) => inOrder([...all.filter((f) => !same(f)), face]));
        await Promise.all(instead.map((old) => send(old, new Uint8Array())));
        await changed([id], instead);
        return added;
    };
    /* One after the other: two files of one face are one face. */
    const addFile = async (file: File): Promise<AddedFont[]> => {
        if (file.size > MAX_OWN_FONT_BYTES) return [{ file: file.name, problem: 'too-large' }];
        const added: AddedFont[] = [];
        for (const font of fontsIn(new Uint8Array(await file.arrayBuffer()), MAX_OWN_FONT_BYTES)) {
            added.push(await addOne(file.name, font));
        }
        /* What is damaged in a file of several is not the file. */
        const usable = added.filter(({ family }) => family !== undefined);
        return usable.length > 0 ? usable : added.slice(0, 1);
    };

    return {
        faces,
        atStart: async () => {
            let patience: ReturnType<typeof setTimeout> | undefined;
            const enough = new Promise((r) => (patience = setTimeout(r, LIST_PATIENCE_MS)));
            await Promise.race([listed, enough]);
            clearTimeout(patience);
            let room = OWN_AT_START_BYTES;
            const ids: string[] = [];
            for (const { id, size } of faces()) {
                if (size > room) continue;
                room -= size;
                ids.push(id);
            }
            return ids;
        },
        of: (family) =>
            namedFaces([family], faces().map((f) => ({ id: f.id, label: f.family }))),
        file: async (id) => {
            const bytes = unkept.get(id)?.slice() ?? (await readOwnFile(id));
            if (!bytes) throw new Error('the browser no longer has the file');
            return bytes;
        },
        add: async (files) => {
            const added: AddedFont[] = [];
            for (const file of files) {
                added.push(
                    ...(await addFile(file).catch((): AddedFont[] => [
                        { file: file.name, problem: 'unreadable' },
                    ])),
                );
            }
            others?.postMessage('changed');
            return added;
        },
        remove: async (family) => {
            const ids = faces()
                .filter((f) => f.family === family)
                .map((f) => f.id);
            for (const id of ids) unkept.delete(id);
            await dropOwnFaces(ids).catch(() => undefined);
            setFaces((all) => all.filter((f) => !ids.includes(f.id)));
            await takeAway(ids);
            others?.postMessage('changed');
        },
    };
}
