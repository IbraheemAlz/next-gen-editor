/**
 * FontPickers — data-driven font-family `<select>` + font-size input.
 *
 * The family list is populated reactively from the `FontRegistry`
 * (`public/fonts.json`), not a hard-coded array — add a font to the
 * manifest and it shows up here with no code change.
 *
 * Selecting a font applies it at once, to what is selected now, and the
 * focus goes back to the document (`choiceList`, issue #1155): what one types
 * next is in it too. A face that is not loaded comes after
 * (`registry.bringFont`), and the page is painted with it then; until that a
 * small sign turns beside the box and the default font draws the text.
 *
 * Both controls reflect the resolved value at the caret on selection
 * change so the indicator matches Word / Google Docs behaviour.
 *
 * Issue #423 — the family shown is the one the caret's script slot
 * RESOLVES to (`state.slotFormats()` / `resolvedFontLatin()` /
 * `resolvedFontCs()`: the run's name → its theme binding → the style
 * chain → docDefaults → the layout default), for the slot the caret's
 * own text reads (`caretFontSlot()` — the complex-script slot inside
 * Arabic text). A theme font carries a subtle "(theme)" marker; a family
 * the registry does not ship (Word's Calibri) still shows by name, as a
 * disabled placeholder option, instead of silently showing the first
 * registry font. Picks stay "Both" slots (Word's ribbon); per-slot picks
 * live in the Font dialog (issue #420), opened by `FontDialogButton`.
 *
 * Issue #329 — a family the editor does not ship but lays out with a
 * substitute (`fontSource() === 'Substituted'`: Calibri shown with
 * Carlito) keeps its own name and carries the substitute's name as the
 * marker, "(Carlito)". Issue #474 — when a theme binding named that
 * family (`font_source.*_from_theme`, which `Substituted` alone cannot
 * say) the marker keeps the origin: "(theme → Carlito)". The box shows the
 * marker as a small sign with those words behind it (issue #863).
 *
 * Issues #1306 / #1307 — under the editor's fonts stand those inside the open
 * document and the user's own (`FontOptions`), and at the end "Add a font…",
 * which opens `OwnFontsDialog`.
 */
import {
    createSignal,
    createMemo,
    createEffect,
    For,
    onCleanup,
    onMount,
    Show,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    formatShortcutLabel,
    onUiRequest,
    requestUi,
    useEngine,
    useFontRegistry,
    withShortcut,
} from '@nge/core';
import { choiceList } from './choiceList';
import { createDraftInput } from './createDraftInput';
import { focusEditorInput } from './focus';
import { slotFromTheme, substituteMarker, substituteMarkerTitle } from './fontSourceMarkers';
import { FontDialog } from './FontDialog';
import { FontOptions } from './FontOptions';
import { Icon } from './icons';
import { t } from './language';
import { leaveOnPress } from './leaveOnPress';
import { markOnClick } from './markOnClick';
import { showNumber } from './numberKeys';
import { OwnFontsDialog } from './OwnFontsDialog';
import { protectionGate } from './protectionGate';
import { typedDecimal } from './typedNumber';
import './FontPickers.css';

/** Word's list — the sizes Ctrl+Shift+> / < walk (`engine::FONT_SIZE_LIST`,
 *  issue #848). */
const FONT_SIZES = [8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36, 48, 72];
/** The row that opens `OwnFontsDialog`. */
const ADD_FONT = '+';
const SIZE_KEYS = {
    larger: formatShortcutLabel('font-larger') ?? '',
    smaller: formatShortcutLabel('font-smaller') ?? '',
};

export const FontPickers: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const registry = useFontRegistry();
    /* Issue #420 — the per-script-slot Font dialog. */
    const [dialogOpen, setDialogOpen] = createSignal(false);
    const [ownFontsOpen, setOwnFontsOpen] = createSignal(false);

    const ready = createMemo(() => state.selection() !== undefined);
    /* Issue #449 - family / size / the Font dialog all send APPLY_FORMATTING,
       which read-only, comments-only and forms protection refuse. */
    const gate = protectionGate(state, 'setFontFamily', 'setFontSize', 'setSlotFormats');
    /* Issue #848 — Ctrl+D opens the dialog where its button would. */
    onCleanup(
        onUiRequest(useEngine(), 'font-dialog', () => {
            if (ready() && !gate.locked()) setDialogOpen(true);
        }),
    );
    /* Issue #423 — the slot the caret's text reads, and its resolution. */
    const slotKey = () =>
        state.caretFontSlot() === 'ComplexScript' ? 'complex_script' : 'latin';
    const currentFamily = () =>
        state.slotFormats()?.[slotKey()].font_family ||
        state.attrsAtCaret()?.font_family ||
        '';
    const resolvedName = () =>
        (slotKey() === 'complex_script' ? state.resolvedFontCs() : state.resolvedFontLatin()) ??
        currentFamily();
    /* Issue #474 — a theme binding named the family, even when it is then
       substituted (`Substituted` hides the origin; the flag keeps it). */
    const fromTheme = () => slotFromTheme(state.fontSource(), slotKey());
    /* Issue #329 — the face standing in for the resolved family, when the
       engine substitutes it (`undefined` otherwise). */
    const standIn = createMemo(() => {
        if (state.fontSource()?.[slotKey()] !== 'Substituted') return undefined;
        const slot = slotKey() === 'complex_script' ? 'ComplexScript' : 'Latin';
        const key = (n: string) => n.trim().toLowerCase().replace(/[\s_-]+/g, ' ');
        const found = state
            .fontSubstitutions()
            .find((s) => s.slot === slot && key(s.family) === key(resolvedName()));
        return found?.substitute ?? 'substituted';
    });
    /* Issue #932 — the font of the program's own new documents is not called
       replaced: its letters are as wide here as in Word. The tooltip says
       what draws it. (A theme that names it is somebody else's document.) */
    const ownFont = () => !fromTheme() && registry.documentFont()?.id === currentFamily();
    const substitute = () => (ownFont() ? undefined : standIn());
    const inRegistry = () => registry.offers(currentFamily());
    /* Issue #773 — a selection holding several sizes / families shows a
       BLANK box (Word), never the first character's value: entering that
       value must still change the box, so it applies to every run. */
    const sizeMixed = () => state.attrsMixed()?.font_size === true;
    const familyMixed = () => state.attrsMixed()?.font_family === true;
    const currentSize = () => (sizeMixed() ? '' : (state.attrsAtCaret()?.font_size ?? 12));

    /* The select's value is synced in a USER effect, which Solid runs
       after every DOM binding of the same update: a `value={…}` binding
       could run before the placeholder option's own `value` changed
       (Arial → Times New Roman, both unshipped) and leave nothing
       selected. */
    let familyEl: HTMLSelectElement | undefined;
    const showFamily = () => {
        /* Issue #773 — mixed: no option selected (a blank box), so picking
           ANY family, the first run's included, is a change. */
        const id = familyMixed() ? '' : currentFamily();
        registry.fonts();
        registry.groups();
        inRegistry();
        if (!familyEl) return;
        if (id === '') familyEl.selectedIndex = -1;
        else if (familyEl.value !== id) familyEl.value = id;
    };
    createEffect(showFamily);

    const pending = () => registry.stateOf(currentFamily()) === 'loading';
    const applyFamily = async (id: string, stepping: boolean) => {
        if (id === ADD_FONT) {
            showFamily();
            /* The list hands the focus to the document as it closes; the box
               takes it from there. A key that only steps opens nothing. */
            if (!stepping) setTimeout(() => setOwnFontsOpen(true));
            return;
        }
        if (!ready() || !id) return;
        void registry.bringFont(id);
        await cmd.setFontFamily(registry.nameOf(id));
        /* A refused one does not stay in the box. */
        showFamily();
    };
    const applySize = async (pt: number) => {
        /* 0 or less: the engine refuses it, and the toast says so. */
        if (!ready() || !Number.isFinite(pt)) return;
        await cmd.setFontSize(pt);
    };

    /* Issue #838 — the text being typed in the size box wins over the
       engine's replies: a reply landing between two digits used to put the
       caret's old size back (28 stayed 24, or read 248). So there is no
       `value={…}` binding; the engine's size is written only while nobody is
       editing. Sizes go in half points, as `<w:sz>` and the Font dialog do. */
    let sizeEl: HTMLInputElement | undefined;
    const sizeDraft = createDraftInput((raw) =>
        applySize(Math.round(typedDecimal(raw) * 2) / 2),
    );
    createEffect(() => {
        const engineSize = String(currentSize());
        if (!sizeDraft.editing() && sizeEl) showNumber(sizeEl, engineSize);
    });
    leaveOnPress(() => sizeEl, sizeDraft.editing);
    markOnClick(() => sizeEl);
    /* Enter and Escape give the focus back themselves. The `change` that
       their blur() fires must not apply the text a second time (Enter) or at
       all (Escape). */
    let handingBack = false;
    const handBack = (el: HTMLInputElement) => {
        handingBack = true;
        el.blur();
        handingBack = false;
        focusEditorInput();
    };
    /* A size picked from the list of the box is a choice like one of
       `choiceList`: the one change that comes while no key or button is down.
       A step of the arrows has one, and one goes on stepping. */
    let held = false;
    const release = () => {
        held = false;
    };
    /* The arrows tell their last step after the button came up. */
    const letGo = () => setTimeout(release);
    onMount(() => window.addEventListener('pointerup', letGo, true));
    onCleanup(() => window.removeEventListener('pointerup', letGo, true));

    /* Issues #423 / #329 — what the name alone does not say. */
    const Origin: Component<{ kind: 'theme' | 'substituted'; title: string; text: string }> = (
        p,
    ) => (
        <span
            class="nge-font__source"
            data-nge-font-source={p.kind}
            data-nge-font-theme={p.kind === 'substituted' && fromTheme() ? '' : undefined}
            title={p.title}
        >
            <Icon name="info" size={14} />
            <span class="nge-font__origin">{p.text}</span>
        </span>
    );

    return (
        <div class="nge-font" data-pending={pending()}>
            <div class="nge-font__familywrap">
                <select
                    ref={familyEl}
                    class="nge-select nge-font__family"
                    aria-label={t('Font family')}
                    aria-busy={pending()}
                    disabled={!ready() || gate.locked()}
                    data-nge-mixed={familyMixed() ? '' : undefined}
                    title={
                        gate.refusal()?.title ??
                        (substitute()
                            ? t(
                                  fromTheme()
                                      ? '{font} — from the document theme, not installed; laid out with {substitute}'
                                      : '{font} — not installed; laid out with {substitute}',
                                  { font: resolvedName(), substitute: substitute() ?? '' },
                              )
                            : fromTheme()
                              ? t('{font} — from the document theme', { font: resolvedName() })
                              : standIn()
                                ? t('{font} — drawn with {substitute}', {
                                      font: resolvedName(),
                                      substitute: standIn() ?? '',
                                  })
                                : t('Font family'))
                    }
                    data-nge-command="APPLY_FORMATTING"
                    {...choiceList((id, stepping) => void applyFamily(id, stepping))}
                >
                    {/* Issue #423 — a resolved family the registry does not
                        ship (a theme's Calibri) shows by name; it cannot be
                        picked (no bytes to load), only displayed. */}
                    <Show when={!familyMixed() && currentFamily() !== '' && !inRegistry()}>
                        <option value={currentFamily()} disabled data-nge-resolved-font="">
                            {resolvedName()}
                        </option>
                    </Show>
                    <FontOptions marked />
                    <option value={ADD_FONT}>{t('Add a font…')}</option>
                </select>
                <Show when={pending()}>
                    <span class="nge-font__spinner" aria-hidden="true" />
                </Show>
                <Show when={!pending() && fromTheme() && !substitute()}>
                    <Origin
                        kind="theme"
                        title={t('This font comes from the document theme')}
                        text={t('(theme)')}
                    />
                </Show>
                <Show when={!pending() && substitute()}>
                    {(sub) => (
                        <Origin
                            kind="substituted"
                            title={substituteMarkerTitle(resolvedName(), sub(), fromTheme())}
                            text={substituteMarker(sub(), fromTheme())}
                        />
                    )}
                </Show>
            </div>
            <input
                ref={sizeEl}
                class="nge-font__size"
                type="number"
                data-nge-typed=""
                min="4"
                max="400"
                step="any"
                aria-label={t('Font size (pt)')}
                disabled={!ready() || gate.locked()}
                data-nge-mixed={sizeMixed() ? '' : undefined}
                placeholder={sizeMixed() ? '—' : undefined}
                title={gate.title(
                    t(
                        sizeMixed()
                            ? 'Font size in points — the selection holds several sizes ({larger} larger, {smaller} smaller)'
                            : 'Font size in points ({larger} larger, {smaller} smaller)',
                        SIZE_KEYS,
                    ),
                )}
                onInput={() => sizeDraft.typed()}
                onChange={(e) => {
                    if (handingBack) return;
                    void sizeDraft.commit(e.currentTarget.value);
                    if (!held && document.activeElement === e.currentTarget) {
                        handBack(e.currentTarget);
                    }
                }}
                onBlur={() => {
                    held = false;
                    sizeDraft.left();
                }}
                onPointerDown={() => (held = true)}
                onKeyUp={release}
                onKeyDown={(e) => {
                    held = true;
                    /* Word: Enter applies the size and returns to the document,
                       also when the box already showed it (issue #609: the
                       selection may hold a paragraph mark of another size);
                       Escape puts the old size back and returns. */
                    if (e.key === 'Enter') {
                        e.preventDefault();
                        void sizeDraft.commit(e.currentTarget.value);
                        handBack(e.currentTarget);
                    } else if (e.key === 'Escape') {
                        e.preventDefault();
                        sizeDraft.drop();
                        handBack(e.currentTarget);
                    }
                }}
                list="nge-font-sizes"
            />
            <datalist id="nge-font-sizes">
                <For each={FONT_SIZES}>{(s) => <option value={s.toString()} />}</For>
            </datalist>
            <FontDialog open={dialogOpen()} onClose={() => setDialogOpen(false)} />
            <OwnFontsDialog open={ownFontsOpen()} onClose={() => setOwnFontsOpen(false)} />
        </div>
    );
};

/** Opens the Font dialog, which `FontPickers` holds. */
export const FontDialogButton: Component = () => {
    const engine = useEngine();
    const state = createEditorState();
    const gate = protectionGate(state, 'setFontFamily', 'setFontSize', 'setSlotFormats');
    return (
        <button
            class="nge-btn nge-font__more"
            type="button"
            aria-haspopup="dialog"
            aria-label={t('Font dialog: format Latin and complex-script text separately')}
            title={gate.title(
                withShortcut(
                    t('Font… — family, size, bold and italic for Latin text and for complex scripts (Arabic, Hebrew, …) separately'),
                    'font-dialog',
                ),
            )}
            disabled={state.selection() === undefined || gate.locked()}
            data-nge-command="APPLY_FORMATTING"
            onClick={() => requestUi(engine, 'font-dialog')}
        >
            <Icon name="font" />
            {t('Font…')}
        </button>
    );
};
