/* Issues #554 / #506 / #789 / #1024 — the keyboard with a picture selected as
 * an object.
 *
 * The engine knows the picture (`SelectionKind` `OBJECT`), so most keys need
 * nothing here and go their ordinary way: a letter, Enter or an input method
 * puts its text behind the picture (Word for the web, issue #780), Delete and
 * Backspace remove it as one undo step, a formatting key is about its
 * paragraph, copy, cut and paste are about the picture. What is left are the
 * keys that MOVE, which with a picture mean something of their own (clean-room
 * memo `onlyoffice-cursor-memo.md` §9, and the "collapse" rule of §3):
 *
 *   - Left / Right put a caret at the picture's visual left / right edge and
 *     stop; Up / Down put it before / after the picture and then apply the
 *     motion, so the walk starts in the picture's own line. Shift extends
 *     from there.
 *   - Issue #853 — the arrows move a FLOATING picture by a step, with Ctrl by
 *     one pixel; it stays selected. It has no place in a line to leave.
 *   - Issue #789 (Word for the web, measured 2026-12-24) — Tab / Shift+Tab
 *     select the next / previous picture of the same story in document
 *     order and insert nothing; with no further picture the selection
 *     stays (`adjacentPicture`). PageUp / PageDown keep the picture
 *     selected and scroll the view by a page.
 *   - Escape and Home / End leave the selection with the caret just BEFORE
 *     the anchor and go on (Escape stops there): the start / end of the
 *     picture's line, as in Word.
 *
 * Pure planning lives here (`planImageKey`, unit-tested without a DOM); the
 * dispatching is `runImageKey`. Positions: a picture is the 3-byte `U+FFFC`
 * sentinel at byte offset `at` of its paragraph; "before" is `at`, "after"
 * is `at + 3`. In an RTL paragraph the byte order is the reverse of the
 * visual one, so "visual left" is `after` there (`ImageRect.rtl`). */
import { bandOf, shortcutChord } from '@nge/core';
import type {
    BlockPath,
    Command,
    Event,
    HeaderFooterArea,
    LogicalPos,
    MoveDirection,
    TextBoxHop,
} from '../engine/types';

/** UTF-8 length of the `U+FFFC` object-replacement sentinel. */
export const SENTINEL_LEN = 3;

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
    /** The picture's paragraph runs right-to-left (`ImageRect.rtl`). */
    rtl: boolean;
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

export type ImageEdge = 'before' | 'after';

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
    | { kind: 'nudge'; dx: -1 | 0 | 1; dy: -1 | 0 | 1; fine: boolean }
    /** Put the caret at `edge` of the picture, optionally apply a motion,
     *  and either consume the key (`consume`) or let it go on. */
    | {
          kind: 'caret';
          edge: ImageEdge;
          motion?: { direction: MoveDirection; extend: boolean };
          consume: boolean;
      };

/** What a key does while `img` is object-selected. */
export function planImageKey(k: KeyInfo, img: Pick<KeyedImage, 'rtl' | 'floating'>): ImageKeyPlan {
    /* AltGr is Ctrl+Alt on Windows and types a character (issue #678). */
    const chord = shortcutChord(k) === 'ctrl';
    const alt = k.altKey && !k.ctrlKey;

    const horizontal = k.key === 'ArrowLeft' || k.key === 'ArrowRight';
    const vertical = k.key === 'ArrowUp' || k.key === 'ArrowDown';
    if (horizontal || vertical) {
        if (alt) return { kind: 'pass' };
        const extend = k.shiftKey;
        if (img.floating && !extend) {
            const step = k.key === 'ArrowLeft' || k.key === 'ArrowUp' ? -1 : 1;
            return {
                kind: 'nudge',
                dx: horizontal ? step : 0,
                dy: vertical ? step : 0,
                fine: chord,
            };
        }
        if (vertical) {
            const up = k.key === 'ArrowUp';
            return {
                kind: 'caret',
                edge: up ? 'before' : 'after',
                motion: { direction: up ? 'Up' : 'Down', extend },
                consume: true,
            };
        }
        const left = k.key === 'ArrowLeft';
        /* The picture's visual left / right edge as a byte side. */
        const leftEdge: ImageEdge = img.rtl ? 'after' : 'before';
        const rightEdge: ImageEdge = img.rtl ? 'before' : 'after';
        const word = chord;
        if (!extend && !word) {
            /* Collapse to the edge in the direction of travel; no more. */
            return { kind: 'caret', edge: left ? leftEdge : rightEdge, consume: true };
        }
        /* Extend (or jump a word) from the edge BEHIND the direction of
           travel, so the motion crosses the picture / leaves it. */
        const direction: MoveDirection = word
            ? left
                ? 'WordLeft'
                : 'WordRight'
            : left
              ? 'Left'
              : 'Right';
        return {
            kind: 'caret',
            edge: word ? (left ? leftEdge : rightEdge) : left ? rightEdge : leftEdge,
            motion: { direction, extend },
            consume: true,
        };
    }

    if (k.key === 'Escape') return { kind: 'caret', edge: 'before', consume: true };

    /* Ctrl+Home / End go to the document's start / end from the picture; the
       other chords are the browser's. */
    const line = k.key === 'Home' || k.key === 'End';
    if (alt || (chord && !line)) return { kind: 'pass' };

    if (k.key === 'Tab') return { kind: 'step', forward: !k.shiftKey };
    const page = k.key === 'PageUp' || k.key === 'PageDown';
    if (page && !k.shiftKey) return { kind: 'scroll', forward: k.key === 'PageDown' };

    /* Leave the picture with the caret before the anchor, and let the key do
       its normal job from there. */
    if (line || page) return { kind: 'caret', edge: 'before', consume: false };
    return { kind: 'pass' };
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

/** Issue #789 — the picture Tab (`forward`) / Shift+Tab goes to from `from`:
 *  the next / previous one of the same story in DOCUMENT order (the listed
 *  order is the painter's: a page's floats come after its text).
 *  `undefined` at the ends. */
export function adjacentPicture<T extends KeyedImage>(
    all: readonly T[],
    from: KeyedImage,
    forward: boolean,
): T | undefined {
    const story = storyOfImage(from);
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

/** The `SET_SELECTION` that collapses the engine's selection to `edge` of
 *  the picture. */
export function caretAtEdge(img: Pick<KeyedImage, 'path' | 'at'>, edge: ImageEdge): Command {
    const pos: LogicalPos = {
        path: img.path,
        offset: img.at + (edge === 'after' ? SENTINEL_LEN : 0),
    };
    return { type: 'SET_SELECTION', range: { start: pos, end: pos }, caret: pos };
}

/** Whether the engine's active story is the one the picture's paths are
 *  rooted in — only then may a story-rooted `SET_SELECTION` address it (in
 *  the wrong story the position would resolve against another document). */
export function storyMatches(img: ImageStoryFields, active?: ActiveStory): boolean {
    const own = storyOfImage(img);
    if (own === undefined) return active === undefined;
    return active !== undefined && active.area === own.area && active.rid === own.rid;
}

/** What the caller does with the key event: `'consumed'` = `preventDefault`
 *  and stop, `'continue'` = the key goes on. */
export type ImageKeyOutcome = 'consumed' | 'continue';

/** The slice of `EngineClient` the runner needs. */
export interface ImageKeyClient {
    dispatch(cmd: Command): Promise<Event>;
}

/** Issue #789 — what a key does on the page, not in the text. */
export interface PictureView {
    /** Select the next / previous picture (`adjacentPicture`). */
    step(forward: boolean): void;
    /** Scroll the view by a page. */
    scrollPage(forward: boolean): void;
    /** Issue #853 — move the floating picture. */
    nudge(dx: number, dy: number, fine: boolean): void;
}

const NO_VIEW: PictureView = { step: () => {}, scrollPage: () => {}, nudge: () => {} };

/** Carry out `planImageKey`'s plan. Synchronous up to the commands it
 *  posts: they enter the worker queue in key order, ahead of any later
 *  `beforeinput`. */
export function runImageKey(
    plan: ImageKeyPlan,
    img: KeyedImage,
    client: ImageKeyClient,
    active: ActiveStory | undefined,
    onError: (what: string, e: unknown) => void = () => {},
    view: PictureView = NO_VIEW,
): ImageKeyOutcome {
    const post = (cmd: Command, what: string): void => {
        client.dispatch(cmd).catch((e: unknown) => onError(what, e));
    };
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
        case 'caret': {
            if (!storyMatches(img, active)) return 'continue';
            post(caretAtEdge(img, plan.edge), 'place caret at image');
            if (plan.motion) {
                const { direction, extend } = plan.motion;
                post({ type: 'MOVE_CARET', direction, extend }, 'move caret from image');
            }
            return plan.consume ? 'consumed' : 'continue';
        }
    }
}

/** Issue #789 — the `SET_SELECTION` over exactly the picture's sentinel: a
 *  pasted picture REPLACES a selection like this, where `INSERT_IMAGE` goes
 *  behind a selected picture. */
export function pictureSelection(img: Pick<KeyedImage, 'path' | 'at'>): Command {
    const start: LogicalPos = { path: img.path, offset: img.at };
    const end: LogicalPos = { path: img.path, offset: img.at + SENTINEL_LEN };
    return { type: 'SET_SELECTION', range: { start, end }, caret: end };
}
