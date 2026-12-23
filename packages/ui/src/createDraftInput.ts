/**
 * createDraftInput — what the user is typing in a toolbar box wins over the
 * engine's replies (issue #838).
 *
 * A toolbar box shows a value the ENGINE owns (the font size at the caret).
 * Bound with `value={…}`, the box is rewritten by every reply, and a reply
 * can land between two keystrokes: the size just typed was lost (28 stayed
 * 24), or the next digit joined the old value (248).
 *
 * Here the box is the user's from the first keystroke until the text is
 *  - committed (Enter, leaving the box, a stepper or list pick) AND the
 *    command has settled, so the old value never flashes back, or
 *  - dropped (Escape, or leaving the box with nothing to commit).
 * The component writes the engine's value into the element only while
 * `editing()` is false. The element keeps its own text (never write a draft
 * back into it: a number box reads "10." as no value at all).
 *
 * State and rules only, no DOM: the component wires the events.
 */
import { createSignal, type Accessor } from 'solid-js';

export interface DraftInput {
    /** The box holds the user's text: do not write the engine's value. */
    editing: Accessor<boolean>;
    /** The user changed the text (`input`). */
    typed(): void;
    /** Apply the text. The box stays the user's until the command has
     *  settled, and longer when they typed on in the meantime. */
    commit(raw: string): Promise<void>;
    /** The focus left the box (`blur`, which comes after `change`): text
     *  nobody committed is forgotten, a commit on its way is waited for. */
    left(): void;
    /** Forget the text at once (Escape). */
    drop(): void;
}

export function createDraftInput(apply: (raw: string) => Promise<unknown> | void): DraftInput {
    const [editing, setEditing] = createSignal(false);
    /* Counts the user's edits, so a commit can tell whether they typed on. */
    let edits = 0;
    let inFlight = 0;
    let away = false;
    return {
        editing,
        typed() {
            edits += 1;
            away = false;
            setEditing(true);
        },
        async commit(raw) {
            const at = edits;
            inFlight += 1;
            setEditing(true);
            try {
                await apply(raw);
            } finally {
                inFlight -= 1;
                if (edits === at || (away && inFlight === 0)) setEditing(false);
            }
        },
        left() {
            away = true;
            if (inFlight === 0) setEditing(false);
        },
        drop() {
            edits += 1;
            setEditing(false);
        },
    };
}
