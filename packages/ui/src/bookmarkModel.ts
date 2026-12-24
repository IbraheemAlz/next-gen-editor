/**
 * bookmarkModel — the decisions of the Bookmark dialog (issue #866): what
 * the list shows and in which order, which one the typed name means, and
 * what is wrong with a name.
 */
import type { OutlineBookmark } from '@nge/core';
import { t } from './language';

export type BookmarkSort = 'name' | 'location';

/** `_Toc…` and `_Ref…` are Word's own: shown only when asked for. `all` is
 *  in document order, which is "by location". */
export function shownBookmarks(
    all: readonly OutlineBookmark[],
    sort: BookmarkSort,
    withHidden: boolean,
): OutlineBookmark[] {
    const shown = all.filter((b) => withHidden || !b.hidden);
    if (sort === 'location') return shown;
    return shown.sort((a, b) => a.name.localeCompare(b.name));
}

/** The bookmark `name` means: names are the same whatever their case. */
export function bookmarkNamed(
    all: readonly OutlineBookmark[],
    name: string,
): OutlineBookmark | undefined {
    const wanted = name.trim().toLowerCase();
    return all.find((b) => b.name.toLowerCase() === wanted);
}

const MAX_NAME_CHARACTERS = 40;

/** Why Word does not take `name`, or `undefined`. The engine holds the same
 *  rule (`engine::check_bookmark_name`); saying it here keeps the answer in
 *  the dialog instead of a toast. */
export function nameProblem(name: string): string | undefined {
    const characters = [...name];
    if (characters.length === 0) return t('Enter a name.');
    if (!/^\p{Alphabetic}/u.test(name)) return t('A name starts with a letter.');
    if (/\s/u.test(name)) return t('A name has no spaces: use an underscore.');
    if (!/^[\p{Alphabetic}\p{N}_]+$/u.test(name)) {
        return t('A name holds only letters, digits and underscores.');
    }
    if (characters.length > MAX_NAME_CHARACTERS) {
        return t('A name has at most {n} characters.', { n: MAX_NAME_CHARACTERS });
    }
    return undefined;
}

const IN_AREA: Record<NonNullable<OutlineBookmark['area']>, string> = {
    Header: '{name} (header)',
    Footer: '{name} (footer)',
    Footnote: '{name} (footnote)',
    Endnote: '{name} (endnote)',
    TextBox: '{name} (text box)',
};

/** The row's text: the name, and where it is when not in the body. */
export function bookmarkLabel(b: OutlineBookmark): string {
    return b.area === undefined ? b.name : t(IN_AREA[b.area], { name: b.name });
}
