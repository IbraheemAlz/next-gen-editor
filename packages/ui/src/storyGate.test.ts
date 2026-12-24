/* Issue #1113 - a page control that is closed says what to close first. */
import { describe, expect, it } from 'vitest';
import type { EditorState } from '@nge/core';
import { storyReason } from './storyGate';

type Story = NonNullable<ReturnType<EditorState['editingStory']>>;

const reasonIn = (area: Story['area'] | undefined) =>
    storyReason({ editingStory: () => (area === undefined ? undefined : ({ area } as Story)) });

describe('storyReason', () => {
    it('names what is open', () => {
        expect(reasonIn('Header')).toBe('Close the header or footer first');
        expect(reasonIn('Footer')).toBe('Close the header or footer first');
        expect(reasonIn('Footnote')).toBe('Close the note first');
        expect(reasonIn('Endnote')).toBe('Close the note first');
        expect(reasonIn('TextBox')).toBe('Close the text box first');
    });

    it('says nothing in the body', () => {
        expect(reasonIn(undefined)).toBeUndefined();
    });
});
