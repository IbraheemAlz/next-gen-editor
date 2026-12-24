/* Issues #554 / #506 / #789 — the keyboard with a picture OBJECT-selected.
 *
 * A click on a picture selects it shell-side (`selectImageByPoint`, resize
 * handles, no caret — the engine's caret stays wherever it was). Object
 * selection REPLACES the caret, so until now every key fell through to that
 * stale caret: Delete / Backspace did nothing to the picture, and an arrow
 * walked from wherever the caret happened to be (the line above the picture
 * landed in the table above it).
 *
 * The rule (clean-room memo `onlyoffice-cursor-memo.md` §9, plus the
 * "collapse" rule of §3):
 *
 *   - Delete / Backspace remove the picture (ONE undoable edit) and leave
 *     the caret where it stood.
 *   - Left / Right collapse the object selection to a caret at the
 *     picture's visual left / right edge and stop; Up / Down put the caret
 *     before / after the picture and then apply the motion, so the walk
 *     starts in the picture's own line. Shift extends from there.
 *   - Issue #780 — a typing key (a character, space, an IME / dead key) and
 *     Enter leave the object selection with the caret just AFTER the
 *     picture (`at + 3`, in the story that owns it) and the key then does
 *     its normal job: the character is inserted behind the picture, the
 *     picture is kept, and Enter breaks the paragraph behind it (the
 *     picture stays on its line, the text after it moves down). That is
 *     what Word for the web does (verified live, oracle epic #733 K1-K3);
 *     the clean-room memo's "typing leaves the selection before the
 *     anchor" (§9, an OnlyOffice observation) lost to it. The same rule
 *     makes Insert Picture leave the caret behind the new picture: the
 *     inserted picture is object-selected and the engine's caret already
 *     sits past its sentinel, so the first keystroke continues from there.
 *     "After" is the LOGICAL end (`at + 3`) whatever the paragraph
 *     direction; the arrows below are the visual ones.
 *   - Issue #789 (Word for the web, measured 2026-12-24) — Tab / Shift+Tab
 *     select the next / previous picture of the same story in document
 *     order and insert nothing; with no further picture the selection
 *     stays (`adjacentPicture`). PageUp / PageDown keep the picture
 *     selected and scroll the view by a page. Ctrl/Cmd+V and
 *     Ctrl/Cmd+Shift+V keep it selected too and let the paste run: the
 *     paste REPLACES the picture, one undo step (`HiddenInput` puts the
 *     sentinel in the engine's selection right before the command that
 *     inserts; nothing to paste = nothing happens), and Ctrl+Z shows the
 *     picture selected again. A picture that is selected only because it
 *     was just put in is not replaced: the paste goes in behind it, where
 *     Word's caret is after an insert (K1), so two screenshots pasted in a
 *     row are two pictures (`pasteOver`).
 *   - Escape and Home / End leave the selection with the caret just BEFORE
 *     the anchor and go on (Escape stops there): the start / end of the
 *     picture's line, as in Word.
 *   - Issue #853 — the arrows move a FLOATING picture, which has no place
 *     between two letters: a step of the drawing grid, with Ctrl/Cmd one
 *     pixel. With Shift they extend a text selection as above.
 *   - Issue #506 — Ctrl/Cmd+C and Ctrl/Cmd+X keep the object selection
 *     and let the native copy / cut event run; its handler puts the
 *     picture's sentinel in the engine's selection first
 *     (`pictureSelection`), so the clipboard gets the picture, never the
 *     stale text selection (a cut drops the object selection once the
 *     picture is gone).
 *   - Chords the picture does not own (Ctrl+F, F-keys, Alt+…) just drop the
 *     selection. Undo and redo never get here: they keep the picture selected
 *     while they are about it (`HiddenInput`, `leavesPicture`).
 *
 * Pure planning lives here (`planImageKey`, unit-tested without a DOM); the
 * dispatching is `runImageKey`. Positions: a picture is the 3-byte `U+FFFC`
 * sentinel at byte offset `at` of its paragraph; "before" is `at`, "after"
 * is `at + 3`. In an RTL paragraph the byte order is the reverse of the
 * visual one, so "visual left" is `after` there (`ImageRect.rtl`). */
import { shortcutChord, shortcutCode } from '@nge/core';
import type {
    BlockPath,
    Command,
    Event,
    HeaderFooterArea,
    LogicalPos,
    LogicalRange,
    MoveDirection,
    TextBoxHop,
} from '../engine/types';

/** UTF-8 length of the `U+FFFC` object-replacement sentinel. */
export const SENTINEL_LEN = 3;

/** The slice of a key event the planner reads. */
export interface KeyInfo {
    key: string;
    /** `KeyboardEvent.code` (the physical key): the Ctrl/Cmd chords. */
    code?: string;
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
     *  picture of the part being edited (`path` rooted in it), `'Footnote'` /
     *  `'Endnote'` for one of the note being edited (issue #853), `'TextBox'`
     *  for a text-box picture, absent for a body picture. */
    storyArea?: HeaderFooterArea | undefined;
    /** The picture's paragraph runs right-to-left (`ImageRect.rtl`). */
    rtl: boolean;
    /** It stands on the page, not in the line of text. */
    floating?: boolean;
}

/** Which story the engine's caret is in right now. */
export interface ActiveStory {
    /** `BridgeStoryRef.area` (`'TextBox'`, a header / footer area, …) —
     *  absent for the body. */
    area: string;
    rid: string;
}

/** The picture fields that say which story it belongs to. */
export type ImageStoryFields = Pick<KeyedImage, 'story' | 'storyRid' | 'storyArea'>;

const isBandArea = (area: string | undefined): boolean => area === 'Header' || area === 'Footer';

/** The story a picture's positions are rooted in, as `ActiveStory`
 *  (`undefined` = the body). Issue #573 — a header / footer picture's is
 *  the part it belongs to, a note's (issue #853) that note. */
export function storyOfImage(img: ImageStoryFields): ActiveStory | undefined {
    const area = img.storyArea;
    if (area !== undefined && area !== 'TextBox') return { area, rid: img.storyRid };
    return img.story.length === 0 ? undefined : { area: 'TextBox', rid: img.storyRid };
}

/** Issue #573 — whether a click may select `img` while `active` is the
 *  story being edited (clean-room memo §2: only the active story's drawing
 *  layer is hit-tested). A header / footer picture only while its own part
 *  is edited, and while a part is edited only its pictures; any other from
 *  the body, a text box or a note (issue #506: the click enters the
 *  picture's story). */
export function pictureHittable(img: ImageStoryFields, active?: ActiveStory): boolean {
    if (isBandArea(img.storyArea) || isBandArea(active?.area)) return storyMatches(img, active);
    return true;
}

export type ImageEdge = 'before' | 'after';

export type ImageKeyPlan =
    /** A bare modifier press: nothing happens, the selection stays. */
    | { kind: 'ignore' }
    /** Not the picture's key: drop the selection, nothing else. */
    | { kind: 'keep' }
    /** Remove the picture. */
    | { kind: 'delete' }
    /** Issues #506 / #789 — keep the object selection; the `copy` / `cut` /
     *  `paste` that follows acts on the picture. */
    | { kind: 'clipboard' }
    /** Issue #789 — select the next / previous picture of the story. */
    | { kind: 'step'; forward: boolean }
    /** Issue #789 — scroll the view by a page, the picture stays selected. */
    | { kind: 'scroll'; forward: boolean }
    /** Issue #853 — move the floating picture by `dx` / `dy` steps (one of
     *  them is 0), `fine` ones with Ctrl/Cmd; it stays selected. */
    | { kind: 'nudge'; dx: -1 | 0 | 1; dy: -1 | 0 | 1; fine: boolean }
    /** Put the caret at `edge` of the picture, optionally apply a motion,
     *  and either consume the key (`consume`) or let it go on. */
    | {
          kind: 'caret';
          edge: ImageEdge;
          motion?: { direction: MoveDirection; extend: boolean };
          consume: boolean;
      };

const MODIFIER_KEYS = new Set(['Shift', 'Control', 'Alt', 'Meta', 'AltGraph', 'CapsLock']);

/** `true` for a key that is only a modifier (it must not drop the
 *  selection: Shift-in-preparation of Shift+Click, Ctrl before Ctrl+C). */
export const isModifierOnly = (key: string): boolean => MODIFIER_KEYS.has(key);

/** Issue #780 — `true` for a key that types text: one character (any
 *  Unicode scalar, a space included), or the placeholders a browser reports
 *  for an input method / dead-key / virtual-keyboard keystroke whose
 *  character arrives in `beforeinput` / the composition events
 *  (`Process`, `Dead`, `Unidentified`). Named keys (`Tab`, `Home`, `F1`,
 *  ...) are longer than one scalar. */
export const isTextKey = (key: string): boolean =>
    key === 'Process' || key === 'Dead' || key === 'Unidentified' || Array.from(key).length === 1;

/** What a key does while `img` is object-selected. */
export function planImageKey(k: KeyInfo, img: Pick<KeyedImage, 'rtl' | 'floating'>): ImageKeyPlan {
    if (isModifierOnly(k.key)) return { kind: 'ignore' };
    /* AltGr is Ctrl+Alt on Windows and types a character (issue #678). */
    const chord = shortcutChord(k) === 'ctrl';
    const alt = k.altKey && !k.ctrlKey;

    if (k.key === 'Delete' || k.key === 'Backspace') {
        return alt ? { kind: 'keep' } : { kind: 'delete' };
    }

    const horizontal = k.key === 'ArrowLeft' || k.key === 'ArrowRight';
    const vertical = k.key === 'ArrowUp' || k.key === 'ArrowDown';
    if (horizontal || vertical) {
        if (alt) return { kind: 'keep' };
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

    /* Issue #789 — a paste (Ctrl+Shift+V: unformatted) replaces the
       picture; the native `paste` event, or the Ctrl+Shift+V branch, follows
       this keydown. */
    const code = shortcutCode(k);
    if (chord && code === 'KeyV') return { kind: 'clipboard' };

    /* Issue #506 — copy / cut the picture itself (Ctrl+Shift+C / X are
       other commands in Word: copy formatting, ...). */
    if (chord && !k.shiftKey && (code === 'KeyC' || code === 'KeyX')) {
        return { kind: 'clipboard' };
    }

    /* Other Ctrl/Cmd chords (undo, bold, …) and function keys act on the
       document, not on the object. */
    if (chord || alt || /^F\d{1,2}$/.test(k.key)) return { kind: 'keep' };

    /* Issue #780 — typing and Enter act AFTER the picture (Word for the
       web): the caret goes behind the sentinel and the key does its normal
       job from there, so the picture is kept and never replaced. */
    if (k.key === 'Enter' || isTextKey(k.key)) {
        return { kind: 'caret', edge: 'after', consume: false };
    }

    if (k.key === 'Tab') return { kind: 'step', forward: !k.shiftKey };
    /* Shift+PageUp / PageDown extend a text selection: they start from the
       picture's anchor, like Home / End below. */
    if (!k.shiftKey && (k.key === 'PageUp' || k.key === 'PageDown')) {
        return { kind: 'scroll', forward: k.key === 'PageDown' };
    }

    /* Home / End, ...: leave the object selection, caret before the anchor,
       and let the key do its normal job from there. */
    return { kind: 'caret', edge: 'before', consume: false };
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

/** What the caller does with the key event. */
export type ImageKeyOutcome = 'consumed' | 'continue';

/** `runImageKey`'s answer. */
export interface ImageKeyResult {
    /** `'consumed'`: `preventDefault` and stop; `'continue'`: the key goes
     *  on. */
    outcome: ImageKeyOutcome;
    /** Issue #506 — the object selection stays (copy / cut); otherwise the
     *  caller leaves it. */
    keepObject: boolean;
    /** Issue #506 — settles once the engine answered the last command the
     *  key posted (the caret it places): the caller keeps the caret overlay
     *  hidden until then. Absent when the key posted nothing. */
    settled?: Promise<unknown>;
}

/** The slice of `EngineClient` the runner needs. */
export interface ImageKeyClient {
    dispatch(cmd: Command): Promise<Event>;
}

/** What a key does on the page, not in the text: to the view and the
 *  shell-side object selection (issue #789), to the picture's place. */
export interface PictureView {
    /** Select the next / previous picture (`adjacentPicture`). */
    step(forward: boolean): void;
    /** Scroll the view by a page. */
    scrollPage(forward: boolean): void;
    /** Issue #853 — move the selected floating picture (`ImageKeyPlan`). */
    nudge(dx: number, dy: number, fine: boolean): void;
}

const NO_VIEW: PictureView = { step: () => {}, scrollPage: () => {}, nudge: () => {} };

/** Carry out `planImageKey`'s plan. Synchronous up to the commands it
 *  posts (they enter the worker queue in key order, ahead of any later
 *  `beforeinput` or `copy` / `cut` event); `outcome` says whether the
 *  caller should `preventDefault` and stop or let the key go on, and
 *  `keepObject` whether the object selection survives the key. */
export function runImageKey(
    plan: ImageKeyPlan,
    img: KeyedImage,
    client: ImageKeyClient,
    active: ActiveStory | undefined,
    onError: (what: string, e: unknown) => void = () => {},
    view: PictureView = NO_VIEW,
): ImageKeyResult {
    const fail = (what: string) => (e: unknown) => onError(what, e);
    const leave = (outcome: ImageKeyOutcome, settled?: Promise<unknown>): ImageKeyResult =>
        settled ? { outcome, keepObject: false, settled } : { outcome, keepObject: false };
    switch (plan.kind) {
        case 'ignore':
            return { outcome: 'continue', keepObject: true };
        case 'keep':
            return leave('continue');
        case 'clipboard':
            /* The copy / cut / paste handler selects the sentinel (it also
               runs for one that did not come from the keyboard). */
            return { outcome: 'continue', keepObject: true };
        case 'step':
            view.step(plan.forward);
            return { outcome: 'consumed', keepObject: true };
        case 'scroll':
            view.scrollPage(plan.forward);
            return { outcome: 'consumed', keepObject: true };
        case 'nudge':
            view.nudge(plan.dx, plan.dy, plan.fine);
            return { outcome: 'consumed', keepObject: true };
        case 'delete': {
            /* A text-box picture selected from outside its box cannot be
               addressed (positions are story-rooted). The key is swallowed
               rather than continued: a continued Delete / Backspace would
               delete a character at the engine's stale caret. */
            if (!storyMatches(img, active)) return leave('consumed');
            if (storyOfImage(img) === undefined) {
                /* ONE command: one undo entry, caret left at the anchor. */
                const settled = client.dispatch({
                    type: 'DELETE_RANGE',
                    range: {
                        start: { path: img.path, offset: img.at },
                        end: { path: img.path, offset: img.at + SENTINEL_LEN },
                    },
                });
                settled.catch(fail('delete image'));
                return leave('consumed', settled);
            }
            /* `DeleteRange` is body-only: select the sentinel in the story
               (a text box, or the header / footer being edited: #573) and
               delete the selection, but only once the engine confirms it
               selected exactly the picture IN ITS STORY (a stale address, or
               a press that did not enter the box, must never turn into a
               delete at the old caret). */
            const settled = (async () => {
                const sel = await client.dispatch(pictureSelection(img));
                if (selectsPicture(sel, img)) {
                    await client.dispatch({ type: 'DELETE_AT_CARET', forward: false, by_word: false });
                }
            })();
            settled.catch(fail('delete story image'));
            return leave('consumed', settled);
        }
        case 'caret': {
            if (!storyMatches(img, active)) return leave('continue');
            let settled = client.dispatch(caretAtEdge(img, plan.edge));
            settled.catch(fail('place caret at image'));
            if (plan.motion) {
                settled = client.dispatch({
                    type: 'MOVE_CARET',
                    direction: plan.motion.direction,
                    extend: plan.motion.extend,
                });
                settled.catch(fail('move caret from image'));
            }
            return leave(plan.consume ? 'consumed' : 'continue', settled);
        }
    }
}

/** The `SET_SELECTION` that selects exactly the picture's sentinel (in the
 *  story its path is rooted in, which must be the active one). Issue #506 —
 *  also what copy / cut of an object-selected picture put on the clipboard,
 *  and what a paste over it replaces (#789). */
export function pictureSelection(img: Pick<KeyedImage, 'path' | 'at'>): Command {
    const start: LogicalPos = { path: img.path, offset: img.at };
    const end: LogicalPos = { path: img.path, offset: img.at + SENTINEL_LEN };
    return { type: 'SET_SELECTION', range: { start, end }, caret: end };
}

/** Issue #789 — what a paste replaces while `img` is object-selected: the
 *  command that selects it and where it starts. `undefined` for a picture that
 *  is selected only because it was just put in (`inserted`): it stays, and the
 *  paste goes to the engine's caret, right behind it. */
export function pasteOver(
    img: Pick<KeyedImage, 'path' | 'at'>,
    inserted: boolean,
): { select: Command; at: LogicalPos } | undefined {
    if (inserted) return undefined;
    return { select: pictureSelection(img), at: { path: img.path, offset: img.at } };
}

const pathKey = (path: BlockPath): string =>
    path.steps.map((s) => (s.kind === 'BLOCK' ? `${s.idx}` : `${s.row}:${s.col}`)).join('/');

/** Whether the reply to `cmd` took the caret away from the selected picture,
 *  so its object selection is over: the page, place or match the user went
 *  to, a comment's text, a step undone somewhere else. A picture left
 *  selected hides that caret and takes the next key. Its own selection (copy,
 *  the link dialog, the formatting keys) keeps it, and so does undoing what
 *  was done to it, which moves no caret (`before`: the selection until now). */
export function leavesPicture(
    cmd: Command,
    evt: Event,
    img: Pick<KeyedImage, 'path' | 'at'>,
    before: LogicalRange,
): boolean {
    if (evt.type !== 'SELECTION_CHANGED') return false;
    switch (cmd.type) {
        case 'GO_TO_MATCH':
        case 'GO_TO_PAGE':
        case 'GO_TO_PLACE':
        /* Issue #866 - what these put in stands at the caret they leave. */
        case 'INSERT_CAPTION':
        case 'INSERT_TABLE_OF_FIGURES':
        case 'INSERT_REFERENCE':
        /* Issue #862 - a value chosen in a control's popup: the control is
           selected. */
        case 'SET_CONTROL_VALUE':
            return true;
        case 'SET_SELECTION': {
            const { start, end } = cmd.range;
            const is = (pos: LogicalPos, offset: number): boolean =>
                pos.offset === offset && pathKey(pos.path) === pathKey(img.path);
            /* A caret is a key's own way out of a picture (`caretAtEdge`); it
               can be answered after the next picture was clicked. */
            const caret = JSON.stringify(start) === JSON.stringify(end);
            return !caret && !(is(start, img.at) && is(end, img.at + SENTINEL_LEN));
        }
        case 'UNDO':
        case 'REDO':
            return JSON.stringify(evt.range) !== JSON.stringify(before);
        default:
            return false;
    }
}

/** Whether the engine's reply to `pictureSelection(img)` selected exactly
 *  that picture, in its own story — the gate before anything deletes the
 *  selection (a stale address, or a click that did not enter the picture's
 *  box, must never turn into a delete of whatever got selected instead). */
export function selectsPicture(
    evt: Event,
    img: Pick<KeyedImage, 'at' | 'story' | 'storyRid' | 'storyArea'>,
): boolean {
    if (evt.type !== 'SELECTION_CHANGED') return false;
    const story = evt.editing_story;
    const inStory = storyMatches(img, story && { area: story.area, rid: story.rid });
    return (
        inStory &&
        evt.range.start.offset === img.at &&
        evt.range.end.offset === img.at + SENTINEL_LEN
    );
}
