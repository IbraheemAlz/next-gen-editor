/**
 * WatermarkMenu — the text behind every page (issue #860): Word's stock
 * watermarks and their Arabic counterparts, a dialog for any other text, and
 * "Remove Watermark". One `SET_WATERMARK` per choice, so one undo step; it
 * replaces the watermark there is.
 */
import { createSignal, createUniqueId, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type BridgeWatermark } from '@nge/core';
import { createMenu } from './createMenu';
import { Dialog } from './Dialog';
import { focusEditorInput } from './focus';
import { fromHex, toHex } from './pagePalette';
import { protectionGate } from './protectionGate';
import './PageMarks.css';

/** Word's silver. */
const SILVER = { r: 0xc0, g: 0xc0, b: 0xc0, a: 255 };

const PRESETS: readonly { text: string; font: string; lang: string }[] = [
    { text: 'DRAFT', font: 'Calibri', lang: 'en' },
    { text: 'CONFIDENTIAL', font: 'Calibri', lang: 'en' },
    { text: 'DO NOT COPY', font: 'Calibri', lang: 'en' },
    { text: 'مسودة', font: 'Arial', lang: 'ar' },
    { text: 'سري', font: 'Arial', lang: 'ar' },
    { text: 'ممنوع النسخ', font: 'Arial', lang: 'ar' },
];

/** The families the dialog offers: what the editor can draw. */
const FONTS = [
    'Calibri',
    'Arial',
    'Times New Roman',
    'Cambria',
    'Amiri',
    'Noto Naskh Arabic',
    'Cairo',
    'Scheherazade New',
];

export const WatermarkMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setWatermark');
    const ready = () => state.selection() !== undefined && !gate.locked();
    const current = () => state.pageMarks()?.watermark;
    /** A text or a picture (Word's "Picture watermark"). */
    const hasWatermark = () =>
        current() !== undefined || state.pageMarks()?.picture_watermark === true;

    const [dialog, setDialog] = createSignal(false);
    const [text, setText] = createSignal('');
    const [font, setFont] = createSignal('Calibri');
    /** A document's own family stays choosable while the dialog is open. */
    const [fonts, setFonts] = createSignal(FONTS);
    const [color, setColor] = createSignal('#c0c0c0');
    const [semitransparent, setSemitransparent] = createSignal(true);
    const [diagonal, setDiagonal] = createSignal(true);
    const layoutName = createUniqueId();

    const apply = async (watermark: BridgeWatermark | undefined) => {
        menu.close();
        setDialog(false);
        await cmd.setWatermark(watermark);
        focusEditorInput();
    };

    const openDialog = () => {
        const w = current();
        setText(w?.text ?? '');
        const own = w?.font ?? 'Calibri';
        setFont(own);
        setFonts(FONTS.includes(own) ? FONTS : [own, ...FONTS]);
        setColor(w === undefined ? '#c0c0c0' : toHex(w.color));
        setSemitransparent(w?.semitransparent ?? true);
        setDiagonal(w?.diagonal ?? true);
        menu.close({ restoreFocus: false });
        setDialog(true);
    };

    const canApply = () => text().trim() !== '';
    const applyDialog = () => {
        if (!canApply()) return;
        void apply({
            text: text().trim(),
            font: font(),
            color: fromHex(color()) ?? SILVER,
            semitransparent: semitransparent(),
            diagonal: diagonal(),
        });
    };

    const isPreset = (p: string) => {
        const w = current();
        return w !== undefined && w.text === p && w.diagonal && w.semitransparent;
    };

    return (
        <div class="nge-page-marks">
            <button
                class="nge-btn nge-page-marks__btn"
                type="button"
                aria-label="Watermark"
                title={gate.title('Watermark')}
                disabled={!ready()}
                {...menu.trigger}
            >
                <span class="nge-page-marks__icon" aria-hidden="true">
                    A
                </span>
                <span>Watermark</span>
                <span aria-hidden="true">▾</span>
            </button>
            <Show when={menu.open()}>
                <div class="nge-page-marks__menu" {...menu.list}>
                    <For each={PRESETS}>
                        {(p) => (
                            <button
                                role="menuitemradio"
                                aria-checked={isPreset(p.text)}
                                class="nge-page-marks__item"
                                type="button"
                                lang={p.lang}
                                onClick={() =>
                                    void apply({
                                        text: p.text,
                                        font: p.font,
                                        color: SILVER,
                                        semitransparent: true,
                                        diagonal: true,
                                    })
                                }
                            >
                                {p.text}
                            </button>
                        )}
                    </For>
                    <div role="separator" class="nge-page-marks__sep" />
                    <button
                        role="menuitem"
                        class="nge-page-marks__item"
                        type="button"
                        onClick={openDialog}
                    >
                        Custom Watermark…
                    </button>
                    <button
                        role="menuitem"
                        class="nge-page-marks__item"
                        type="button"
                        disabled={!hasWatermark()}
                        title={
                            hasWatermark()
                                ? 'Remove the watermark from every page'
                                : 'The document has no watermark'
                        }
                        onClick={() => void apply(undefined)}
                    >
                        Remove Watermark
                    </button>
                </div>
            </Show>

            <Dialog
                open={dialog()}
                title="Watermark"
                onClose={() => setDialog(false)}
                footer={
                    <>
                        <button class="nge-btn" type="button" onClick={() => setDialog(false)}>
                            Cancel
                        </button>
                        <button
                            class="nge-btn nge-btn--primary"
                            type="button"
                            disabled={!canApply()}
                            onClick={applyDialog}
                        >
                            OK
                        </button>
                    </>
                }
            >
                <div class="nge-page-marks__form">
                    <label class="nge-page-marks__field">
                        <span>Text</span>
                        <input
                            class="nge-page-marks__input"
                            type="text"
                            dir="auto"
                            maxlength={200}
                            autocomplete="off"
                            autofocus
                            value={text()}
                            onInput={(e) => setText(e.currentTarget.value)}
                            onKeyDown={(e) => {
                                if (e.key !== 'Enter') return;
                                e.preventDefault();
                                applyDialog();
                            }}
                        />
                    </label>
                    <label class="nge-page-marks__field">
                        <span>Font</span>
                        <select
                            class="nge-page-marks__input"
                            value={font()}
                            onChange={(e) => setFont(e.currentTarget.value)}
                        >
                            <For each={fonts()}>
                                {(f) => <option value={f}>{f}</option>}
                            </For>
                        </select>
                    </label>
                    <label class="nge-page-marks__field">
                        <span>Color</span>
                        <input
                            class="nge-page-marks__color"
                            type="color"
                            value={color()}
                            onInput={(e) => setColor(e.currentTarget.value)}
                        />
                    </label>
                    <label class="nge-page-marks__check">
                        <input
                            type="checkbox"
                            checked={semitransparent()}
                            onChange={(e) => setSemitransparent(e.currentTarget.checked)}
                        />
                        <span>Semitransparent</span>
                    </label>
                    <fieldset class="nge-page-marks__layout">
                        <legend>Layout</legend>
                        <label class="nge-page-marks__check">
                            <input
                                type="radio"
                                name={layoutName}
                                checked={diagonal()}
                                onChange={() => setDiagonal(true)}
                            />
                            <span>Diagonal</span>
                        </label>
                        <label class="nge-page-marks__check">
                            <input
                                type="radio"
                                name={layoutName}
                                checked={!diagonal()}
                                onChange={() => setDiagonal(false)}
                            />
                            <span>Horizontal</span>
                        </label>
                    </fieldset>
                </div>
            </Dialog>
        </div>
    );
};
