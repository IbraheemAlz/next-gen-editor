/* The word an input method or a dead key has open, as the commands the engine
 * gets (pure; `composing.test.ts`).
 *
 * The browser's events are the truth, and the engine has to hear of the end
 * whichever way it comes:
 *
 *   - `compositionend.data` IS the commit (epic #555 row 37, memo §10). A
 *     cancelled composition (Escape in the input method) ends with empty data
 *     and no last `compositionupdate`: committing the last update's text would
 *     insert what the user has just thrown away, and replace the selection with
 *     it. So a final text the engine has not seen is handed over first; an empty
 *     commit leaves the document and the selection as they were.
 *   - Issue #673 — it can also end without an event: Ctrl+Z behind a dead key
 *     (Chrome on Linux, with ibus) takes the accent back and says nothing. The
 *     next event of the text input that is not part of a composition tells.
 *   - Issue #1230 — after a crash the engine knows of no composition, so all the
 *     browser still says about this one is said to it anew. */
import type { Command } from '../engine/types';

export class Composing {
    private open = false;
    /** The text the engine last saw of it; `undefined`: it may have seen none. */
    private seen: string | undefined = '';

    /** `compositionstart`. The engine's own caret is where it is (issue #64):
     *  the page's mirror may still hold the one from before a click. */
    start(): Command[] {
        this.open = true;
        this.seen = '';
        return [{ type: 'BEGIN_COMPOSITION', at: undefined }];
    }

    /** `compositionupdate`. */
    update(text: string): Command[] {
        this.open = true;
        this.seen = text;
        return [{ type: 'UPDATE_COMPOSITION', text, target_range: undefined }];
    }

    /** `compositionend`. */
    end(text: string): Command[] {
        const last = text === this.seen ? [] : this.update(text);
        this.open = false;
        this.seen = '';
        return [...last, { type: 'END_COMPOSITION', commit: true }];
    }

    /** Any other event of the text input, by its `isComposing`: one that says
     *  no while a word is open is the end of it, and nothing came of the word. */
    meanwhile(isComposing: boolean): Command[] {
        if (!this.open || isComposing) return [];
        this.open = false;
        this.seen = '';
        return [{ type: 'END_COMPOSITION', commit: false }];
    }

    /** The engine is gone. */
    engineLost(): void {
        this.seen = undefined;
    }
}
