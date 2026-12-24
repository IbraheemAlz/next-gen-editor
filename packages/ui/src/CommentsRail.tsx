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
 * (`onNavigate`). The rail refetches on every document mutation
 * (`PAINTED.mutation_seq`), so typing before an anchor keeps the listed
 * position on the same text.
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
    interfaceLocale,
    useEngine,
    type BlockPath,
    type CommentSnapshot,
    type LogicalPos,
    type LogicalRange,
} from '@nge/core';
import { answerOf, answerTo, commentDraftsFor } from './commentDrafts';
import { commentFocusFor } from './commentFocus';
import { createDocumentRows, createRowsInFlight } from './documentRows';
import { Icon } from './icons';
import { t } from './language';
import { protectionGate, type ProtectionGate } from './protectionGate';
import { signature } from './reviewer';
import { reviewPaneFor } from './reviewPane';
import { bodyReason } from './storyGate';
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
    root: CommentSnapshot;
    replies: CommentSnapshot[];
}

function fmtDate(iso: string): string {
    if (!iso) return '–';
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return iso;
    return d.toLocaleDateString(interfaceLocale(), {
        month: 'short',
        day: 'numeric',
        year: 'numeric',
    });
}

function authorInitials(author: string): string {
    if (!author) return '?';
    const parts = author.trim().split(/\s+/).slice(0, 2);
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
        if (c.parent_id == null) threads.set(c.id, { root: c, replies: [] });
    }
    for (const c of rows) {
        if (c.parent_id == null) continue;
        const root = rootOf(c);
        const t = threads.get(root.id);
        if (t) t.replies.push(c);
        else threads.set(c.id, { root: c, replies: [] });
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
       refused by read-only and forms. Issue #1166 - and in an open header
       or note, for as long as the engine takes them in the body only. */
    const closed = (gate: ProtectionGate, command: string) => () =>
        gate.refusal()?.title ?? bodyReason(editorState, command);
    const noReply = closed(protectionGate(editorState, 'replyToComment'), 'REPLY_TO_COMMENT');
    const noResolve = closed(protectionGate(editorState, 'resolveComment'), 'RESOLVE_COMMENT');
    const noDelete = closed(protectionGate(editorState, 'deleteComment'), 'DELETE_COMMENT');
    const { rows, error, refresh } = createDocumentRows(engine, 'commentsSnapshot');
    const drafts = commentDraftsFor(engine);
    createEffect(() => drafts.listed(rows() ?? []));
    const answer = (c: CommentSnapshot) => drafts.words(answerTo(c));
    /* Issue #254 — the thread whose anchor the selection was moved to;
       issue #387 — shared with the on-canvas highlights. */
    const focus = commentFocusFor(engine);
    const activeId = focus.activeId;
    const setActiveId = focus.setActiveId;
    let listEl: HTMLUListElement | undefined;
    const threads = createMemo(() => groupThreads(rows() ?? []));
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
    const remove = (id: number) =>
        deleting.run(id, async () => {
            await cmd.deleteComment(id);
            await refresh();
        });
    const toggleResolved = async (c: CommentSnapshot) => {
        await cmd.resolveComment(c.id, !c.resolved);
        await refresh();
    };
    /* Issue #254 — the caret in front of the commented text, through its
     * full anchor path (a cell comment lands in its cell), then the host
     * reveals it. The text is not selected (issue #1165): the document has
     * the focus after a click on a card, and the next letter would replace
     * it. Its highlight says how far the comment reaches. */
    const goTo = async (c: CommentSnapshot) => {
        const { start } = anchorOf(c);
        if (editorState.editingStory() !== undefined) await cmd.exitHeaderFooter();
        await cmd.setSelection({ start, end: start }, start);
        setActiveId(c.id);
        props.onNavigate?.(c);
    };
    /* Issue #863 — the buttons of the Review tab act on this list. */
    const pane = reviewPaneFor(engine);
    createEffect(() => pane.report('comments', rows()?.length ?? 0));
    focus.setList({
        threads: places,
        goTo: (id) => {
            const comment = rows()?.find((c) => c.id === id);
            if (comment) void goTo(comment);
        },
        remove: (id) => void remove(id),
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

    /* Issue #254 / #266 — refetch on every document mutation, not only on
       load: a comment added from the toolbar must appear, and typing
       before an anchor moves its listed offset. `PAINTED.mutation_seq`
       moves exactly when the document changed (never on caret moves or
       view commands); a plain closure variable, read only in the
       callback, so nothing reactive re-subscribes. */
    let lastMutationSeq: number | null = null;
    createEffect(() => {
        const unsub = engine.subscribe((evt) => {
            if (evt.type === 'DOCUMENT_LOADED' || evt.type === 'DOCUMENT_CLOSED') {
                setActiveId(null);
            } else if (evt.type === 'RECOVERED') {
                setActiveId(null);
            } else if (evt.type === 'PAINTED') {
                const seq = evt.mutation_seq ?? null;
                if (lastMutationSeq !== null && seq !== lastMutationSeq) {
                    void refresh();
                }
                lastMutationSeq = seq;
            }
        });
        onCleanup(unsub);
    });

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
                                data-comment-id={thread.root.id}
                                data-anchor={describePos(anchorOf(thread.root).start)}
                                onClick={(e) => {
                                    /* Issue #465 - a click on the card itself
                                       selects its text and reveals it, like
                                       "Go to comment"; its controls keep
                                       their own behaviour. */
                                    const el = e.target;
                                    if (
                                        el instanceof HTMLElement &&
                                        el.closest('button, textarea, input, a')
                                    )
                                        return;
                                    void goTo(thread.root);
                                }}
                            >
                                <div class="nge-cm__card-head">
                                    <div
                                        class="nge-cm__avatar"
                                        aria-hidden="true"
                                        title={thread.root.author || t('Anonymous')}
                                    >
                                        {authorInitials(thread.root.author)}
                                    </div>
                                    <div class="nge-cm__byline">
                                        <span class="nge-cm__author">
                                            {thread.root.author || t('Anonymous')}
                                        </span>
                                        <time class="nge-cm__date">{fmtDate(thread.root.date)}</time>
                                    </div>
                                </div>
                                <p class="nge-cm__text" dir="auto">
                                    {thread.root.text}
                                </p>
                                <div class="nge-cm__loc">
                                    <button
                                        class="nge-cm__goto"
                                        type="button"
                                        aria-label={t('Go to comment')}
                                        title={t('Go to the commented text')}
                                        onClick={() => void goTo(thread.root)}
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
                                                            title={r.author || t('Anonymous')}
                                                        >
                                                            {authorInitials(r.author)}
                                                        </div>
                                                        <div class="nge-cm__byline">
                                                            <span class="nge-cm__author">
                                                                {r.author || t('Anonymous')}
                                                            </span>
                                                            <time class="nge-cm__date">
                                                                {fmtDate(r.date)}
                                                            </time>
                                                        </div>
                                                    </div>
                                                    <p class="nge-cm__text" dir="auto">
                                                        {r.text}
                                                    </p>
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
                                        disabled={noReply() !== undefined}
                                        title={noReply() ?? t('Reply')}
                                        onClick={() => openAnswer(thread.root)}
                                    >
                                        {t('Reply')}
                                    </button>
                                    <button
                                        class="nge-btn nge-cm__action"
                                        type="button"
                                        aria-label={t(thread.root.resolved ? 'Reopen comment' : 'Resolve comment')}
                                        disabled={noResolve() !== undefined}
                                        title={noResolve() ?? t(thread.root.resolved ? 'Reopen' : 'Resolve')}
                                        onClick={() => void toggleResolved(thread.root)}
                                    >
                                        {t(thread.root.resolved ? 'Reopen' : 'Resolve')}
                                    </button>
                                    <button
                                        class="nge-btn nge-cm__action nge-cm__action--danger"
                                        type="button"
                                        aria-label={t('Delete comment')}
                                        disabled={noDelete() !== undefined || deleting.has(thread.root.id)}
                                        title={noDelete() ?? t('Delete comment (removes its replies too)')}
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
                                                    noReply() !== undefined
                                                }
                                                title={noReply()}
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
