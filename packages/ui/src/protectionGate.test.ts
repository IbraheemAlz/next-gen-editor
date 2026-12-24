/* Issues #449 / #1113 - what a control says when it is closed. */
import { describe, expect, it } from 'vitest';
import type { EditorCommands, EditorState, ProtectionRefusal } from '@nge/core';
import { protectionGate } from './protectionGate';

type Area = NonNullable<ReturnType<EditorState['editingStory']>>['area'];

const says = (method: keyof EditorCommands, area?: Area, refusal?: ProtectionRefusal) =>
    protectionGate(
        {
            protectionRefusal: () => refusal,
            editingStory: () => area && ({ area } as ReturnType<EditorState['editingStory']>),
        },
        method,
    ).title('What it does');

describe('the title of a control', () => {
    it('names what to close first where the body alone takes the command', () => {
        for (const [area, words] of [
            [undefined, 'What it does'],
            ['Header', 'Close the header or footer first'],
            ['Footer', 'Close the header or footer first'],
            ['Footnote', 'Close the note first'],
            ['Endnote', 'Close the note first'],
            ['TextBox', 'Close the text box first'],
        ] as const) {
            expect(says('setPageMarginsAtCaret', area), area ?? 'the body').toBe(words);
        }
    });

    it('stays as it is where the command works too', () => {
        expect(says('setParagraphAlign', 'Header')).toBe('What it does');
        expect(says('canRetryGpuRenderer', 'Header'), 'no command at all').toBe('What it does');
    });

    it('gives the reason of a protected document first', () => {
        const refusal = { title: 'Not available' } as ProtectionRefusal;
        expect(says('setPageMarginsAtCaret', 'Header', refusal)).toBe('Not available');
    });
});
