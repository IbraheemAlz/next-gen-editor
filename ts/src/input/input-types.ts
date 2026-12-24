/* What the browser asks of the hidden text input (`beforeinput`), as the
 * commands that do it (pure; `input-types.test.ts`).
 *
 * Not every edit is a letter or a key this shell knows: Cmd+Backspace on a Mac
 * is `deleteSoftLineBackward`, the browser's own Edit menu says `historyUndo`,
 * a spelling checker `insertReplacementText`. Every event is cancelled, because
 * the text lives in the engine, so what is not carried out here has to be
 * refused in words: nothing happening is not an answer (issue #673).
 *
 * Places stay out of the commands (#53, #64): the engine takes its own caret. */
import { t } from '@nge/core';
import type { Command } from '../engine/types';

/** The part of an `InputEvent` that is read. */
export interface InputRequest {
    readonly inputType: string;
    readonly data: string | null;
    readonly dataTransfer?: Pick<DataTransfer, 'getData'> | null;
}

export type InputPlan =
    /** Post these, in this order. */
    | { kind: 'post'; commands: readonly Command[] }
    /** It cannot be done: say so. */
    | { kind: 'refuse'; why: string }
    /** Another handler has it. */
    | { kind: 'leave' };

const post = (...commands: Command[]): InputPlan => ({ kind: 'post', commands });
const refuse = (why: string): InputPlan => ({ kind: 'refuse', why });
const erase = (forward: boolean, by_word = false): Command => ({
    type: 'DELETE_AT_CARET',
    forward,
    by_word,
});
const reach = (direction: 'LineHome' | 'LineEnd'): Command => ({
    type: 'MOVE_CARET',
    direction,
    extend: true,
});

/** `selected`: text or a picture is selected, as far as the page knows. */
export function planInput(e: InputRequest, selected: boolean): InputPlan {
    switch (e.inputType) {
        case 'insertText':
            return e.data ? post({ type: 'INSERT_TEXT', at: undefined, text: e.data }) : post();
        /* Enter is `insertLineBreak` in a <textarea> and `insertParagraph` in
           editable HTML. The soft break (Shift+Enter) is taken at the key. */
        case 'insertParagraph':
        case 'insertLineBreak':
            return post({ type: 'SPLIT_PARAGRAPH', at: undefined });
        case 'deleteContentBackward':
            return post(erase(false));
        case 'deleteContentForward':
            return post(erase(true));
        case 'deleteWordBackward':
            return post(erase(false, true));
        case 'deleteWordForward':
            return post(erase(true, true));

        /* Up to the start or the end of the line; where the caret stands there
           already, one character further, which joins the lines as on a Mac. */
        case 'deleteSoftLineBackward':
        case 'deleteHardLineBackward':
            return selected ? post(erase(false)) : post(reach('LineHome'), erase(false));
        case 'deleteSoftLineForward':
        case 'deleteHardLineForward':
            return selected ? post(erase(true)) : post(reach('LineEnd'), erase(true));

        case 'historyUndo':
            return post({ type: 'UNDO' });
        case 'historyRedo':
            return post({ type: 'REDO' });

        /* The browser's own "writing direction" (a menu, or Ctrl+Shift on a
           Windows with a right-to-left keyboard): the paragraph's, as in Word. */
        case 'formatSetBlockTextDirection': {
            const direction = e.data === 'rtl' ? 'Rtl' : e.data === 'ltr' ? 'Ltr' : undefined;
            if (direction === undefined) return post();
            return post({ type: 'SET_PARAGRAPH_DIRECTION', direction });
        }

        /* Text the browser brings itself, with no `paste` event before it. */
        case 'insertFromDrop':
        case 'insertFromPaste':
        case 'insertFromPasteAsQuotation':
        case 'insertFromYank': {
            const text = e.data || e.dataTransfer?.getData('text/plain');
            return text ? post({ type: 'PASTE_PLAIN', text }) : post();
        }

        /* Which word it corrects only the browser knows, and it knows an empty
           text box: guessing would replace the wrong one. */
        case 'insertReplacementText': {
            const text = e.data || e.dataTransfer?.getData('text/plain');
            if (!text) return post();
            if (selected) return post({ type: 'INSERT_TEXT', at: undefined, text });
            return refuse(
                t(
                    'Not replaced: the editor cannot tell which word “{word}” is for. ' +
                        'Select the word, then choose the correction again or type it.',
                    { word: shortened(text) },
                ),
            );
        }
        case 'insertTranspose':
            return refuse(
                t('Not swapped: the editor cannot swap two letters yet. Type them again.'),
            );

        default:
            /* What an input method does is the composition handlers' matter. */
            if (/composition/i.test(e.inputType)) return { kind: 'leave' };
            return refuse(t('Nothing was changed: the editor cannot do this yet.'));
    }
}

const shortened = (text: string): string => {
    const letters = [...text];
    return letters.length > 40 ? `${letters.slice(0, 40).join('')}…` : text;
};
