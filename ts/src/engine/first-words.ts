/* Issue #1156 - the first words of the open document: by them the recovery bar
 * names a document that was kept.
 *
 * They are folded out of the patches the worker sends the accessibility mirror
 * after every change of the text. So nobody asks the engine for them, and they
 * stand in the event log when the page is gone. */
import type { A11yNode, A11yPatch } from './types';

/** As much as the bar shows, the "…" among it. */
export const FIRST_WORDS_CHARS = 60;

/** So much of a run is looked at: a paragraph may be a book. */
const LOOK = 10 * FIRST_WORDS_CHARS;

export class FirstWords {
    /** What each node of the mirror begins with; '' for one without text. */
    private starts: string[] = [];

    /** The first words after `patches`; '' in a document without text. */
    apply(patches: readonly A11yPatch[]): string {
        for (const p of patches) {
            if (p.type === 'REPLACE') this.starts = p.tree.nodes.map(startOf);
            else if (p.type === 'UPDATE') this.starts[p.index] = startOf(p.node);
            else if (p.type === 'INSERT') this.starts.splice(p.index, 0, startOf(p.node));
            else if (p.type === 'REMOVE') this.starts.splice(p.index, 1);
        }
        return this.starts.find((words) => words !== '') ?? '';
    }
}

function startOf(node: A11yNode): string {
    switch (node.kind) {
        case 'PARAGRAPH':
            return cutWords(node.runs.map((run) => run.text.slice(0, LOOK)).join(''));
        case 'TABLE':
            return firstOf(node.rows.flatMap((row) => row.cells.flatMap((cell) => cell.nodes)));
        case 'TEXT_BOX':
            return firstOf(node.nodes);
        /* The same letterhead stands on many documents. */
        case 'STORY':
        case 'NOTE':
        case 'COMMENT':
            return '';
    }
}

function firstOf(nodes: readonly A11yNode[]): string {
    for (const node of nodes) {
        const words = startOf(node);
        if (words !== '') return words;
    }
    return '';
}

/** `text` in at most `FIRST_WORDS_CHARS` characters, cut between two words. */
export function cutWords(text: string): string {
    /* U+FFFC stands for a picture. */
    const words = text.replace(/[\s\p{Cc}\ufffc]+/gu, ' ').trim();
    if (words.length <= FIRST_WORDS_CHARS) return words;
    const room = FIRST_WORDS_CHARS - 1;
    const space = words.lastIndexOf(' ', room);
    const cut = space > 0 ? space : wholeCharacters(words, room);
    return `${words.slice(0, cut).replace(/[ ,;:،؛]+$/, '')}…`;
}

/** Where to cut a word that is too long itself: never inside of what one sees as
 *  one character (an emoji of several, a letter with its marks). */
function wholeCharacters(word: string, room: number): number {
    let end = 0;
    for (const { index, segment } of new Intl.Segmenter().segment(word.slice(0, LOOK))) {
        if (index + segment.length > room) break;
        end = index + segment.length;
    }
    return end;
}
