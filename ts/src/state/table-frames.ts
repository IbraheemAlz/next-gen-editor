/* Issue #1175 — the tables of the pages, for the pointer.
 *
 * Asked once per page and layout, when the pointer moves over the page: never
 * for each move, and never behind a key while the pointer only rests there. */
import type { Event, TableFrame } from '@nge/core';
import {
    ORIGINAL_VIEW_ADMITS,
    commandMeta,
    protectionAdmits,
} from '@nge/core/command-meta';
import type { EngineClient } from '../engine/engine-client';

type Frames = readonly TableFrame[];
type Selection = Extract<Event, { type: 'SELECTION_CHANGED' }>;

/** Whether the lines of a table stay where they are: in a protected document,
 *  and where the page shows the text as it was before its changes. */
const linesFixed = (ev: Selection): boolean =>
    !protectionAdmits(ev.protection, 'MOVE_TABLE_LINE', ev.editing_story !== undefined) ||
    (ev.markup_view === 'ORIGINAL' &&
        !ORIGINAL_VIEW_ADMITS.includes(commandMeta('MOVE_TABLE_LINE').protection));

export class TableFrames {
    /** Counts what may have moved a table: every paint. */
    private layout = 0;
    /** Counts what may have made it another one (an edit, another size,
     *  another text): what a command says of it would be wrong. */
    private state = 0;
    private seen = '';
    /** No line of a table can be dragged now. */
    fixed = false;
    private readonly pages = new Map<number, { layout: number; state: number; frames: Frames }>();
    private readonly asking = new Set<number>();

    constructor(private readonly ask: (page: number) => Promise<Frames>) {}

    /** What the engine said: whether the answers it gave still hold. */
    event(ev: Event): void {
        if (ev.type === 'SELECTION_CHANGED') {
            this.fixed = linesFixed(ev);
            const story = ev.editing_story;
            const now = [ev.document_revision, ev.zoom, story?.area, story?.rid, story?.page].join();
            if (now === this.seen) return;
            this.seen = now;
        } else if (ev.type === 'PAINTED') {
            this.layout += 1;
            return;
        } else if (ev.type !== 'DOCUMENT_LOADED' && ev.type !== 'RECOVERED') {
            return;
        }
        this.state += 1;
        this.layout += 1;
    }

    /** The tables on `page`, as far as they are known. Out of date, they are
     *  asked for again, and `answered` gets the answer. */
    on(page: number, answered?: (frames: Frames) => void): Frames {
        /* Nothing stands anywhere before the first paint. */
        if (this.layout === 0) return [];
        const known = this.pages.get(page);
        if (known?.layout !== this.layout && !this.asking.has(page)) {
            const { layout, state } = this;
            this.asking.add(page);
            void this.ask(page)
                .then(
                    (frames) => {
                        this.pages.set(page, { layout, state, frames });
                        if (state === this.state) answered?.(frames);
                    },
                    (e: unknown) => console.error('getTableFrames failed', e),
                )
                .finally(() => this.asking.delete(page));
        }
        return known?.state === this.state ? known.frames : [];
    }
}

const ofClient = new WeakMap<EngineClient, TableFrames>();

/** The one of `client`: every page of the document asks the same. */
export function tableFramesOf(client: EngineClient): TableFrames {
    const there = ofClient.get(client);
    if (there) return there;
    const frames = new TableFrames(async (page) => {
        const evt = await client.dispatch({ type: 'GET_TABLE_FRAMES', page });
        return evt.type === 'TABLE_FRAMES' ? evt.tables : [];
    });
    client.subscribe((ev) => frames.event(ev));
    ofClient.set(client, frames);
    return frames;
}
