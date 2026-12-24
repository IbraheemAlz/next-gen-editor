/**
 * WatermarkMenu — the text or the picture behind every page (issues #860,
 * #934): Word's stock watermarks and their Arabic counterparts, a dialog for
 * any other text and for a picture, and "Remove Watermark". One command per
 * choice, so one undo step; it replaces the watermark there is.
 */
import { createSignal, createUniqueId, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    describePictureNotPasted,
    readPictures,
    type BridgeWatermark,
} from '@nge/core';
import { createMenu } from './createMenu';
import { Dialog } from './Dialog';
import { focusEditorInput } from './focus';
import { Chevron, Icon } from './icons';
import { PICTURE_FILES } from './InsertImageButton';
import { t } from './language';
import { fromHex, toHex } from './pagePalette';
import { protectionGate } from './protectionGate';
import { latestReading, sameWatermark } from './watermarkForm';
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

interface Scale {
    label: string;
    scale: number | undefined;
}
/** Word's sizes of a picture watermark; the first one fills the margins. */
const SCALES: readonly Scale[] = [
    { label: 'Auto', scale: undefined },
    { label: '500%', scale: 5 },
    { label: '200%', scale: 2 },
    { label: '150%', scale: 1.5 },
    { label: '100%', scale: 1 },
    { label: '50%', scale: 0.5 },
];

/** The sizes of a file are rounded. */
const isScale = ({ scale }: Scale, size: number | undefined) =>
    scale === undefined || size === undefined
        ? scale === size
        : Math.abs(scale - size) <= scale / 200;

export const WatermarkMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setWatermark', 'setPictureWatermark');
    const ready = () => state.selection() !== undefined && !gate.locked();
    const current = () => state.pageMarks()?.watermark;
    /** Issue #1347 — how the picture stands that is there. */
    const picture = () => state.pageMarks()?.picture;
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
    const form = createUniqueId();
    const layoutName = createUniqueId();
    const [ofPicture, setOfPicture] = createSignal(false);
    const kindName = createUniqueId();
    const [file, setFile] = createSignal<File>();
    /** Why the chosen file is no picture. */
    const [refusal, setRefusal] = createSignal('');
    /** A size of the document's own stays choosable, like its font. */
    const [scales, setScales] = createSignal(SCALES);
    const [scale, setScale] = createSignal(0);
    const [washout, setWashout] = createSignal(true);
    /** What the dialog opened with: OK over it changes nothing. */
    let opened = { scale: 0, washout: true };
    /** The same of a text watermark; `undefined` where there was none. */
    let openedText: BridgeWatermark | undefined;
    const readings = latestReading<File>();
    const closeDialog = () => {
        readings.drop();
        setDialog(false);
    };
    let fileEl: HTMLInputElement | undefined;

    const apply = async (watermark: BridgeWatermark | undefined) => {
        menu.close();
        closeDialog();
        await cmd.setWatermark(watermark);
        focusEditorInput();
    };

    /** The text watermark the fields describe. */
    const described = (): BridgeWatermark => ({
        text: text().trim(),
        font: font(),
        color: fromHex(color()) ?? SILVER,
        semitransparent: semitransparent(),
        diagonal: diagonal(),
    });

    const openDialog = () => {
        const w = current();
        setText(w?.text ?? '');
        const own = w?.font ?? 'Calibri';
        setFont(own);
        setFonts(FONTS.includes(own) ? FONTS : [own, ...FONTS]);
        setColor(w === undefined ? '#c0c0c0' : toHex(w.color));
        setSemitransparent(w?.semitransparent ?? true);
        setDiagonal(w?.diagonal ?? true);
        openedText = w && described();
        setOfPicture(state.pageMarks()?.picture_watermark === true);
        setFile(undefined);
        setRefusal('');
        const size = picture()?.scale;
        const pale = picture()?.washout ?? true;
        const listed = SCALES.findIndex((s) => isScale(s, size));
        const other = { label: `${Math.round((size ?? 1) * 100)}%`, scale: size };
        setScales(listed < 0 ? [...SCALES, other] : SCALES);
        setScale(listed < 0 ? SCALES.length : listed);
        setWashout(pale);
        opened = { scale: scale(), washout: pale };
        menu.close({ restoreFocus: false });
        setDialog(true);
    };

    /** The picture in the chosen file. It is read again for the command: the
     *  bytes go to the engine, and a refused command would have kept them.
     *  Nothing comes of it when the dialog was closed meanwhile, or another
     *  file chosen. */
    const readChosen = async (chosen: File) => {
        const counts = readings.begin(chosen);
        const { pictures, leftOut } = await readPictures([chosen]);
        if (!counts()) return undefined;
        readings.drop();
        const [why] = leftOut;
        setRefusal(why ? describePictureNotPasted(why) : '');
        setFile(why ? undefined : chosen);
        return pictures[0];
    };

    const applyPicture = async () => {
        const chosen = readings.file() ?? file();
        const image = chosen && (await readChosen(chosen));
        if (chosen && !image) return;
        closeDialog();
        const same = scale() === opened.scale && washout() === opened.washout;
        if (!image && same) return focusEditorInput();
        await cmd.setPictureWatermark(image, {
            scale: scales()[scale()]?.scale,
            washout: washout(),
        });
        focusEditorInput();
    };

    const canApply = () =>
        ofPicture() ? (file() ?? picture()) !== undefined : text().trim() !== '';
    const applyDialog = () => {
        if (!canApply()) return;
        if (ofPicture()) {
            void applyPicture();
            return;
        }
        const watermark = described();
        if (openedText && sameWatermark(watermark, openedText)) {
            closeDialog();
            focusEditorInput();
            return;
        }
        void apply(watermark);
    };

    const isPreset = (p: string) => {
        const w = current();
        return w !== undefined && w.text === p && w.diagonal && w.semitransparent;
    };

    const textFields = () => (
        <>
            <label class="nge-page-marks__field">
                <span>{t('Text')}</span>
                <input
                    class="nge-page-marks__input"
                    type="text"
                    dir="auto"
                    maxlength={200}
                    autocomplete="off"
                    autofocus
                    value={text()}
                    onInput={(e) => setText(e.currentTarget.value)}
                />
            </label>
            <label class="nge-page-marks__field">
                <span>{t('Font')}</span>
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
                <span>{t('Color')}</span>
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
                <span>{t('Semitransparent')}</span>
            </label>
            <fieldset class="nge-page-marks__layout">
                <legend>{t('Layout')}</legend>
                <label class="nge-page-marks__check">
                    <input
                        type="radio"
                        name={layoutName}
                        checked={diagonal()}
                        onChange={() => setDiagonal(true)}
                    />
                    <span>{t('Diagonal')}</span>
                </label>
                <label class="nge-page-marks__check">
                    <input
                        type="radio"
                        name={layoutName}
                        checked={!diagonal()}
                        onChange={() => setDiagonal(false)}
                    />
                    <span>{t('Horizontal')}</span>
                </label>
            </fieldset>
        </>
    );

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Watermark')}
                title={gate.title(t('Watermark'))}
                disabled={!ready()}
                {...menu.trigger}
            >
                <Icon name="watermark" />
                <span class="nge-btn__word">{t('Watermark')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <div class="nge-menu" {...menu.list}>
                    <For each={PRESETS}>
                        {(p) => (
                            <button
                                role="menuitemradio"
                                aria-checked={isPreset(p.text)}
                                class="nge-menu__item"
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
                    <div role="separator" class="nge-menu__separator" />
                    <button
                        role="menuitem"
                        class="nge-menu__item"
                        type="button"
                        onClick={openDialog}
                    >
                        {t('Custom Watermark…')}
                    </button>
                    <button
                        role="menuitem"
                        class="nge-menu__item"
                        type="button"
                        disabled={!hasWatermark()}
                        title={
                            t(hasWatermark()
                                ? 'Remove the watermark from every page'
                                : 'The document has no watermark')
                        }
                        onClick={() => void apply(undefined)}
                    >
                        {t('Remove Watermark')}
                    </button>
                </div>
            </Show>

            <Dialog
                open={dialog()}
                title={t('Watermark')}
                onClose={closeDialog}
                footer={
                    <>
                        <button class="nge-btn" type="button" onClick={closeDialog}>
                            {t('Cancel')}
                        </button>
                        <button
                            class="nge-btn nge-btn--primary"
                            type="submit"
                            form={form}
                            disabled={!canApply()}
                        >
                            {t('OK')}
                        </button>
                    </>
                }
            >
                <form
                    id={form}
                    class="nge-page-marks__form"
                    onSubmit={(e) => {
                        e.preventDefault();
                        applyDialog();
                    }}
                >
                    <fieldset class="nge-page-marks__layout">
                        <legend>{t('Kind')}</legend>
                        <label class="nge-page-marks__check">
                            <input
                                type="radio"
                                name={kindName}
                                checked={!ofPicture()}
                                onChange={() => setOfPicture(false)}
                            />
                            <span>{t('Text watermark')}</span>
                        </label>
                        <label class="nge-page-marks__check">
                            <input
                                type="radio"
                                name={kindName}
                                checked={ofPicture()}
                                onChange={() => setOfPicture(true)}
                            />
                            <span>{t('Picture watermark')}</span>
                        </label>
                    </fieldset>
                    <Show when={ofPicture()} fallback={textFields()}>
                        <div class="nge-page-marks__file">
                            <button
                                class="nge-btn"
                                type="button"
                                onClick={() => fileEl?.click()}
                            >
                                {t('Select Picture…')}
                            </button>
                            <span class="nge-page-marks__file-name" dir="auto">
                                {file()?.name ??
                                    t(picture() ? 'Current picture' : 'No picture chosen')}
                            </span>
                            <input
                                ref={(el) => (fileEl = el)}
                                type="file"
                                aria-label={t('Picture file')}
                                accept={PICTURE_FILES}
                                style={{ display: 'none' }}
                                onChange={(e) => {
                                    const chosen = e.currentTarget.files?.[0];
                                    e.currentTarget.value = '';
                                    if (chosen) void readChosen(chosen);
                                }}
                            />
                        </div>
                        <Show when={refusal()}>
                            <p class="nge-page-marks__refusal" role="alert">
                                {refusal()}
                            </p>
                        </Show>
                        <label class="nge-page-marks__field">
                            <span>{t('Scale')}</span>
                            <select
                                class="nge-page-marks__input"
                                onChange={(e) => setScale(Number(e.currentTarget.value))}
                            >
                                <For each={scales()}>
                                    {(s, i) => (
                                        <option value={i()} selected={i() === scale()}>
                                            {t(s.label)}
                                        </option>
                                    )}
                                </For>
                            </select>
                        </label>
                        <label class="nge-page-marks__check">
                            <input
                                type="checkbox"
                                checked={washout()}
                                onChange={(e) => setWashout(e.currentTarget.checked)}
                            />
                            <span>{t('Washout')}</span>
                        </label>
                    </Show>
                </form>
            </Dialog>
        </div>
    );
};
