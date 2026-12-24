/* Issue #1024 — the picture, shape, chart or line that is selected.
 *
 * The ENGINE knows it (`SelectionKind` `OBJECT`), so a button, a key, a copy or
 * a link has nothing to hand over: what is put in goes behind it, everything
 * else is about it. The page only shows it. It shows a click at once, and takes
 * the handles away as soon as a command is on its way that moves the
 * selection. The answer to an older command then says nothing about what is on
 * the page, so the engine's word counts again once it has answered them all.
 *
 * No DOM and no signals: `engine-store.ts` draws what `show` is told. */
import { commandMeta } from '@nge/core/command-meta';
import type { CommandObserver } from '../engine/engine-client';
import type { BlockPath, Command, Event } from '../engine/types';
import type { ActiveStory } from '../input/image-keys';

export interface SelectedObject {
    /** `path` is rooted in `story` (`undefined`: the body). */
    path: BlockPath;
    at: number;
    story: ActiveStory | undefined;
    /** Its paragraph runs right to left. */
    rtl: boolean;
    /** Selected only because it was just put in (issue #789): a paste goes
     *  behind it instead of replacing it. */
    inserted: boolean;
}

/** What the page shows: the handles of an object, the caret or the selected
 *  text, or neither while a command that left an object is not answered (the
 *  caret would stand where it was before, issue #506). */
export type ShownSelection = SelectedObject | 'text' | 'waiting';

/** The object a selection event says is selected. */
function objectOf(evt: Extract<Event, { type: 'SELECTION_CHANGED' }>): SelectedObject | null {
    if (evt.selection_kind.kind !== 'OBJECT') return null;
    const story = evt.editing_story;
    return {
        path: evt.range.start.path,
        at: evt.range.start.offset,
        story: story && { area: story.area, rid: story.rid },
        rtl: evt.paragraph_direction === 'Rtl',
        inserted: evt.selection_kind.inserted === true,
    };
}

/** Whether `cmd` moves the selection to where the page can tell. Where an Undo
 *  goes back to, only the engine knows. */
const movesSelection = (cmd: Command): boolean =>
    commandMeta(cmd.type).moves_selection && cmd.type !== 'UNDO' && cmd.type !== 'REDO';

export class ObjectSelection implements CommandObserver {
    /** The engine's last word. */
    private engine: SelectedObject | null = null;
    private shown: ShownSelection = 'text';
    /** Posted, shown already, not answered. */
    private readonly ahead = new Set<Command>();
    /** The one of them that left the object. */
    private leaving: Command | undefined;
    /** The page may have to show something else. */
    private due = false;

    /** `listed`: the list of pictures is the one of `what`, so an object it
     *  does not have has no handles. */
    constructor(private readonly show: (what: ShownSelection, listed: boolean) => void) {}

    posted(cmd: Command): void {
        if (!movesSelection(cmd)) return;
        this.ahead.add(cmd);
        if (cmd.type === 'SELECT_OBJECT') {
            const { path, at, story_area: area, story_rid: rid = '' } = cmd;
            const story = area && { area, rid };
            this.set({ path, at, story, rtl: false, inserted: false });
        } else if (typeof this.shown === 'object') {
            this.leaving = cmd;
            this.set('waiting');
        }
    }

    answered(cmd: Command, evt: Event | undefined): void {
        if (!this.ahead.delete(cmd)) return;
        if (this.leaving === cmd) this.leaving = undefined;
        this.due = true;
        if (!evt) this.settle();
    }

    /** Every event, the replies among them behind their `answered`. */
    event(evt: Event): void {
        switch (evt.type) {
            case 'SELECTION_CHANGED':
                this.engine = objectOf(evt);
                this.due = true;
                break;
            case 'RECOVERED':
                this.ahead.clear();
                this.leaving = undefined;
                this.engine = null;
                this.due = true;
                break;
            case 'COMPOSITION_UPDATED':
            case 'DOCUMENT_LOADED':
                this.engine = null;
                this.due = true;
                break;
        }
        if (this.due) this.settle();
    }

    /** A new list of pictures arrived. */
    listed(): void {
        if (this.ahead.size === 0) this.show(this.shown, true);
    }

    private settle(): void {
        this.due = false;
        if (this.ahead.size === 0) this.set(this.engine ?? 'text');
        else if (this.shown === 'waiting' && !this.leaving) this.set('text');
    }

    private set(what: ShownSelection): void {
        this.shown = what;
        this.show(what, false);
    }
}
