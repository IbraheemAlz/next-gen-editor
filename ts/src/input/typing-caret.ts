/* Where text goes that no key press brings (Ctrl+Shift+Space, Insert > Symbol,
 * the breaks of the Layout tab).
 *
 * A picture is selected in the shell, so the engine's caret is still where it
 * was before the click (issue #554), out of the user's sight. Text goes behind
 * the picture and the picture stays, as for a typed letter (issue #780). */
import { activeStoryForKeys, leaveImageSelection, selectedImageForKeys } from '../state/engine-store';
import { caretAtEdge, storyMatches, type ImageKeyClient } from './image-keys';

/** Post the caret's move behind the selected picture, if one is selected; the
 *  caller posts its text right after. `false`: the picture stands in a story
 *  that is not being edited, so there is no place for text. */
export function placeCaretForTyping(client: ImageKeyClient): boolean {
    const picture = selectedImageForKeys();
    if (!picture) return true;
    if (!storyMatches(picture, activeStoryForKeys())) return false;
    leaveImageSelection(client.dispatch(caretAtEdge(picture, 'after')));
    return true;
}
