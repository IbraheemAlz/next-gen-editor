/* The notes whose marks stand beside the caret, for the rows "Go to the note"
 * and "Convert to…" of the page menu (issue #1340). */
import type { EditorCommands, EditorState, Event, LogicalPos } from '@nge/core';

export interface NoteMark {
    readonly note: NonNullable<Extract<Event, { type: 'LINK_TARGET' }>['note']>;
    /** Right behind the mark. */
    readonly end: LogicalPos;
}

/** The mark in front of the caret, then the one behind it: the order in which
 *  the commands of those rows look. The engine knows a mark by a point, so it is
 *  asked on both sides of the caret, and then which places of the text a mark
 *  found there stands between: an "i" is narrower than the caret. */
export async function marksBesideCaret(
    cmd: Pick<EditorCommands, 'hitTestInPage' | 'resolveLinkAtPoint'>,
    state: Pick<EditorState, 'caret' | 'pageGeometry' | 'selection'>,
): Promise<NoteMark[]> {
    const caret = state.caret();
    const place = JSON.stringify(state.selection()?.start);
    if (!caret) return [];
    const { tops } = state.pageGeometry();
    const page = Math.max(0, tops.filter((top) => top <= caret.y).length - 1);
    const top = tops[page] ?? 0;
    const y = caret.y + caret.h / 2 - top;
    /* The bar stands over the next character: to the right of the edge between
       the two, in Arabic text to its left (issue #1233). */
    const end = caret.x + caret.w;
    const beside = [caret.x - 1, caret.x + 1, end - 1, end + 1];
    const found = await Promise.all(beside.map((x) => cmd.resolveLinkAtPoint(page, { x, y })));
    let before: NoteMark | undefined;
    let after: NoteMark | undefined;
    for (const evt of found) {
        const note = evt.type === 'LINK_TARGET' ? evt.note : undefined;
        const box = note?.rect;
        if (!note || !box) continue;
        const nearest = (part: number) =>
            cmd.hitTestInPage(page, {
                x: box.x + box.w * part,
                y: box.y + box.h / 2 - top,
            });
        const [from, to] = (await Promise.all([nearest(0.25), nearest(0.75)]))
            .flatMap((hit) => (hit.type === 'HIT_RESULT' ? [hit.pos] : []))
            .sort((a, b) => a.offset - b.offset);
        if (!to) continue;
        if (JSON.stringify(to) === place) before ??= { note, end: to };
        else if (JSON.stringify(from) === place) after ??= { note, end: to };
    }
    return [before, after].filter((mark) => mark !== undefined);
}
