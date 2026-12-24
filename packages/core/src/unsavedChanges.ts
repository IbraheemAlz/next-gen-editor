/**
 * unsavedChanges — whether the document holds something that is in no file yet,
 * as a signal (issue #1186). The answer is the client's own
 * (`EngineClientLike.hasUnsavedChanges`), one per engine; nothing here decides
 * it a second time.
 */
import { createRoot, createSignal, type Accessor } from 'solid-js';
import type { EngineClientLike } from './types';

export interface UnsavedChanges {
    readonly unsaved: Accessor<boolean>;
    /** Look again. Every answer of the engine does; a file that has been
     *  written says nothing by itself. */
    recheck(): void;
}

type Asked = Pick<EngineClientLike, 'hasUnsavedChanges' | 'subscribe'>;

const known = new WeakMap<object, UnsavedChanges>();

export function unsavedChangesOf(engine: Asked): UnsavedChanges {
    const existing = known.get(engine);
    if (existing) return existing;
    const made = createRoot((): UnsavedChanges => {
        const read = (): boolean => engine.hasUnsavedChanges === true;
        const [unsaved, setUnsaved] = createSignal(read());
        let waiting = false;
        /* The client folds a reply in behind the fan-out: a task later the
           answer is right, and one look is enough for a burst. */
        const recheck = (): void => {
            if (waiting) return;
            waiting = true;
            setTimeout(() => {
                waiting = false;
                setUnsaved(read());
            });
        };
        engine.subscribe(recheck);
        return { unsaved, recheck };
    });
    known.set(engine, made);
    return made;
}
