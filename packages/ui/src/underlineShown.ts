/**
 * underlineShown — which row of the underline menu is marked: the line the text
 * at the caret has. None for text without one, and for a selection with several.
 */
import type { UnderlineStyle } from '@nge/core';

export const underlineShown = (
    attrs: { readonly underline: UnderlineStyle } | undefined,
    mixed: boolean,
): UnderlineStyle | undefined =>
    mixed || attrs === undefined || attrs.underline === 'None' ? undefined : attrs.underline;
