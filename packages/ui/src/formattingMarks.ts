/**
 * What the pages show beside the text one prints. Issue #1261: the ¶ switch,
 * for their spaces, tabs, paragraph ends and breaks. Issue #910: hidden text,
 * which shows with the marks, as in Word, or by a switch of its own. The browser
 * keeps the choice and no document holds it, so the host tells every engine it
 * starts, the one after a crash too, before its first page.
 */
import { createSignal } from 'solid-js';
import type { Command, EditorCommands, FormattingMarkNames } from '@nge/core';
import { keep, kept } from './browserStore';
import { t } from './language';

const MARKS = 'nge.formatting-marks';
const HIDDEN_TEXT = 'nge.hidden-text';
const [marks, setMarks] = createSignal(false);
const [hiddenText, setHiddenText] = createSignal(false);

/** Whether the pages show their marks. */
export const formattingMarksShown = marks;

/** Whether they show hidden text. */
export const hiddenTextShown = (): boolean => marks() || hiddenText();

/** Take up what this browser kept; a host calls it once, as it starts. */
export function startFormattingMarks(): void {
    setMarks(kept('local', MARKS) === 'on');
    setHiddenText(kept('local', HIDDEN_TEXT) === 'on');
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

/** What a new engine has to be told of it. */
export const marksToTell = (): Command => ({
    type: 'SET_FORMATTING_MARKS',
    enabled: marks(),
    names: breakNames(),
    hidden_text: hiddenText(),
});

type Engine = Pick<EditorCommands, 'setFormattingMarks'>;

/* An engine that is gone is followed by one that is told at its start. */
const tell = async (cmd: Engine): Promise<void> => {
    await cmd.setFormattingMarks(marks(), breakNames(), hiddenText()).catch(() => undefined);
};

const turn = async (
    cmd: Engine,
    key: string,
    [shown, setShown]: [() => boolean, (on: boolean) => void],
): Promise<void> => {
    const on = !shown();
    setShown(on);
    keep('local', key, on ? 'on' : undefined);
    await tell(cmd);
};

/** The marks the other way round, on the pages and for the next visit. */
export const turnFormattingMarks = (cmd: Engine): Promise<void> =>
    turn(cmd, MARKS, [marks, setMarks]);

/** Issue #910: so for hidden text by itself. */
export const turnHiddenText = (cmd: Engine): Promise<void> =>
    turn(cmd, HIDDEN_TEXT, [hiddenText, setHiddenText]);

/** The interface has changed its language: so do the names on the pages. */
export async function nameBreaksAgain(cmd: Engine): Promise<void> {
    if (marks()) await tell(cmd);
}
