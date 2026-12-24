/* Issues #449 / #1113 - what a control says when it is closed. */
import { describe, expect, it } from 'vitest';
import type { EditorCommands, EditorState, ProtectionRefusal } from '@nge/core';
import { protectionGate } from './protectionGate';

type Area = NonNullable<ReturnType<EditorState['editingStory']>>['area'];

const gateOf = (
    methods: (keyof EditorCommands)[],
    area?: Area,
    refusal?: ProtectionRefusal,
) =>
    protectionGate(
        {
            protectionRefusal: () => refusal,
            editingStory: () => area && ({ area } as ReturnType<EditorState['editingStory']>),
        },
        ...methods,
    );
const says = (method: keyof EditorCommands, area?: Area, refusal?: ProtectionRefusal) =>
    gateOf([method], area, refusal).title('What it does');

describe('the title of a control', () => {
    it('names what to close first where the engine does not take the command', () => {
        const band = 'Close the header or footer first';
        const free = 'What it does';
        for (const [area, sectionBreak, margins] of [
            [undefined, free, free],
            ['Header', band, free],
            ['Footer', band, free],
            ['Footnote', 'Close the note first', 'Close the note first'],
            ['Endnote', 'Close the note first', 'Close the note first'],
            ['TextBox', 'Close the text box first', 'Close the text box first'],
        ] as const) {
            expect(says('insertSectionBreak', area), area ?? 'the body').toBe(sectionBreak);
            expect(says('setPageMarginsAtCaret', area), area ?? 'the body').toBe(margins);
            /* Issue #1302 - it goes wherever paper and margins go. */
            expect(says('insertPageBreak', area), area ?? 'the body').toBe(margins);
        }
    });

    it('closes a control only when none of its commands is taken', () => {
        const lines = ['setLineNumbering', 'suppressLineNumbers'] as const;
        expect(gateOf([...lines]).closed()).toBe(false);
        expect(gateOf([...lines], 'Header').closed()).toBe(false);
        expect(gateOf(['suppressLineNumbers'], 'Header').closed()).toBe(true);
        expect(gateOf([...lines], 'Footnote').closed()).toBe(true);
    });

    it('stays as it is where the command works too', () => {
        expect(says('setParagraphAlign', 'Header')).toBe('What it does');
        expect(says('canRetryGpuRenderer', 'Header'), 'no command at all').toBe('What it does');
    });

    it('gives the reason of a protected document first', () => {
        const refusal = { title: 'Not available' } as ProtectionRefusal;
        expect(says('insertSectionBreak', 'Header', refusal)).toBe('Not available');
    });
});
