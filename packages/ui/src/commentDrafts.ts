/**
 * commentDrafts — what is being written in the comment boxes (issue #1164):
 * the new comment, an answer to each comment, and a correction of each (issue
 * #1420). One store per engine, so the
 * words outlive their box: a click into the document, a closed column, an undo
 * that takes the comment away for a moment, an engine that has to restart. They
 * go when the document has taken them, on Cancel, and with their document.
 */
import { createStore, reconcile } from 'solid-js/store';
import type { CommentSnapshot, EngineHandle, Event, LogicalRange } from '@nge/core';

/** The box of the new comment. */
export const NEW_COMMENT = 'new';

/** The box of an answer to `c`. */
export const answerTo = (c: Pick<CommentSnapshot, 'id'>): string => `answer:${c.id}`;

/** The box that corrects `c`. */
export const correctionOf = (c: Pick<CommentSnapshot, 'id'>): string => `edit:${c.id}`;

type Comment = Pick<CommentSnapshot, 'id' | 'author' | 'date' | 'text'>;

/** Whether a number still names the comment it did. When a comment is undone
 *  the next one written gets its number; an edit changes the text of a comment
 *  and a recovery that writes it again its date, neither changes both. */
const isSame = (before: Comment, now: Comment): boolean =>
    before.author === now.author && (before.date === now.date || before.text === now.text);

/** What the new comment is about. */
export interface DraftPlace {
    readonly range: LogicalRange;
    /** The document's text it is a place in (`documentRevision()`). */
    readonly revision: number;
}

export interface CommentDrafts {
    /** The words in a box, `undefined` while nobody has opened it. */
    words(box: string): string | undefined;
    write(box: string, words: string): void;
    /** Sent, or cancelled. */
    drop(box: string): void;
    /** What the document holds now: an answer to a comment whose number names
     *  another one goes, and so does its correction. */
    listed(comments: readonly Comment[]): void;
    /** Where the new comment was begun. */
    place: DraftPlace | undefined;
}

type Source = Pick<EngineHandle, 'subscribe' | 'onRecovery'>;

const stores = new WeakMap<Source, CommentDrafts>();

export function commentDraftsFor(engine: Source): CommentDrafts {
    const existing = stores.get(engine);
    if (existing) return existing;
    const [boxes, setBoxes] = createStore<Record<string, string | undefined>>({});
    const known = new Map<number, Comment>();
    const drafts: CommentDrafts = {
        words: (box) => boxes[box],
        write: (box, words) => setBoxes(box, words),
        drop(box) {
            setBoxes(box, undefined);
            if (box === NEW_COMMENT) drafts.place = undefined;
        },
        listed(comments) {
            for (const { id, author, date, text } of comments) {
                const now = { id, author, date, text };
                const before = known.get(id);
                if (before !== undefined && !isSame(before, now)) {
                    drafts.drop(answerTo(now));
                    drafts.drop(correctionOf(now));
                }
                known.set(id, now);
            }
        },
        place: undefined,
    };
    const forget = () => {
        setBoxes(reconcile({}));
        known.clear();
        drafts.place = undefined;
    };
    engine.subscribe((evt) => {
        if (evt.type === 'DOCUMENT_LOADED' || evt.type === 'DOCUMENT_CLOSED') forget();
    });
    /* A crash brings the same document back; this one is another. */
    engine.onRecovery?.((report) => {
        if (report.cause === 'session-restore') forget();
    });
    stores.set(engine, drafts);
    return drafts;
}

const isCaret = (range: LogicalRange): boolean =>
    JSON.stringify(range.start) === JSON.stringify(range.end);

/** The box of a begun comment opens again: the text to select, so that the
 *  comment is about what it was begun on. `undefined` leaves the selection as
 *  it is: other text is selected now, or the document was edited since and the
 *  place may be another one. */
export function placeAgain(
    begun: DraftPlace | undefined,
    selected: LogicalRange | undefined,
    revision: number,
): LogicalRange | undefined {
    if (begun === undefined || begun.revision !== revision) return undefined;
    return selected === undefined || isCaret(selected) ? begun.range : undefined;
}

/** The answer to a command, `undefined` when the engine stopped before it gave
 *  one. */
export const answerOf = (reply: Promise<Event>): Promise<Event | undefined> =>
    reply.catch(() => undefined);
