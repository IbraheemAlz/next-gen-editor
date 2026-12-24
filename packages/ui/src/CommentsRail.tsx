/**
 * CommentsRail — callout column listing every `<w:comment>` the
 * engine has parsed from the loaded `.docx`.
 *
 * Consumes `engine.commentsSnapshot()` through `documentRows.ts`, as the
 * TrackChangesSidebar does its own: another document empties the rail at once.
 *
 * Resolve / Delete / Reply are all wired end-to-end. Resolve and
 * Delete dispatch `Command::ResolveComment` / `Command::DeleteComment`
 * (delete cascades over the whole reply thread engine-side). Reply
 * (issue #27, closed by this change) dispatches
 * `Command::ReplyToComment` — the engine anchors the reply on the
 * parent's range, mints the id, and the thread round-trips through
 * `word/commentsExtended.xml` `<w15:commentEx w15:paraIdParent>`.
 * The rail groups snapshot rows into threads on `parent_id`
 * (top-level = `parent_id` undefined/null) and renders replies
 * indented inside the parent card, ordered by id.
 *
 * Issue #254 — threads are listed in DOCUMENT order of their anchors
 * (full `start_path`s: a comment inside a table cell sorts at its cell,
 * not under the cell paragraph's index read as a top-level block), and a
 * card's location button puts the caret in front of the commented text
 * through the same path (`SET_SELECTION`), then asks the host to reveal it
 * (`onNavigate`). Typing before an anchor moves it: the rail asks again when
 * the keys pause, and before it goes there.
 *
 * Issue #387 — the active thread is the shared comment focus
 * (`commentFocusFor`): clicking a comment's on-canvas highlight
 * (`CommentHighlights`) selects its card here and scrolls it into view;
 * "Go to comment" sets the same focus, which emphasizes the highlight.
 *
 * Issue #1164 — an answer that is being written is kept outside the rail
 * (`commentDrafts`): only the document that has taken it, Cancel and another
 * document end it.
 */
import {
    createEffect,
    createMemo,
    For,
    Show,
    onCleanup,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    useEngine,
    type BlockPath,
    type CommentSnapshot,
    type LogicalPos,
    type LogicalRange,
} from '@nge/core';
import { holdPlace } from './cardFocus';
import { answerOf, answerTo, commentDraftsFor } from './commentDrafts';
import { commentFocusFor } from './commentFocus';
import { CommentText, createCommentEdit } from './CommentText';
import { createDocumentRows, createKeptList, createRowsInFlight } from './documentRows';
import { Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import { reviewDate } from './reviewDate';
import { authorName, signature } from './reviewer';
import { reviewPaneFor } from './reviewPane';
import { activeCommentId, comparePos } from './commentConnector';
import './CommentsRail.css';

export interface CommentsRailProps {
    title?: string;
    /** Who signs the replies written in the rail, for a host that knows its
     *  user; else the name the user gave (`reviewer`, issue #1169). */
    defaultAuthor?: string;
    /** Issue #254 — called once a card has put the caret in front of its
     *  commented text; the host scrolls it into view (the rail does not
     *  own the viewport). */
    onNavigate?: (comment: CommentSnapshot) => void;
}

/** One top-level comment plus its replies (ordered by id). */
interface CommentThread {
    /** The root's. */
    readonly id: number;
    root: CommentSnapshot;
    replies: CommentSnapshot[];
}

function fmtDate(iso: string): string {
    return reviewDate(iso, { month: 'short', day: 'numeric', year: 'numeric' });
}

function authorInitials(author: string): string {
    if (!author) return '?';
    const parts = authorName(author).trim().split(/\s+/).slice(0, 2);
    return parts.map((p) => p[0]?.toUpperCase() ?? '').join('') || '?';
}

/** Issue #254 — the anchored range of a row: its full paths when the
 *  engine reports them, else the flat index read as a top-level block
 *  (implementations that pre-date the paths). */
function anchorOf(c: CommentSnapshot): LogicalRange {
    const pos = (path: BlockPath | undefined, block: number, offset: number): LogicalPos => ({
        path: path ?? { steps: [{ kind: 'BLOCK', idx: block }] },
        offset,
    });
    return {
        start: pos(c.start_path, c.start_block, c.start_offset),
        end: pos(c.end_path, c.end_block, c.end_offset),
    };
}

/** Human-readable anchor position: `block 2 › cell 1,0 › block 0:6`. */
function describePos(p: LogicalPos): string {
    const steps = p.path.steps.map((s) =>
        s.kind === 'CELL' ? `cell ${s.row},${s.col}` : `block ${s.idx}`,
    );
    return `${steps.join(' › ')}:${p.offset}`;
}

/** Group flat snapshot rows into threads. Top-level rows key their
 *  own thread; replies attach to their thread root (walking
 *  `parent_id` transitively so replies-to-replies land in the same
 *  flat list, Word-style). A reply whose parent is missing from the
 *  snapshot is promoted to a top-level card rather than dropped. */
function groupThreads(rows: readonly CommentSnapshot[]): CommentThread[] {
    const byId = new Map<number, CommentSnapshot>(rows.map((c) => [c.id, c]));
    const rootOf = (c: CommentSnapshot): CommentSnapshot => {
        let cur = c;
        const seen = new Set<number>([c.id]);
        while (cur.parent_id != null) {
            const parent = byId.get(cur.parent_id);
            if (!parent || seen.has(parent.id)) break;
            seen.add(parent.id);
            cur = parent;
        }
        return cur;
    };
    const threads = new Map<number, CommentThread>();
    for (const c of rows) {
        if (c.parent_id == null) threads.set(c.id, { id: c.id, root: c, replies: [] });
    }
    for (const c of rows) {
        if (c.parent_id == null) continue;
        const root = rootOf(c);
        const t = threads.get(root.id);
        if (t) t.replies.push(c);
        else threads.set(c.id, { id: c.id, root: c, replies: [] });
    }
    for (const t of threads.values()) t.replies.sort((a, b) => a.id - b.id);
    /* Issue #254 — document order of the thread anchors. */
    return [...threads.values()].sort(
        (a, b) =>
            comparePos(anchorOf(a.root).start, anchorOf(b.root).start) ||
            a.root.id - b.root.id,
    );
}

export const CommentsRail: Component<CommentsRailProps> = (props) => {
    const engine = useEngine();
    const cmd = createEditorCommands();
    const editorState = createEditorState();
    /* Issue #449 - replying, resolving and deleting are comment-class
       commands: admitted by comments-only and tracked-changes protection,
       refused by read-only and forms. */
    const replyGate = protectionGate(editorState, 'replyToComment');
    const resolveGate = protectionGate(editorState, 'resolveComment');
    const deleteGate = protectionGate(editorState, 'deleteComment');
    /* Asked for behind a closed column too: the buttons of the Review tab and
       the highlight of the comment at the caret go by these places. */
    const { rows, error, refresh, stale } = createDocumentRows(engine, 'commentsSnapshot');
    const edit = createCommentEdit(editorState, refresh);
    const drafts = commentDraftsFor(engine);
    createEffect(() => drafts.listed(rows() ?? []));
    const answer = (c: CommentSnapshot) => drafts.words(answerTo(c));
    /* Issue #254 — the thread whose anchor the selection was moved to;
       issue #387 — shared with the on-canvas highlights. */
    const focus = commentFocusFor(engine);
    const activeId = focus.activeId;
    const setActiveId = focus.setActiveId;
    let listEl: HTMLUListElement | undefined;
    const threads = createKeptList(() => groupThreads(rows() ?? []));
    const places = createMemo(() =>
        threads().map((t) => ({ id: t.root.id, range: anchorOf(t.root) })),
    );
    /* Issue #465 - the caret drives the active card: the thread whose
       range holds the selection start (innermost wins). The shared focus
       follows it, so the card, the on-canvas highlight and the connector
       agree, and leaving the range clears all three. Comments stand in the
       body (#264): the places of an open header or note are its own. */
    const caretThreadId = createMemo(() =>
        activeCommentId(
            editorState.editingStory() === undefined ? editorState.selection() : undefined,
            places(),
        ),
    );
    createEffect(() => {
        setActiveId(caretThreadId());
    });
    /* Issue #387 — a highlight click (or "Go to comment") made a thread
       active: bring its card into the rail's view. */
    createEffect(() => {
        const id = activeId();
        if (id === null || !listEl) return;
        const card = listEl.querySelector<HTMLElement>(`[data-comment-id="${id}"]`);
        card?.scrollIntoView?.({ block: 'nearest' });
    });

    /* Issue #690 — a second press never reaches the engine as a delete of an
       id that no longer exists (a `NoSuchTarget` toast). */
    const deleting = createRowsInFlight<number>();
    const remove = async (id: number) => {
        const goOn = holdPlace(() => listEl);
        await deleting.run(id, async () => {
            await cmd.deleteComment(id);
            await refresh();
        });
        goOn();
    };
    const toggleResolved = async (c: CommentSnapshot) => {
        await cmd.resolveComment(c.id, !c.resolved);
        await refresh();
    };
    /* Issue #254 — the caret in front of the commented text, through its
     * full anchor path (a cell comment lands in its cell), then the host
     * reveals it. The text is not selected (issue #1165): the document has
     * the focus after a click on a card, and the next letter would replace
     * it. Its highlight says how far the comment reaches. */
    const goTo = async (id: number) => {
        /* The keys just before the click have moved it. Else at once: the next
           key belongs in front of the comment. */
        if (stale()) await refresh();
        const c = rows()?.find((row) => row.id === id);
        if (c === undefined) return;
        const { start } = anchorOf(c);
        /* Its paragraph first (issue #1282): that lays out the pages down to
           it, which `SET_SELECTION` does not, and leaves an open header. */
        void cmd.goToPlace({ type: 'HEADING', path: start.path });
        await cmd.setSelection({ start, end: start }, start);
        setActiveId(id);
        props.onNavigate?.(c);
    };
    /* Issue #863 — the buttons of the Review tab act on this list. */
    const pane = reviewPaneFor(engine);
    createEffect(() => pane.report('comments', rows()?.length ?? 0));
    focus.setList({
        threads: places,
        goTo: (id) => void goTo(id),
        remove: (id) => void remove(id),
        refresh: () => void refresh(),
    });
    onCleanup(() => focus.setList(undefined));

    const inCard = (id: number, selector: string) =>
        listEl?.querySelector<HTMLElement>(`[data-comment-id="${id}"] ${selector}`);
    /** Reply: the box with the answer begun there, or an empty one, which a
     *  second press closes. An empty one elsewhere closes, one with words in it
     *  stays in sight. */
    const openAnswer = (c: CommentSnapshot) => {
        const begun = answer(c);
        for (const { root } of threads()) {
            if (answer(root) === '') drafts.drop(answerTo(root));
        }
        if (begun === '') return;
        if (begun === undefined) drafts.write(answerTo(c), '');
        inCard(c.id, '.nge-cm__reply-textarea')?.focus();
    };
    /** The box goes; the focus that was in it goes to the button it hangs
     *  from. */
    const closeAnswer = (c: CommentSnapshot) => {
        const held = inCard(c.id, '.nge-cm__reply-draft')?.contains(document.activeElement);
        drafts.drop(answerTo(c));
        if (held) inCard(c.id, '.nge-cm__answer')?.focus();
    };
    const sending = createRowsInFlight<string>();
    const submitAnswer = (c: CommentSnapshot) => {
        const text = answer(c)?.trim() ?? '';
        if (text === '') return;
        void sending.run(answerTo(c), async () => {
            const reply = await answerOf(
                cmd.replyToComment(c.id, text, props.defaultAuthor ?? signature()),
            );
            /* Refused, or the engine stopped: the words stay in the box. */
            if (reply === undefined || reply.type === 'ERROR') return;
            closeAnswer(c);
            await refresh();
        });
    };

    onCleanup(
        engine.subscribe((evt) => {
            if (
                evt.type === 'DOCUMENT_LOADED' ||
                evt.type === 'DOCUMENT_CLOSED' ||
                evt.type === 'RECOVERED'
            ) {
                setActiveId(null);
            }
        }),
    );

    return (
        <aside class="nge-cm" aria-label={t('Comments')}>
            <header class="nge-cm__head">
                <h3 class="nge-cm__title">{props.title ?? t('Comments')}</h3>
                <span class="nge-cm__count">{rows()?.length}</span>
            </header>
            <Show when={error()}>
                <div class="nge-cm__error" role="alert">{error()}</div>
            </Show>
            <Show when={rows()?.length === 0}>
                <div class="nge-cm__empty">{t('No comments in this document.')}</div>
            </Show>
            <Show when={threads().length > 0}>
                <ul class="nge-cm__list" ref={(el) => (listEl = el)}>
                    <For each={threads()}>
                        {(thread) => (
                            <li
                                class={`nge-cm__card ${thread.root.resolved ? 'nge-cm__card--resolved' : ''} ${activeId() === thread.root.id ? 'nge-cm__card--active' : ''}`}
                                tabindex={-1}
                                aria-label={`${authorName(thread.root.author)}: ${thread.root.text}`}
                                data-nge-card
                                data-comment-id={thread.root.id}
                                data-anchor={describePos(anchorOf(thread.root).start)}
                                onClick={(e) => {
                                    /* Issue #465 - a click on the card itself
                                       selects its text and reveals it, like
                                       "Go to comment"; its controls keep
                                       their own behaviour, their icons (no
                                       `HTMLElement`) with them. */
                                    const el = e.target;
                                    if (
                                        el instanceof Element &&
                                        el.closest('button, textarea, input, a')
                                    )
                                        return;
                                    void goTo(thread.id);
                                }}
                                onKeyDown={(e) => {
                                    if (e.key !== 'Enter' || e.target !== e.currentTarget) return;
                                    e.preventDefault();
                                    void goTo(thread.id);
                                }}
                            >
                                <div class="nge-cm__card-head">
                                    <div
                                        class="nge-cm__avatar"
                                        aria-hidden="true"
                                        title={authorName(thread.root.author)}
                                    >
                                        {authorInitials(thread.root.author)}
                                    </div>
                                    <div class="nge-cm__byline">
                                        <span class="nge-cm__author">
                                            {authorName(thread.root.author)}
                                        </span>
                                        <time class="nge-cm__date">{fmtDate(thread.root.date)}</time>
                                    </div>
                                </div>
                                <CommentText comment={thread.root} edit={edit} />
                                <div class="nge-cm__loc">
                                    <button
                                        class="nge-cm__goto"
                                        type="button"
                                        aria-label={t('Go to comment')}
                                        title={t('Go to the commented text')}
                                        onClick={() => void goTo(thread.id)}
                                    >
                                        {t('Show in the document')}
                                    </button>
                                </div>
                                <Show when={thread.replies.length > 0}>
                                    <ul class="nge-cm__replies">
                                        <For each={thread.replies}>
                                            {(r) => (
                                                <li
                                                    class="nge-cm__reply"
                                                    data-comment-id={r.id}
                                                >
                                                    <div class="nge-cm__card-head">
                                                        <div
                                                            class="nge-cm__avatar nge-cm__avatar--reply"
                                                            aria-hidden="true"
                                                            title={authorName(r.author)}
                                                        >
                                                            {authorInitials(r.author)}
                                                        </div>
                                                        <div class="nge-cm__byline">
                                                            <span class="nge-cm__author">
                                                                {authorName(r.author)}
                                                            </span>
                                                            <time class="nge-cm__date">
                                                                {fmtDate(r.date)}
                                                            </time>
                                                        </div>
                                                    </div>
                                                    <CommentText comment={r} edit={edit} />
                                                </li>
                                            )}
                                        </For>
                                    </ul>
                                </Show>
                                <div class="nge-cm__actions">
                                    <button
                                        class="nge-btn nge-cm__action nge-cm__answer"
                                        type="button"
                                        aria-label={t('Reply to comment')}
                                        aria-expanded={answer(thread.root) !== undefined}
                                        disabled={replyGate.locked()}
                                        title={replyGate.title(t('Reply'))}
                                        onClick={() => openAnswer(thread.root)}
                                    >
                                        {t('Reply')}
                                    </button>
                                    <button
                                        class="nge-btn nge-cm__action"
                                        type="button"
                                        aria-label={t(thread.root.resolved ? 'Reopen comment' : 'Resolve comment')}
                                        disabled={resolveGate.locked()}
                                        title={resolveGate.title(t(thread.root.resolved ? 'Reopen' : 'Resolve'))}
                                        onClick={() => void toggleResolved(thread.root)}
                                    >
                                        {t(thread.root.resolved ? 'Reopen' : 'Resolve')}
                                    </button>
                                    <button
                                        class="nge-btn nge-cm__action nge-cm__action--danger"
                                        type="button"
                                        aria-label={t('Delete comment')}
                                        disabled={deleteGate.locked() || deleting.has(thread.root.id)}
                                        title={deleteGate.title(t('Delete comment (removes its replies too)'))}
                                        onClick={() => void remove(thread.root.id)}
                                    >
                                        <Icon name="comment-delete" size={16} />
                                        {t('Delete')}
                                    </button>
                                </div>
                                <Show when={answer(thread.root) !== undefined}>
                                    <div
                                        class="nge-cm__reply-draft"
                                        role="form"
                                        aria-label={t('Reply to comment')}
                                    >
                                        <textarea
                                            class="nge-cm__reply-textarea"
                                            dir={answer(thread.root) === '' ? undefined : 'auto'}
                                            placeholder={t('Reply…')}
                                            rows={2}
                                            readOnly={sending.has(answerTo(thread.root))}
                                            value={answer(thread.root) ?? ''}
                                            onInput={(e) =>
                                                drafts.write(
                                                    answerTo(thread.root),
                                                    e.currentTarget.value,
                                                )
                                            }
                                        />
                                        <div class="nge-cm__reply-draft-actions">
                                            <button
                                                class="nge-btn nge-cm__action"
                                                type="button"
                                                onClick={() => closeAnswer(thread.root)}
                                            >
                                                {t('Cancel')}
                                            </button>
                                            <button
                                                class="nge-btn nge-btn--primary nge-cm__action"
                                                type="button"
                                                disabled={
                                                    !answer(thread.root)?.trim() ||
                                                    replyGate.locked()
                                                }
                                                onClick={() => submitAnswer(thread.root)}
                                            >
                                                {t('Reply')}
                                            </button>
                                        </div>
                                    </div>
                                </Show>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </aside>
    );
};
