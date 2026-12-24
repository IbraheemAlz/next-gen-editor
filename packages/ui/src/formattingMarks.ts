/**
 * Issue #1261 — the ¶ switch: whether the pages show their spaces, tabs,
 * paragraph ends and breaks. The browser keeps the choice; no document holds it
 * and no engine remembers it, so the host tells every engine it starts, the one
 * after a crash too, before its first page.
 */
import { createSignal } from 'solid-js';
import type { EditorCommands, FormattingMarkNames } from '@nge/core';
import { keep, kept } from './browserStore';

const KEPT = 'nge.formatting-marks';
const [shown, setShown] = createSignal(false);

/** Whether the pages show their marks. */
export const formattingMarksShown = shown;

/** Take up what this browser kept; a host calls it once, as it starts. */
export function startFormattingMarks(): void {
    setShown(kept('local', KEPT) === 'on');
}

/** What the page writes on the line of a break: the words of the Breaks menu. */
export const BREAK_NAMES: FormattingMarkNames = {
    page: 'Page Break',
    column: 'Column Break',
    section_next_page: 'Section Break (Next Page)',
    section_continuous: 'Section Break (Continuous)',
    section_even_page: 'Section Break (Even Page)',
    section_odd_page: 'Section Break (Odd Page)',
};

/** The other way round, on the pages and for the next visit. */
export async function turnFormattingMarks(
    cmd: Pick<EditorCommands, 'setFormattingMarks'>,
): Promise<void> {
    const on = !shown();
    setShown(on);
    keep('local', KEPT, on ? 'on' : undefined);
    /* An engine that is gone is followed by one that is told at its start. */
    await cmd.setFormattingMarks(on, BREAK_NAMES).catch(() => undefined);
}
