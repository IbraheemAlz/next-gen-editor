/**
 * Issue #1493 - who writes fast presses OK in a dialog and writes on. The
 * dialog stands until the engine has done what OK said, for it may have to
 * stay; what is typed meanwhile is for the text behind it.
 *
 * ONE per engine, like {@link nextDocumentFor}: the dialogs speak, the text
 * input of the host listens. Without one the keys stay where they are.
 */
import type { EngineHandle } from './EngineProvider';

/** To be called once: `gone`, and what was typed goes into the document; or the
 *  dialog has to stay, and it was typed for nobody. */
export type GiveBack = (gone: boolean) => void;

export interface KeysBehind {
    /** The host's text input takes the keys whenever somebody lends them, and
     *  keeps what they say to itself until they are given back. The answer:
     *  it does no longer. */
    takenBy: (take: () => GiveBack) => () => void;
    lend: () => GiveBack;
}

/** Exported for its unit test. */
export function createKeysBehind(): KeysBehind {
    let input: (() => GiveBack) | undefined;
    return {
        takenBy: (take) => {
            input = take;
            return () => {
                if (input === take) input = undefined;
            };
        },
        lend: () => input?.() ?? (() => undefined),
    };
}

const known = new WeakMap<EngineHandle, KeysBehind>();

export function keysBehindFor(engine: EngineHandle): KeysBehind {
    let keys = known.get(engine);
    if (keys === undefined) {
        keys = createKeysBehind();
        known.set(engine, keys);
    }
    return keys;
}
