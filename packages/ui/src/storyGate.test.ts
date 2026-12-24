import { describe, expect, it } from 'vitest';
import type { BridgeStoryRef, EditorState } from '@nge/core';
import { bodyReason } from './storyGate';

/* Issue #1166 - an open header or note closes what the engine takes in the
 * body only, and nothing else. */

const editing = (area?: BridgeStoryRef['area']): Pick<EditorState, 'editingStory'> => ({
    editingStory: () => (area && ({ area } as BridgeStoryRef)),
});

describe('bodyReason', () => {
    it('says why a new comment has no place in a header', () => {
        expect(bodyReason(editing('Header'), 'INSERT_COMMENT')).toContain('header');
    });

    it('has nothing against a command that works there, or anything in the body', () => {
        expect(bodyReason(editing('Header'), 'TOGGLE_FORMATTING')).toBeUndefined();
        expect(bodyReason(editing(), 'INSERT_COMMENT')).toBeUndefined();
    });
});
