/**
 * Issue #259 - another document is about to take this one's place: its file is
 * being read, or what stood here is being put away. Whoever brings it says so
 * from the moment it was chosen, and the host's text input keeps what is typed
 * from then on for the document that comes. The one that goes gets no letter
 * more: it would go with it.
 *
 * ONE per engine, like the Format Painter: the File menu speaks, the text input
 * of any host listens.
 */
import { createSignal, type Accessor } from 'solid-js';
import type { EngineHandle } from './EngineProvider';

export interface NextDocument {
    /** A document is on its way. */
    coming: Accessor<boolean>;
    /** One is, until the returned function is called: it is there, or it will
     *  not come. */
    announce: () => () => void;
}

/** Exported for its unit test. */
export function createNextDocument(): NextDocument {
    const [coming, setComing] = createSignal(false);
    let onTheWay = 0;
    return {
        coming,
        announce: () => {
            onTheWay += 1;
            setComing(true);
            let over = false;
            return () => {
                if (over) return;
                over = true;
                onTheWay -= 1;
                if (onTheWay === 0) setComing(false);
            };
        },
    };
}

const known = new WeakMap<EngineHandle, NextDocument>();

export function nextDocumentFor(engine: EngineHandle): NextDocument {
    let next = known.get(engine);
    if (next === undefined) {
        next = createNextDocument();
        known.set(engine, next);
    }
    return next;
}
