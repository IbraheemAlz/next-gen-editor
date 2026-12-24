/* Issue #454 - which failures without a cause the user could know are said:
 * those of a command somebody gave. */
import { describe, expect, it } from 'vitest';
import { ERROR_KIND_PRESENTATION, toastMessageFor } from './ErrorToast';

const failed = (message: string, command: string) => ({
    kind: 'Internal' as const,
    message,
    command,
});

describe('a failure inside the engine', () => {
    it('is said when it answers a command', () => {
        expect(toastMessageFor(failed('InsertText: story_mutate', 'INSERT_TEXT'))).toMatch(
            /^Something went wrong inside the editor/,
        );
        for (const kind of ['Internal', 'NotReady', 'Unimplemented'] as const) {
            expect(ERROR_KIND_PRESENTATION[kind]).toBe('toast');
        }
    });

    it('is left to the bar with the missing fonts when it is a font', () => {
        expect(toastMessageFor(failed('LoadFont: not a font', 'LOAD_FONT'))).toBeUndefined();
    });
});
