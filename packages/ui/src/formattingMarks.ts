/**
 * Issue #1261 — the ¶ switch: whether the pages show their spaces, tabs,
 * paragraph ends and breaks. The browser keeps the choice; no document holds it
 * and no engine remembers it, so the host tells every engine it starts, the one
 * after a crash too, before its first page.
 */
import { createSignal } from 'solid-js';
import type { EditorCommands, FormattingMarkNames } from '@nge/core';
import { keep, kept } from './browserStore';
import { t } from './language';

const KEPT = 'nge.formatting-marks';
const [shown, setShown] = createSignal(false);

/** Whether the pages show their marks. */
export const formattingMarksShown = shown;

/** Take up what this browser kept; a host calls it once, as it starts. */
export function startFormattingMarks(): void {
    setShown(kept('local', KEPT) === 'on');
}

/** What the page writes on the line of a break: the words of the Breaks menu,
 *  in the language of the interface. */
export const breakNames = (): FormattingMarkNames => ({
    page: t('Page Break'),
    column: t('Column Break'),
    section_next_page: t('Section Break (Next Page)'),
    section_continuous: t('Section Break (Continuous)'),
    section_even_page: t('Section Break (Even Page)'),
    section_odd_page: t('Section Break (Odd Page)'),
});

type Engine = Pick<EditorCommands, 'setFormattingMarks'>;

/* An engine that is gone is followed by one that is told at its start. */
const tell = async (cmd: Engine): Promise<void> => {
    await cmd.setFormattingMarks(shown(), breakNames()).catch(() => undefined);
};

/** The other way round, on the pages and for the next visit. */
export async function turnFormattingMarks(cmd: Engine): Promise<void> {
    const on = !shown();
    setShown(on);
    keep('local', KEPT, on ? 'on' : undefined);
    await tell(cmd);
}

/** The interface has changed its language: so do the names on the pages. */
export async function nameBreaksAgain(cmd: Engine): Promise<void> {
    if (shown()) await tell(cmd);
}
