/**
 * Dynamic fields (issues #43 / #77 / #81 / #863).
 *
 *   1. `FieldButtons` — Insert > Field, a menu of every field kind the engine
 *      resolves live:
 *        Page Number → `PAGE`      (the page's formatted number)
 *        Page Count  → `NUMPAGES`  (total pages; forces full pagination)
 *        Chapter Title → `STYLEREF 1` (the Heading 1 above; in a header the
 *                                  one of each page, #1317)
 *        Date        → `DATE`      (the injected render date; names in
 *                                  the language of the text, #782)
 *        Time        → `TIME`      (the injected clock, #77 — read when
 *                                  the update is issued, #793)
 *        File Name   → `FILENAME`  (the opened file's name, #77)
 *        Author      → `AUTHOR`    (`docProps/core.xml` creator, #77)
 *      at the caret in the body or in a header / footer story, in a table
 *      cell of either (issue #126); **Table of Contents** (`InsertToc`), body
 *      paragraphs only; **Update fields (F9)**: every field of the document,
 *      one undo step; **Field codes (Alt+F9)**: the canvas paints
 *      `{ INSTRUCTION }` in place of the results. In a right-to-left paragraph
 *      two dates stand in the place of Date (#827): Gregorian with the month's
 *      name, and Hijri (Umm al-Qura).
 *   2. `FieldAtCaret` — the field the selection is in, on the References tab
 *      beside Update Fields (`state.fieldAtCaret()`: selected whole, or a
 *      caret inside its result or at its edge, issue #570): a chip names its
 *      keyword and opens the **field-code editor**. Apply dispatches
 *      `Command::SetFieldInstruction` against the field's own position; the
 *      result stays until the next update, as in Word.
 *
 * `TocButton`, `UpdateFieldsButton`, `FieldCodesButton` are the same actions as
 * buttons of the References tab.
 *
 * FILENAME resolves only when the document was opened with a name
 * (`OpenDocument.name`), AUTHOR only when the file carries a
 * `docProps/core.xml` creator; otherwise the inserted cached text stands.
 */
import { createEffect, createSignal, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type FieldKind } from '@nge/core';
import { createMenu } from './createMenu';
import { createPopover } from './createPopover';
import { focusEditorInput } from './focus';
import { Chevron, Icon, Tick } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import { untrackedReason } from './reviewGate';
import './FieldButtons.css';

interface FieldEntry {
    kind: FieldKind;
    label: string;
    hint: string;
}
const FIELDS: readonly FieldEntry[] = [
    {
        kind: 'Page',
        label: 'Page Number',
        hint: 'The page’s own number — updates as pages reflow',
    },
    {
        kind: 'NumPages',
        label: 'Page Count',
        hint: 'Total pages in the document',
    },
    {
        kind: 'ChapterTitle',
        label: 'Chapter Title',
        hint: 'The Heading 1 this place is under; in a header or footer every page shows its own chapter',
    },
    {
        kind: 'Date',
        label: 'Date',
        hint: 'Today’s date (updates with F9, on save and on PDF export)',
    },
    {
        kind: 'Time',
        label: 'Time',
        hint: 'The current time (updates with F9, on save and on PDF export)',
    },
    {
        kind: 'FileName',
        label: 'File Name',
        hint: 'The document’s file name (resolves once the document has a name)',
    },
    {
        kind: 'Author',
        label: 'Author',
        hint: 'The document author from its core properties',
    },
];

/** Issue #827 - the dates a right-to-left paragraph is offered. */
const RTL_DATES: readonly FieldEntry[] = [
    {
        kind: 'LongDate',
        label: 'Date, Gregorian',
        hint: 'Today’s date with the name of the month (updates with F9, on save and on PDF export)',
    },
    {
        kind: 'HijriDate',
        label: 'Date, Hijri',
        hint: 'Today’s date in the Umm al-Qura calendar (updates with F9, on save and on PDF export)',
    },
];

/** What the menu and the buttons do, and why they cannot. */
function createFieldActions() {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - inserting, rebuilding and re-coding fields are refused
       by every protection mode; toggling the CODE VIEW (a view switch) is
       exempt and stays available. */
    const insertGate = protectionGate(state, 'insertField');
    const tocGate = protectionGate(state, 'insertToc');
    const updateGate = protectionGate(state, 'updateFields');
    const ready = () => state.selection() !== undefined;
    /** Then on: the document has the focus again. */
    const inDocument = async (action: Promise<unknown>) => {
        await action;
        focusEditorInput();
    };
    return {
        ready,
        fields: () =>
            state.paragraphDirection() === 'Rtl'
                ? FIELDS.flatMap((f) => (f.kind === 'Date' ? RTL_DATES : [f]))
                : FIELDS,
        insertTitle: insertGate.title,
        canInsert: () => ready() && !insertGate.locked(),
        insert: (kind: FieldKind) => inDocument(cmd.insertField(kind)),
        /** Issue #81 — a table of contents needs paragraphs of the body. */
        canInsertToc: () =>
            ready() &&
            state.cellProperties() === undefined &&
            state.editingStory() === undefined &&
            !tocGate.locked(),
        tocTitle: () =>
            tocGate.refusal()?.title ??
            t(
                state.cellProperties() || state.editingStory()
                    ? 'A table of contents goes in the document body — not in a table, header, footer or note'
                    : 'Insert a table of contents built from the document’s headings (levels 1–3, linked, with page numbers)',
            ),
        insertToc: () => inDocument(cmd.insertToc()),
        canUpdate: () => ready() && !updateGate.locked(),
        updateTitle: updateGate.title,
        update: () => inDocument(cmd.updateFields()),
        codes: () => state.fieldCodeView(),
        toggleCodes: () => inDocument(cmd.setFieldCodeView(!state.fieldCodeView())),
    };
}

const CODES_TITLE = 'Show field codes instead of results (Alt+F9)';

export const FieldButtons: Component = () => {
    const actions = createFieldActions();
    const menu = createMenu();
    const run = (action: () => Promise<void>) => {
        menu.close();
        void action();
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                disabled={!actions.ready()}
                title={t(
                    'Insert a dynamic field, update fields (F9), or show field codes (Alt+F9)',
                )}
                {...menu.trigger}
            >
                <Icon name="field" />
                <span class="nge-btn__word">{t('Field')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={actions.fields()}>
                        {(f) => (
                            <li role="none">
                                <button
                                    role="menuitem"
                                    class="nge-menu__item"
                                    type="button"
                                    disabled={!actions.canInsert()}
                                    title={actions.insertTitle(t(f.hint))}
                                    onClick={() => run(() => actions.insert(f.kind))}
                                >
                                    <Tick on={false} />
                                    {t(f.label)}
                                </button>
                            </li>
                        )}
                    </For>
                    <li role="separator" class="nge-menu__separator" />
                    <li role="none">
                        <button
                            role="menuitem"
                            class="nge-menu__item"
                            type="button"
                            disabled={!actions.canInsertToc()}
                            title={actions.tocTitle()}
                            onClick={() => run(actions.insertToc)}
                        >
                            <Tick on={false} />
                            {t('Table of Contents')}
                        </button>
                    </li>
                    <li role="separator" class="nge-menu__separator" />
                    <li role="none">
                        <button
                            role="menuitem"
                            class="nge-menu__item"
                            type="button"
                            disabled={!actions.canUpdate()}
                            title={actions.updateTitle(
                                t('Bring every field of the document up to date (F9)'),
                            )}
                            onClick={() => run(actions.update)}
                        >
                            <Tick on={false} />
                            {t('Update fields')}
                            <kbd class="nge-menu__aside">F9</kbd>
                        </button>
                    </li>
                    <li role="none">
                        <button
                            role="menuitemcheckbox"
                            aria-checked={actions.codes()}
                            class="nge-menu__item"
                            type="button"
                            title={t(CODES_TITLE)}
                            onClick={() => run(actions.toggleCodes)}
                        >
                            <Tick on={actions.codes()} />
                            {t('Show field codes')}
                            <kbd class="nge-menu__aside">Alt+F9</kbd>
                        </button>
                    </li>
                </ul>
            </Show>
        </div>
    );
};

export const FieldAtCaret: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const actions = createFieldActions();
    const codeGate = protectionGate(state, 'setFieldInstruction');
    const [draft, setDraft] = createSignal('');
    const field = () => state.fieldAtCaret();
    /* The engine cannot record a new code of a table of contents, whose
       result is whole paragraphs (issue #1095). */
    const untracked = () => (field()?.keyword === 'TOC' ? untrackedReason(state) : undefined);
    const locked = () => codeGate.locked() || untracked() !== undefined;
    const codeTitle = (base: string) => untracked() ?? codeGate.title(base);
    let input: HTMLInputElement | undefined;
    const editor = createPopover({
        onOpen: () => {
            setDraft(field()?.instruction ?? '');
            input?.select();
        },
    });

    /* Leaving the field closes the editor. */
    createEffect(() => {
        if (!field()) editor.close('leave');
    });

    const apply = async () => {
        const f = field();
        const code = draft().trim();
        if (!f || code.length === 0 || locked()) return;
        editor.close();
        /* Address the field by its own end so the edit lands on THIS
           field whatever the selection did meanwhile. */
        await cmd.setFieldInstruction(code, f.end);
    };

    return (
        <Show when={field()}>
            {(f) => (
                <span class="nge-fields__chip nge-menu-button" title={f().instruction}>
                    <span class="nge-fields__chip-key">{f().keyword}</span>
                    <Show when={f().keyword === 'TOC'}>
                        <button
                            class="nge-fields__chip-btn"
                            type="button"
                            disabled={!actions.canUpdate()}
                            title={actions.updateTitle(
                                t(
                                    'Rebuild the table of contents from the current headings and page numbers (F9)',
                                ),
                            )}
                            onClick={() => void actions.update()}
                        >
                            {t('Update table')}
                        </button>
                    </Show>
                    <button
                        class="nge-fields__chip-btn"
                        type="button"
                        disabled={locked()}
                        title={codeTitle(t('Edit this field’s code'))}
                        {...editor.trigger}
                    >
                        {t('Edit code')}
                    </button>
                    <Show when={editor.open()}>
                        <form
                            class="nge-popover nge-fields__editor"
                            aria-label={t('Field code')}
                            {...editor.box}
                            onSubmit={(e) => {
                                e.preventDefault();
                                void apply();
                            }}
                        >
                            <label class="nge-fields__editor-label">
                                {t('Field code')}
                                <input
                                    ref={input}
                                    class="nge-fields__input"
                                    type="text"
                                    dir="ltr"
                                    value={draft()}
                                    spellcheck={false}
                                    autocomplete="off"
                                    onInput={(e) => setDraft(e.currentTarget.value)}
                                />
                            </label>
                            <div class="nge-fields__editor-actions">
                                <button
                                    class="nge-btn"
                                    type="button"
                                    onClick={() => editor.close()}
                                >
                                    {t('Cancel')}
                                </button>
                                <button
                                    class="nge-btn nge-btn--primary"
                                    type="submit"
                                    disabled={draft().trim().length === 0 || locked()}
                                    title={codeTitle(
                                        t(
                                            'Replace the field code (the result updates on the next F9)',
                                        ),
                                    )}
                                >
                                    {t('Apply')}
                                </button>
                            </div>
                        </form>
                    </Show>
                </span>
            )}
        </Show>
    );
};

/** References > Table of Contents. */
export const TocButton: Component = () => {
    const actions = createFieldActions();
    return (
        <button
            class="nge-btn"
            type="button"
            title={actions.tocTitle()}
            disabled={!actions.canInsertToc()}
            onClick={() => void actions.insertToc()}
        >
            <Icon name="contents" />
            <span class="nge-btn__word">{t('Table of Contents')}</span>
        </button>
    );
};

/** References > Update Fields: page numbers, dates, contents, references. */
export const UpdateFieldsButton: Component = () => {
    const actions = createFieldActions();
    return (
        <button
            class="nge-btn"
            type="button"
            title={actions.updateTitle(
                t('Bring the table of contents and every other field up to date (F9)'),
            )}
            disabled={!actions.canUpdate()}
            onClick={() => void actions.update()}
        >
            <Icon name="refresh" />
            <span class="nge-btn__word">{t('Update Fields')}</span>
        </button>
    );
};

export const FieldCodesButton: Component = () => {
    const actions = createFieldActions();
    return (
        <button
            class="nge-btn"
            type="button"
            aria-pressed={actions.codes()}
            data-active={actions.codes()}
            title={t(CODES_TITLE)}
            disabled={!actions.ready()}
            onClick={() => void actions.toggleCodes()}
        >
            <Icon name="field-codes" />
            <span class="nge-btn__word">{t('Field Codes')}</span>
        </button>
    );
};
