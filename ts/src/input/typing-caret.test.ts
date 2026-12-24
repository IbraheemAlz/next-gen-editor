import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Command, Event } from '../engine/types';
import type { ActiveStory, KeyedImage } from './image-keys';
import { placeCaretForTyping } from './typing-caret';

/* Insert > Symbol and the no-break space with a picture selected: the text
 * goes behind the picture, not to the caret of before the click. */

const store = vi.hoisted(() => ({
    picture: undefined as unknown,
    story: undefined as unknown,
    left: 0,
}));
vi.mock('../state/engine-store', () => ({
    selectedImageForKeys: () => store.picture,
    activeStoryForKeys: () => store.story,
    leaveImageSelection: () => {
        store.left += 1;
        store.picture = undefined;
    },
}));

const PICTURE: KeyedImage = {
    path: { steps: [{ kind: 'BLOCK', idx: 2 }] },
    at: 7,
    story: [],
    storyRid: '',
    rtl: false,
};

function rig(picture: KeyedImage | undefined, story?: ActiveStory) {
    store.picture = picture;
    store.story = story;
    const sent: Command[] = [];
    const client = {
        dispatch: (cmd: Command) => {
            sent.push(cmd);
            return Promise.resolve({ type: 'SELECTION_CHANGED' } as Event);
        },
    };
    return { client, sent };
}

beforeEach(() => {
    store.left = 0;
});

describe('placeCaretForTyping', () => {
    it('puts the caret behind the selected picture and leaves the picture', () => {
        const { client, sent } = rig(PICTURE);
        expect(placeCaretForTyping(client)).toBe(true);
        const behind = { path: PICTURE.path, offset: 10 };
        expect(sent).toEqual([
            { type: 'SET_SELECTION', range: { start: behind, end: behind }, caret: behind },
        ]);
        expect(store.left).toBe(1);
        /* The next symbol follows the first one: no picture, no move. */
        expect(placeCaretForTyping(client)).toBe(true);
        expect(sent).toHaveLength(1);
    });

    it('types nothing for a picture of a story that is not being edited', () => {
        const { client, sent } = rig(PICTURE, { area: 'Header', rid: 'rId7' });
        expect(placeCaretForTyping(client)).toBe(false);
        expect(sent).toEqual([]);
        expect(store.left).toBe(0);
    });
});
