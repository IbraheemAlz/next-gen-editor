/* Issue #449 - which shelf controls an enforced document protection would
 * refuse. The pure half pins `commandRefusal` / `methodRefusal` against the
 * engine's `protection_gate` classes (the generated `PROTECTION_ADMITS`
 * table); the reactive half drives `createEditorState().protectionRefusal`
 * through `SELECTION_CHANGED` against a scripted engine handle (`useEngine`
 * mocked: `EngineProvider.tsx` is JSX the node-side vitest does not
 * compile). */
import { createRoot } from 'solid-js';
import { describe, expect, it, vi } from 'vitest';
import { COMMAND_META, PROTECTION_ADMITS, protectionAdmits } from './commandMeta.generated';
import type { EditorCommands } from './createEditorCommands';
import { FACADE_METHOD_COMMANDS } from './facadeMap';
import {
    PROTECTION_MODE_PHRASE,
    commandRefusal,
    methodRefusal,
    type ProtectionContext,
} from './protection';
import type { Event, ProtectionMode } from './types';

const MODES: readonly ProtectionMode[] = ['readOnly', 'comments', 'trackedChanges', 'forms'];

const open: ProtectionContext = { mode: undefined, inStory: false };
const mode = (m: ProtectionMode, inStory = false): ProtectionContext => ({ mode: m, inStory });

/** The facade members the shelf controls call, by what they do. */
const FORMATTING: (keyof EditorCommands)[] = [
    'toggleFormatting',
    'applyAttrs',
    'setFontSize',
    'setFontFamily',
    'setColor',
    'setHighlight',
    'setUnderline',
    'applyCharacterStyle',
];
/** What review mode records (issue #814): a tracked-changes document takes
 *  it, no other protected one does. */
const STRUCTURAL: (keyof EditorCommands)[] = [
    'insertTableAtCaret',
    'insertImageAtCaret',
    'insertPageBreak',
    'insertColumnBreak',
    'insertTextWrappingBreak',
    'toggleList',
    'setParagraphAlign',
    'setLineSpacing',
    'applyStyle',
    'insertFootnote',
    'insertRow',
    'deleteTableSelection',
    'sortTable',
    'moveParagraphs',
    'setTableProperties',
    'insertCaption',
    'updateFields',
    'setPageBorders',
];
/** What nothing records: refused under every protection. */
const UNRECORDED: (keyof EditorCommands)[] = [
    'insertColumn',
    'mergeCells',
    'splitCell',
    'splitCells',
    'setDropCap',
    'sortParagraphs',
    'splitTable',
    'modifyStyle',
    'deleteStyle',
    'setImageFraming',
    'addBookmark',
    'setEvenOddHeaders',
];
const COMMENTS: (keyof EditorCommands)[] = [
    'insertComment',
    'deleteComment',
    'resolveComment',
    'replyToComment',
    'editComment',
];
/** Dispatch only exempt commands (or none): never locked by protection. */
const ALWAYS_OPEN: (keyof EditorCommands)[] = [
    'undo',
    'redo',
    'setZoom',
    'setSelection',
    'selectAll',
    'moveCaret',
    'saveDocument',
    'saveDocx',
    'exportPdf',
    'openDocument',
    'closeDocument',
    'enterHeaderFooter',
    'exitHeaderFooter',
    'setReviewIdentity',
    'setFieldCodeView',
    'requestStats',
    'getSelectionAsClipboard',
    'setRenderer',
    'raw',
];

describe('commandRefusal (#449)', () => {
    it('never refuses anything in an unprotected document', () => {
        for (const type of Object.keys(COMMAND_META)) {
            expect(commandRefusal(open, type)).toBeUndefined();
        }
    });

    it('refuses exactly the commands the generated PROTECTION_ADMITS table does not admit', () => {
        for (const m of MODES) {
            for (const [type, meta] of Object.entries(COMMAND_META)) {
                const admitted = PROTECTION_ADMITS[m]?.includes(meta.protection) ?? false;
                expect(protectionAdmits(m, type)).toBe(admitted);
                const refusal = commandRefusal(mode(m), type);
                expect(refusal === undefined, `${m} / ${type}`).toBe(admitted);
                if (refusal !== undefined) expect(refusal.kind).toBe('mode');
            }
        }
    });

    it('never refuses an exempt command, in any mode, inside or outside a story', () => {
        for (const m of MODES) {
            for (const [type, meta] of Object.entries(COMMAND_META)) {
                if (meta.protection !== 'exempt') continue;
                expect(commandRefusal(mode(m), type), `${m} / ${type}`).toBeUndefined();
                expect(commandRefusal(mode(m, true), type), `${m} / ${type}`).toBeUndefined();
            }
        }
    });

    it('read-only refuses formatting, structure and comments alike', () => {
        for (const type of ['APPLY_FORMATTING', 'TOGGLE_FORMATTING', 'INSERT_TABLE', 'INSERT_IMAGE', 'INSERT_COMMENT']) {
            const refusal = commandRefusal(mode('readOnly'), type);
            expect(refusal?.kind, type).toBe('mode');
            expect(refusal?.mode).toBe('readOnly');
            expect(refusal?.command).toBe(type);
            expect(refusal?.title).toBe('Not available: this document is protected (read-only)');
        }
    });

    it('comments-only admits comments and nothing that changes the document', () => {
        expect(commandRefusal(mode('comments'), 'INSERT_COMMENT')).toBeUndefined();
        expect(commandRefusal(mode('comments'), 'REPLY_TO_COMMENT')).toBeUndefined();
        expect(commandRefusal(mode('comments'), 'TOGGLE_FORMATTING')?.kind).toBe('mode');
        expect(commandRefusal(mode('comments'), 'INSERT_TABLE')?.kind).toBe('mode');
        expect(commandRefusal(mode('comments'), 'INSERT_TEXT')?.kind).toBe('mode');
    });

    it('tracked-changes admits what is recorded, and comments', () => {
        expect(commandRefusal(mode('trackedChanges'), 'TOGGLE_FORMATTING')).toBeUndefined();
        expect(commandRefusal(mode('trackedChanges'), 'INSERT_TEXT')).toBeUndefined();
        expect(commandRefusal(mode('trackedChanges'), 'INSERT_COMMENT')).toBeUndefined();
        expect(commandRefusal(mode('trackedChanges'), 'INSERT_TABLE')).toBeUndefined();
        expect(commandRefusal(mode('trackedChanges'), 'MERGE_CELLS')?.kind).toBe('mode');
        expect(commandRefusal(mode('trackedChanges'), 'ACCEPT_ALL_REVISIONS')?.kind).toBe('mode');
    });

    it('forms admits the text class (the engine narrows it to form content) and nothing else', () => {
        expect(commandRefusal(mode('forms'), 'INSERT_TEXT')).toBeUndefined();
        expect(commandRefusal(mode('forms'), 'DELETE_AT_CARET')).toBeUndefined();
        expect(commandRefusal(mode('forms'), 'TOGGLE_FORMATTING')?.kind).toBe('mode');
        expect(commandRefusal(mode('forms'), 'INSERT_COMMENT')?.kind).toBe('mode');
        expect(commandRefusal(mode('forms'), 'INSERT_IMAGE')?.kind).toBe('mode');
    });

    it('a class the mode admits in the body only is refused as a story, naming the mode', () => {
        const refusal = commandRefusal(mode('forms', true), 'INSERT_TEXT');
        expect(refusal?.kind).toBe('story');
        expect(refusal?.title).toBe(
            'Not available inside headers, footers, notes and text boxes: this document is protected (filling in forms)',
        );
    });

    it('the mode check comes first: a story under read-only is a mode refusal (the gate order)', () => {
        expect(commandRefusal(mode('readOnly', true), 'TOGGLE_FORMATTING')?.kind).toBe('mode');
    });

    it('a story in an UNPROTECTED document refuses nothing', () => {
        expect(commandRefusal({ mode: undefined, inStory: true }, 'TOGGLE_FORMATTING')).toBeUndefined();
    });

    it('an unknown command type is refused like an unclassified one (the table default)', () => {
        expect(commandRefusal(mode('trackedChanges'), 'SOME_FUTURE_COMMAND')?.kind).toBe('mode');
        expect(commandRefusal(open, 'SOME_FUTURE_COMMAND')).toBeUndefined();
    });

    it('words every mode', () => {
        for (const m of MODES) {
            expect(commandRefusal(mode(m), 'INSERT_TABLE_UNKNOWN')?.title).toContain(
                `(${PROTECTION_MODE_PHRASE[m]})`,
            );
        }
    });
});

describe('locked content of a content control (#862, #1045)', () => {
    const locked: ProtectionContext = { mode: undefined, inStory: false, contentLocked: true };
    const table: ProtectionContext = { ...locked, tableLocked: true };

    it('refuses every command that changes it, and nothing else', () => {
        for (const [type, meta] of Object.entries(COMMAND_META)) {
            const free = meta.reach === 'outside' || meta.reach === 'matches';
            const inTable = meta.reach === 'table';
            expect(commandRefusal(locked, type)?.kind, type).toBe(
                free || inTable ? undefined : 'control',
            );
            expect(commandRefusal(table, type)?.kind, type).toBe(free ? undefined : 'control');
        }
    });

    it('names the reason on the tools of the ribbon', () => {
        for (const method of [
            'toggleFormatting',
            'setParagraphAlign',
            'toggleList',
            'applyStyle',
            'insertTableAtCaret',
            'insertImageAtCaret',
            'setLink',
            'resizeImage',
        ] as const) {
            expect(methodRefusal(locked, method)?.title, method).toBe(
                'Not available: the content of this control is locked',
            );
        }
        expect(methodRefusal(locked, 'insertRow')).toBeUndefined();
        expect(methodRefusal(table, 'insertRow')?.title).toBe(
            'Not available: this table is in a control whose content is locked',
        );
    });

    it('leaves alone what changes nothing in it', () => {
        for (const method of ALWAYS_OPEN) {
            expect(methodRefusal(table, method), method).toBeUndefined();
        }
        expect(methodRefusal(table, 'replaceAllMatches', 'insertComment')).toBeUndefined();
    });
});

describe('methodRefusal (#449)', () => {
    it('locks the formatting, structure and comment controls under read-only', () => {
        for (const method of [...FORMATTING, ...STRUCTURAL, ...UNRECORDED, ...COMMENTS]) {
            expect(methodRefusal(mode('readOnly'), method)?.kind, method).toBe('mode');
        }
    });

    it('leaves the exempt facade members enabled under every mode', () => {
        for (const m of MODES) {
            for (const method of ALWAYS_OPEN) {
                expect(methodRefusal(mode(m), method), `${m} / ${method}`).toBeUndefined();
                expect(methodRefusal(mode(m, true), method), `${m} / ${method} in a story`).toBeUndefined();
            }
        }
    });

    it('comments-only leaves the comment controls enabled and locks the rest', () => {
        for (const method of COMMENTS) {
            expect(methodRefusal(mode('comments'), method), method).toBeUndefined();
        }
        for (const method of [...FORMATTING, ...STRUCTURAL]) {
            expect(methodRefusal(mode('comments'), method)?.kind, method).toBe('mode');
        }
    });

    it('tracked-changes leaves enabled what is recorded, locks the rest (#814)', () => {
        for (const method of [...FORMATTING, ...STRUCTURAL, ...COMMENTS]) {
            expect(methodRefusal(mode('trackedChanges'), method), method).toBeUndefined();
        }
        for (const method of UNRECORDED) {
            expect(methodRefusal(mode('trackedChanges'), method)?.kind, method).toBe('mode');
        }
    });

    it('forms locks formatting, structure and comments (only text enters)', () => {
        for (const method of [...FORMATTING, ...STRUCTURAL, ...COMMENTS]) {
            expect(methodRefusal(mode('forms'), method)?.kind, method).toBe('mode');
        }
        expect(methodRefusal(mode('forms'), 'insertText')).toBeUndefined();
        expect(methodRefusal(mode('forms'), 'splitParagraph')).toBeUndefined();
    });

    it('inside a story comments answer to the mode as in the body (#1166)', () => {
        for (const method of COMMENTS) {
            expect(methodRefusal(mode('trackedChanges', true), method), method).toBeUndefined();
            expect(methodRefusal(mode('comments', true), method), method).toBeUndefined();
            expect(methodRefusal(mode('readOnly', true), method)?.kind, method).toBe('mode');
        }
        expect(methodRefusal(mode('forms', true), 'insertText')?.kind).toBe('story');
    });

    it('a tracked-changes document records inside a story too (#368)', () => {
        for (const method of [...FORMATTING, ...STRUCTURAL]) {
            expect(methodRefusal(mode('trackedChanges', true), method), method).toBeUndefined();
        }
        expect(methodRefusal(mode('trackedChanges', true), 'insertText')).toBeUndefined();
        expect(methodRefusal(mode('trackedChanges', true), 'toggleTrackChanges')).toBeUndefined();
        expect(methodRefusal(mode('trackedChanges', true), 'acceptAllRevisions')?.kind).toBe('mode');
    });

    it('reports the first refusal among several members, and none when all are admitted', () => {
        expect(methodRefusal(mode('comments'), 'insertComment', 'toggleFormatting')?.command).toBe(
            'TOGGLE_FORMATTING',
        );
        expect(methodRefusal(mode('comments'), 'insertComment', 'replyToComment')).toBeUndefined();
        expect(methodRefusal(mode('readOnly'))).toBeUndefined();
    });

    it('a member that dispatches several commands is locked when ANY is refused', () => {
        /* `openDocument` sends SET_ZOOM + OPEN_DOCUMENT, both exempt. */
        expect(FACADE_METHOD_COMMANDS.openDocument).toEqual(['SET_ZOOM', 'OPEN_DOCUMENT']);
        expect(methodRefusal(mode('readOnly'), 'openDocument')).toBeUndefined();
    });

    it('host capabilities (no engine command) and the raw escape hatch are never refused', () => {
        expect(FACADE_METHOD_COMMANDS.setRenderer).toBe('host');
        expect(FACADE_METHOD_COMMANDS.raw).toBe('raw');
        expect(methodRefusal(mode('readOnly'), 'setRenderer', 'raw')).toBeUndefined();
    });

    it('is open for an unprotected document', () => {
        for (const method of [...FORMATTING, ...STRUCTURAL, ...COMMENTS]) {
            expect(methodRefusal(open, method), method).toBeUndefined();
        }
    });
});

/* ---- createEditorState().protectionRefusal ----------------------------- */

const listeners: Array<(e: Event) => void> = [];
const fakeEngine = {
    renderer: 'canvas2d',
    subscribe(fn: (e: Event) => void): () => void {
        listeners.push(fn);
        return () => {};
    },
};
vi.mock('./EngineProvider', () => ({ useEngine: () => fakeEngine }));

const emit = (e: unknown): void => {
    for (const l of listeners) l(e as Event);
};

const POS = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
const selectionChanged = (extra: Record<string, unknown>) => ({
    type: 'SELECTION_CHANGED',
    range: { start: POS, end: POS },
    caret: { x: 0, y: 0, w: 1, h: 10 },
    rects: [],
    tab_stops: [],
    can_undo: false,
    can_redo: false,
    is_tracking_changes: false,
    field_code_view: false,
    document_revision: 1,
    ...extra,
});

describe('createEditorState().protectionRefusal (#449)', () => {
    it('follows SELECTION_CHANGED.protection and editing_story, reactively', async () => {
        const { createEditorState } = await import('./createEditorState');
        const dispose = createRoot((d) => {
            const state = createEditorState();
            /* Nothing known yet: nothing is locked. */
            expect(state.protectionRefusal('toggleFormatting')).toBeUndefined();

            emit(selectionChanged({ protection: 'readOnly' }));
            expect(state.protection()).toBe('readOnly');
            expect(state.protectionRefusal('toggleFormatting')?.kind).toBe('mode');
            expect(state.protectionRefusal('insertTableAtCaret', 'insertImageAtCaret')?.kind).toBe('mode');
            expect(state.protectionRefusal('undo', 'setZoom')).toBeUndefined();

            emit(selectionChanged({ protection: 'comments' }));
            expect(state.protectionRefusal('insertComment')).toBeUndefined();
            expect(state.protectionRefusal('toggleFormatting')?.kind).toBe('mode');

            emit(selectionChanged({ protection: 'trackedChanges' }));
            expect(state.protectionRefusal('toggleFormatting')).toBeUndefined();
            emit(
                selectionChanged({
                    protection: 'trackedChanges',
                    editing_story: { kind: 'HEADER', section: 0, slot: 'DEFAULT' },
                }),
            );
            expect(state.protectionRefusal('toggleFormatting')).toBeUndefined();
            expect(state.protectionRefusal('replyToComment')).toBeUndefined();
            expect(state.protectionRefusal('exitHeaderFooter')).toBeUndefined();
            emit(
                selectionChanged({
                    protection: 'forms',
                    editing_story: { kind: 'HEADER', section: 0, slot: 'DEFAULT' },
                }),
            );
            expect(state.protectionRefusal('insertText')?.kind).toBe('story');

            /* A document without protection (a new document, or the
               restriction gone) unlocks everything. */
            emit(selectionChanged({ protection: undefined }));
            expect(state.protectionRefusal('toggleFormatting', 'insertTableAtCaret')).toBeUndefined();
            return d;
        });
        dispose();
    });

    it('is known at once to a control that appears after the last SELECTION_CHANGED', async () => {
        const { createEditorState } = await import('./createEditorState');
        emit(
            selectionChanged({
                protection: 'readOnly',
                reveal_caret: true,
                caret: { x: 40, y: 80, w: 1, h: 10 },
            }),
        );
        const dispose = createRoot((d) => {
            const late = createEditorState();
            expect(late.protection()).toBe('readOnly');
            expect(late.protectionRefusal('toggleFormatting')?.kind).toBe('mode');
            expect(late.caret()?.y).toBe(80);
            /* It appeared; the caret did not move. */
            expect(late.caretRevealSeq()).toBe(0);

            emit(selectionChanged({ protection: undefined }));
            expect(late.protectionRefusal('toggleFormatting')).toBeUndefined();
            return d;
        });
        dispose();
    });
});

describe('the Original view (#47)', () => {
    const original: ProtectionContext = { mode: undefined, inStory: false, original: true };

    it('closes what edits, whatever the protection says', () => {
        for (const method of [...FORMATTING, ...STRUCTURAL]) {
            const refusal = methodRefusal(original, method);
            expect(refusal?.kind, method).toBe('original');
            expect(refusal?.title).toContain('Original view');
        }
        expect(methodRefusal({ ...original, mode: 'readOnly' }, 'toggleFormatting')?.kind).toBe(
            'original',
        );
    });

    it('leaves reviewing open: views, steps, decisions, comments, undo', () => {
        const open: (keyof EditorCommands)[] = [
            'setMarkupView',
            'goToChange',
            'resolveSelectedChanges',
            'acceptAllRevisions',
            'toggleTrackChanges',
            'insertComment',
            'undo',
            'saveDocument',
        ];
        for (const method of open) expect(methodRefusal(original, method), method).toBeUndefined();
    });

    it('comes and goes with SELECTION_CHANGED.markup_view', async () => {
        const { createEditorState } = await import('./createEditorState');
        createRoot((dispose) => {
            const state = createEditorState();
            expect(state.markupView()).toBe('ALL_MARKUP');
            emit(selectionChanged({ markup_view: 'ORIGINAL', has_changes: true }));
            expect(state.markupView()).toBe('ORIGINAL');
            expect(state.hasChanges()).toBe(true);
            expect(state.protectionRefusal('toggleFormatting')?.kind).toBe('original');
            /* The default is left out on the wire. */
            emit(selectionChanged({}));
            expect(state.markupView()).toBe('ALL_MARKUP');
            expect(state.hasChanges()).toBe(false);
            expect(state.protectionRefusal('toggleFormatting')).toBeUndefined();
            dispose();
        });
    });
});

describe('createEditorState: the page, not the document (#47)', () => {
    it('stylesRevision moves with the styles, a new document or engine (#1377)', async () => {
        const { createEditorState } = await import('./createEditorState');
        createRoot((dispose) => {
            const state = createEditorState();
            emit(selectionChanged({ styles_revision: 3 }));
            let last = state.stylesRevision();
            const moved = (): boolean => {
                const was = last;
                last = state.stylesRevision();
                return last !== was;
            };
            emit(selectionChanged({ styles_revision: 3, document_revision: 9 }));
            expect(moved()).toBe(false);
            emit(selectionChanged({ styles_revision: 4 }));
            expect(moved()).toBe(true);
            /* An engine that is new may count to the same number. */
            for (const type of ['DOCUMENT_LOADED', 'RECOVERED']) {
                emit({ type } as unknown as Event);
                emit(selectionChanged({ styles_revision: 4 }));
                expect(moved()).toBe(true);
            }
            dispose();
        });
    });

    it('documentRevision moves with the view, changeBars are kept by page', async () => {
        const { createEditorState } = await import('./createEditorState');
        createRoot((dispose) => {
            const state = createEditorState();
            emit(selectionChanged({ document_revision: 5, page_revision: 5 }));
            const before = state.documentRevision();
            emit(selectionChanged({ document_revision: 5, page_revision: 6 }));
            expect(state.documentRevision()).toBe(before + 1);
            emit(selectionChanged({ document_revision: 5, page_revision: 6 }));
            expect(state.documentRevision()).toBe(before + 1);

            const rect = (y: number) => ({ x: 1, y, w: 2, h: 10 });
            emit({
                type: 'CHANGE_BARS',
                bars: [
                    { rect: rect(1), page: 0 },
                    { rect: rect(900), page: 2 },
                    { rect: rect(950), page: 2 },
                ],
            });
            expect(state.changeBars(0)).toEqual([rect(1)]);
            expect(state.changeBars(1)).toEqual([]);
            expect(state.changeBars(2)).toEqual([rect(900), rect(950)]);
            emit({ type: 'DOCUMENT_CLOSED' });
            expect(state.changeBars(2)).toEqual([]);
            dispose();
        });
    });
});
