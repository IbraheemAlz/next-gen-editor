/**
 * documentName — what the document in the window is called (issue #1186), one
 * per engine: by its file, or by the user, whose name the next Save uses. The
 * File menu says when a file has it; the line above the ribbon shows it and
 * lets it be changed; a host may put it into its tab (`tabTitle`).
 */
import { batch, createEffect, createRoot, createSignal, on, type Accessor } from 'solid-js';
import { unsavedChangesOf, wordFormatOf, type EngineHandle } from '@nge/core';

export interface DocumentNameState {
    /** What it is called, with the extension; none: a new document. */
    readonly name: Accessor<string | undefined>;
    /** The user has given it a name that its file does not have. */
    readonly renamed: Accessor<boolean>;
    /** Something of it is in no file: its text, or its name. */
    readonly unsaved: Accessor<boolean>;
    /** It is in this file from now on; none: another document is in the
     *  window. A name given while the file was being written stays. `another`:
     *  what it is called when it comes back in another page, which does not
     *  know that this file holds more than the document (issue #1209). */
    settle(file: string | undefined, another?: string): void;
    /** The user has chosen this file for it; it is not written yet. */
    choose(file: string): void;
    /** The user's name for it, without an extension. */
    rename(stem: string): void;
    /** What is being typed into the name's box counts now: a save begins. */
    commit(): void;
    /** The box, while it is open. */
    onCommit(finish: (() => void) | undefined): void;
}

const states = new WeakMap<object, DocumentNameState>();

export function documentNameFor(engine: EngineHandle): DocumentNameState {
    const existing = states.get(engine);
    if (existing) return existing;
    const state = createRoot((): DocumentNameState => {
        const changes = unsavedChangesOf(engine);
        const [name, setName] = createSignal<string>();
        const [file, setFile] = createSignal<string>();
        const [another, setAnother] = createSignal<string>();
        /* Issue #1258 - whoever brings the document back finds it there. */
        const kept = () => another() ?? name();
        createEffect(on(kept, (next) => engine.nameDocument?.(next), { defer: true }));
        const renamed = () => name() !== file();
        let chosen: string | undefined;
        let finish: (() => void) | undefined;
        return {
            name,
            renamed,
            unsaved: () => renamed() || changes.unsaved(),
            settle(next, asAnother) {
                batch(() => {
                    if (next === undefined || !renamed() || chosen === next) setName(next);
                    setFile(next);
                    setAnother(asAnother);
                });
                chosen = undefined;
                changes.recheck();
            },
            choose: (next) => (chosen = next),
            rename(stem) {
                const next = fileNameOf(stem, name());
                if (next === undefined) return;
                chosen = undefined;
                batch(() => {
                    setName(next);
                    setAnother(undefined);
                });
            },
            commit: () => finish?.(),
            onCommit: (next) => (finish = next),
        };
    });
    states.set(engine, state);
    return state;
}

/** `Report` of `Report.docx`. */
export const stemOf = (name: string): string => name.replace(/\.[^.]+$/, '');

/** What no system lets a file name contain, and the letters nobody sees. */
const FORBIDDEN = /[\\/:*?"<>|\p{Cc}\u202A-\u202E\u2066-\u2069]/gu;

/** A name as it may be typed. */
export const allowedInName = (typed: string): string => typed.replace(FORBIDDEN, '');

/** What a document called `name` is saved as: a new one is a `.docx`. */
export const extensionOf = (name: string | undefined): string =>
    `.${wordFormatOf(name) ?? 'docx'}`;

/** The Word file of what was typed: no dot or space at an end, and one
 *  extension. It is that of `now`, the name the document has: a template stays
 *  one, and macros stay in the file (issue #1421). `undefined`: nothing is left
 *  of what was typed. */
export function fileNameOf(typed: string, now?: string): string | undefined {
    const ends = /^[\s.]+|[\s.]+$/gu;
    const whole = allowedInName(typed).replace(ends, '');
    const stem = (wordFormatOf(whole) ? stemOf(whole) : whole).replace(ends, '');
    return stem === '' ? undefined : `${stem}${extensionOf(wordFormatOf(now) ? now : whole)}`;
}

const RTL = '[\\p{Script=Arabic}\\p{Script=Hebrew}\\p{Script=Syriac}\\p{Script=Thaana}]';
const HAS_RTL = new RegExp(RTL, 'u');
const FIRST_IS_RTL = new RegExp(`^\\P{L}*${RTL}`, 'u');

/** The side a name begins on; `undefined`: the host's, there is no letter yet. */
export const nameDirection = (name: string): 'rtl' | 'ltr' | undefined =>
    !/\p{L}/u.test(name) ? undefined : FIRST_IS_RTL.test(name) ? 'rtl' : 'ltr';

/** The browser's tab: the star first, the end of a tab is cut off. An Arabic
 *  name is kept together among the other words. */
export function tabTitle(at: { name: string; unsaved: boolean; app: string }): string {
    const name = HAS_RTL.test(at.name) ? `\u2068${at.name}\u2069` : at.name;
    return `${at.unsaved ? '*' : ''}${name} – ${at.app}`;
}
