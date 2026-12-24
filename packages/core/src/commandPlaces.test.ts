/* Issue #964 — the facade names no place of its own: a method called without
 * one sends a command without one, and the engine acts at its live caret or
 * selection. The mirrored selection is one reply behind (a click, then the
 * toolbar), so the facade must not even look at it. */
import { describe, expect, it, vi } from 'vitest';
import type { BridgeCellBorders, Command, Event, LogicalPos, LogicalRange } from './types';

const engine = {
    dispatch: vi.fn(async (_cmd: Command) => ({ type: 'OK' }) as unknown as Event),
    subscribe: vi.fn(() => () => {}),
};
vi.mock('./EngineProvider', () => ({
    useEngine: () => engine,
    useDocumentDefaults: () => undefined,
}));

const { createEditorCommands } = await import('./createEditorCommands');
type Commands = ReturnType<typeof createEditorCommands>;

const at: LogicalPos = { path: { steps: [{ kind: 'BLOCK', idx: 7 }] }, offset: 3 };
const range: LogicalRange = { start: at, end: { ...at, offset: 9 } };
const image = { bytes: new Uint8Array(1), mime: 'image/png', width: 1, height: 1 };

/** Every method that takes an optional place, without and with one. */
const AT: Record<string, (cmd: Commands, at?: LogicalPos) => unknown> = {
    insertPageBreak: (cmd, p) => cmd.insertPageBreak(p),
    insertSectionBreak: (cmd, p) => cmd.insertSectionBreak('NextPage', p),
    insertField: (cmd, p) => cmd.insertField('Page', p),
    setFieldInstruction: (cmd, p) => cmd.setFieldInstruction('PAGE', p),
    insertToc: (cmd, p) => cmd.insertToc(undefined, p),
    insertFootnote: (cmd, p) => cmd.insertFootnote(p),
    insertEndnote: (cmd, p) => cmd.insertEndnote(p),
    insertTextBox: (cmd, p) => cmd.insertTextBox(undefined, undefined, p),
    insertShape: (cmd, p) => cmd.insertShape('ellipse', undefined, undefined, p),
    setListNumbering: (cmd, p) => cmd.setListNumbering('Restart', p),
    setPageBorders: (cmd, p) => cmd.setPageBorders({}, undefined, p),
    setLineNumbering: (cmd, p) => cmd.setLineNumbering(undefined, p),
    setDropCap: (cmd, p) => cmd.setDropCap({ kind: 'Dropped', lines: 3, distance_pt: 0 }, p),
};
const AT_CARET: Record<string, (cmd: Commands) => unknown> = {
    insertImageAtCaret: (cmd) => cmd.insertImageAtCaret(image, 'FitWidth'),
    setColumnsAtCaret: (cmd) => cmd.setColumnsAtCaret(2, 36),
    setPageMarginsAtCaret: (cmd) => cmd.setPageMarginsAtCaret(72, 72, 72, 72),
    setPageOrientationAtCaret: (cmd) => cmd.setPageOrientationAtCaret('Landscape'),
    setSectionDirectionAtCaret: (cmd) => cmd.setSectionDirectionAtCaret('Rtl'),
    setPageSetupAtCaret: (cmd) => cmd.setPageSetupAtCaret({ mirrorMargins: true }),
};
const RANGE: Record<string, (cmd: Commands, range?: LogicalRange) => unknown> = {
    setParagraphAlign: (cmd, r) => cmd.setParagraphAlign('Center', r),
    setParagraphDirection: (cmd, r) => cmd.setParagraphDirection('Rtl', r),
    setParagraphBorders: (cmd, r) => cmd.setParagraphBorders({} as BridgeCellBorders, r),
    clearParagraphBorders: (cmd, r) => cmd.clearParagraphBorders(r),
    toggleList: (cmd, r) => cmd.toggleList('Bullet', r),
    setListFormat: (cmd, r) => cmd.setListFormat({ type: 'BULLET', text: '–' }, r),
    setParagraphIndent: (cmd, r) => cmd.setParagraphIndent({ startPt: 36 }, r),
    setLineSpacing: (cmd, r) => cmd.setLineSpacing(1.5, r),
    setParagraphSpacing: (cmd, r) => cmd.setParagraphSpacing({ beforePt: 6 }, r),
    setParagraphProperties: (cmd, r) =>
        cmd.setParagraphProperties({ set: { keep_next: true } }, r),
    setParagraphShading: (cmd, r) => cmd.setParagraphShading(undefined, r),
    setTabStops: (cmd, r) => cmd.setTabStops([], r),
    insertComment: (cmd, r) => cmd.insertComment('text', 'author', r),
    suppressLineNumbers: (cmd, r) => cmd.suppressLineNumbers(true, r),
};

function sent(call: (cmd: Commands) => unknown): Command {
    engine.dispatch.mockClear();
    call(createEditorCommands());
    expect(engine.dispatch).toHaveBeenCalledTimes(1);
    return engine.dispatch.mock.calls[0]![0];
}

describe('where a command goes (#964)', () => {
    it.each(Object.entries(AT))('%s names a position only when the caller does', (_, call) => {
        expect(sent((cmd) => call(cmd))).not.toHaveProperty('at');
        expect(sent((cmd) => call(cmd, at))).toHaveProperty('at', at);
    });

    it.each(Object.entries(AT_CARET))('%s names none', (_, call) => {
        expect(sent(call)).not.toHaveProperty('at');
    });

    it.each(Object.entries(RANGE))('%s names a range only when the caller does', (_, call) => {
        expect(sent((cmd) => call(cmd))).not.toHaveProperty('range');
        expect(sent((cmd) => call(cmd, range))).toHaveProperty('range', range);
    });

    it('reads no selection: it subscribes to nothing', () => {
        createEditorCommands();
        expect(engine.subscribe).not.toHaveBeenCalled();
    });

    it('steps the indent from what each paragraph has, not from a mirrored one', () => {
        expect(sent((cmd) => cmd.increaseIndent())).toEqual({
            type: 'FORMAT_SELECTION',
            op: 'IndentMore',
        });
        expect(sent((cmd) => cmd.decreaseIndent())).toEqual({
            type: 'FORMAT_SELECTION',
            op: 'IndentLess',
        });
    });
});
