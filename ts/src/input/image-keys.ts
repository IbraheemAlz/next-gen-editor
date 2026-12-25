/* Issues #554 / #506 / #789 / #1024 / #1388 — the keyboard with a picture
 * selected as an object.
 *
 * The engine knows the picture (`SelectionKind` `OBJECT`), so most keys need
 * nothing here and go their ordinary way: a letter, Enter or an input method
 * puts its text behind the picture (Word for the web, issue #780), Delete and
 * Backspace remove it as one undo step, a formatting key is about its
 * paragraph, copy, cut and paste are about the picture. The arrows, Home and
 * End leave it from its own place in the text, with Shift they take more than
 * it, and Escape leaves one that floats or stands beside the body: that too the
 * engine decides, because it may have selected the picture in a key this page
 * has not heard the answer to (Shift+Right, Shift+Right). What is left are the
 * keys that do something on the PAGE:
 *
 *   - Issue #853 — the arrows move a FLOATING picture by a step, with Ctrl by
 *     one pixel; it stays selected. It has no place in a line to leave.
 *   - Issue #789 (Word for the web, measured 2026-12-24) — Tab / Shift+Tab
 *     select the next / previous picture of the same story in document
 *     order and insert nothing; with no further picture the selection
 *     stays (`adjacentPicture`). PageUp / PageDown keep the picture
 *     selected and scroll the view by a page.
 *
 * Pure planning lives here (`planImageKey`, unit-tested without a DOM); the
 * doing is `runImageKey`. */
import { bandOf, shortcutChord } from '@nge/core';
import type { BlockPath, HeaderFooterArea, TextBoxHop } from '../engine/types';

/** The slice of a key event the planner reads. */
export interface KeyInfo {
    key: string;
    shiftKey: boolean;
    ctrlKey: boolean;
    metaKey: boolean;
    altKey: boolean;
    getModifierState?(key: string): boolean;
}

/** The selected picture, as `GET_IMAGE_RECTS` addresses it. */
export interface KeyedImage {
    path: BlockPath;
    at: number;
    /** Text-box chain the picture lives in (empty = body, or a header /
     *  footer part: `storyArea`). */
    story: TextBoxHop[];
    /** `ImageRect.storyRid` (`''` for a body picture; the part's rid for a
     *  header / footer picture). */
    storyRid: string;
    /** Issue #573 — `ImageRect.story_area`: `'Header'` / `'Footer'` for a
     *  picture of the part being edited (`path` rooted in it), the same for
     *  the note being edited (issue #853), `'TextBox'` for a text-box picture,
     *  absent for a body picture. */
    storyArea?: HeaderFooterArea | undefined;
    /** Issue #162 — `ImageRect.band`: the header or footer it stands in, itself
     *  or in a text box there. */
    band?: HeaderFooterArea | undefined;
    /** Text runs around it, or it lies over or under the text. */
    floating?: boolean;
}

/** Which story the engine's caret is in right now. */
export interface ActiveStory {
    /** `BridgeStoryRef.area` (`'TextBox'`, a header / footer area, …) —
     *  absent for the body. */
    area: string;
    /** A text box of a header or footer: `"<rid of the part>:<its boxes>"`. */
    rid: string;
    /** Issue #162 — the header or footer such a text box stands in. */
    band?: string | undefined;
}

/** The picture fields that say which story it belongs to. */
export type ImageStoryFields = Pick<KeyedImage, 'story' | 'storyRid' | 'storyArea' | 'band'>;

/** The header or footer part a story is of; `undefined` elsewhere. */
function partOf(story: ActiveStory | undefined): string | undefined {
    const band = bandOf(story);
    if (!story || !band) return undefined;
    const boxed = story.area === 'TextBox';
    return `${band}:${boxed ? story.rid.slice(0, story.rid.lastIndexOf(':')) : story.rid}`;
}

/** The story a picture's positions are rooted in, as `ActiveStory`
 *  (`undefined` = the body). Issue #573 — a header / footer picture's is
 *  the part it belongs to. */
export function storyOfImage(img: ImageStoryFields): ActiveStory | undefined {
    const area = img.storyArea;
    if (area !== undefined && area !== 'TextBox') return { area, rid: img.storyRid };
    if (img.story.length === 0) return undefined;
    return { area: 'TextBox', rid: img.storyRid, ...(img.band && { band: img.band }) };
}

/** Issue #573 — whether a click may select `img` while `active` is the
 *  story being edited (clean-room memo §2: only the active story's drawing
 *  layer is hit-tested). A header / footer picture only while its own part
 *  is edited, and while a part is edited only its pictures, the ones in its
 *  text boxes too (issue #162); a body or text-box picture from the body or a
 *  text box (issue #506: the click enters the picture's story). */
export function pictureHittable(img: ImageStoryFields, active?: ActiveStory): boolean {
    return partOf(storyOfImage(img)) === partOf(active);
}

export type ImageKeyPlan =
    /** The key means what it always means; the engine applies it to the
     *  picture. */
    | { kind: 'pass' }
    /** Issue #789 — select the next / previous picture of the story. */
    | { kind: 'step'; forward: boolean }
    /** Issue #789 — scroll the view by a page, the picture stays selected. */
    | { kind: 'scroll'; forward: boolean }
    /** Issue #853 — move a floating picture one step on the page, a `fine`
     *  one of a pixel. */
    | { kind: 'nudge'; dx: number; dy: number; fine: boolean };

const PASS: ImageKeyPlan = { kind: 'pass' };

const ARROWS: Partial<Record<string, readonly [dx: number, dy: number]>> = {
    ArrowLeft: [-1, 0],
    ArrowRight: [1, 0],
    ArrowUp: [0, -1],
    ArrowDown: [0, 1],
};

/** What a key does while `img` is object-selected. */
export function planImageKey(k: KeyInfo, img: Pick<KeyedImage, 'floating'>): ImageKeyPlan {
    /* AltGr is Ctrl+Alt on Windows and types a character (issue #678). */
    const chord = shortcutChord(k) === 'ctrl';
    if (k.altKey && !k.ctrlKey) return PASS;
    if (k.key === 'Tab') return chord ? PASS : { kind: 'step', forward: !k.shiftKey };
    if (k.shiftKey) return PASS;
    const arrow = ARROWS[k.key];
    if (arrow && img.floating) return { kind: 'nudge', dx: arrow[0], dy: arrow[1], fine: chord };
    const page = k.key === 'PageUp' || k.key === 'PageDown';
    if (page && !chord) return { kind: 'scroll', forward: k.key === 'PageDown' };
    return PASS;
}

/** Document order of two positions in one story: by path step (a block's
 *  index, then the cell's row and column, then the block inside it), then by
 *  byte. A position in a block comes before one deeper inside it. */
function comparePositions(a: Pick<KeyedImage, 'path' | 'at'>, b: Pick<KeyedImage, 'path' | 'at'>): number {
    const keys = (p: BlockPath): number[] =>
        p.steps.flatMap((s) => (s.kind === 'BLOCK' ? [s.idx] : [s.row, s.col]));
    const [x, y] = [keys(a.path), keys(b.path)];
    for (let i = 0; i < Math.min(x.length, y.length); i++) {
        const d = x[i]! - y[i]!;
        if (d !== 0) return d;
    }
    return x.length - y.length || a.at - b.at;
}

/** Issue #789 — the picture Tab (`forward`) / Shift+Tab goes to from the one
 *  at `from`: the next / previous one of `story` in DOCUMENT order (the listed
 *  order is the painter's: a page's floats come after its text).
 *  `undefined` at the ends. */
export function adjacentPicture<T extends KeyedImage>(
    all: readonly T[],
    from: Pick<KeyedImage, 'path' | 'at'>,
    story: ActiveStory | undefined,
    forward: boolean,
): T | undefined {
    let best: T | undefined;
    for (const im of all) {
        if (!storyMatches(im, story)) continue;
        const d = comparePositions(im, from);
        if (forward ? d <= 0 : d >= 0) continue;
        if (!best || (forward ? comparePositions(im, best) < 0 : comparePositions(im, best) > 0)) {
            best = im;
        }
    }
    return best;
}

/** Whether the engine's active story is the one the picture's paths are
 *  rooted in (in the wrong story they would name a place of another text). */
export function storyMatches(img: ImageStoryFields, active?: ActiveStory): boolean {
    const own = storyOfImage(img);
    if (own === undefined) return active === undefined;
    return active !== undefined && active.area === own.area && active.rid === own.rid;
}

/** What the caller does with the key event: `'consumed'` = `preventDefault`
 *  and stop, `'continue'` = the key goes on. */
export type ImageKeyOutcome = 'consumed' | 'continue';

/** Issue #789 — what a key does on the page, not in the text. */
export interface PictureView {
    /** Select the next / previous picture (`adjacentPicture`). */
    step(forward: boolean): void;
    /** Scroll the view by a page. */
    scrollPage(forward: boolean): void;
    /** Issue #853 — move the floating picture. */
    nudge(dx: number, dy: number, fine: boolean): void;
}

/** Carry out `planImageKey`'s plan. */
export function runImageKey(plan: ImageKeyPlan, view: PictureView): ImageKeyOutcome {
    switch (plan.kind) {
        case 'pass':
            return 'continue';
        case 'step':
            view.step(plan.forward);
            return 'consumed';
        case 'scroll':
            view.scrollPage(plan.forward);
            return 'consumed';
        case 'nudge':
            view.nudge(plan.dx, plan.dy, plan.fine);
            return 'consumed';
    }
}
