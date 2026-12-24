/**
 * PageSetupDialog — modal editor for the section containing the caret: its
 * paper (issue #863) and orientation (`<w:pgSz>`), its direction
 * (`<w:sectPr><w:bidi/>`, issue #705) and the four margins (`<w:pgMar>`);
 * and, for the whole document, mirrored margins (`<w:mirrorMargins/>`, issue
 * #610: Word's "Multiple pages"), which name the side margins Inside and
 * Outside.
 *
 * Opens with the section's own values, read back through
 * `createEditorState().sectionGeometry()` (1-inch margins before the engine
 * has reported a section). Margins stay the exact points they are until the
 * user edits them; the fields only SHOW them, rounded, in the chosen unit
 * (`measure.ts`).
 *
 * Apply sends what the user changed and nothing else, in ONE command
 * (`Command::SetPageSetup`): one visit is one undo step (issue #874), and an
 * Apply without a change leaves the document alone (issue #812).
 */
import { createSignal, createEffect, For, on, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type Direction,
    type PageOrientation,
} from '@nge/core';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { PageIcon } from './layoutIcons';
import {
    marginsFit,
    sectionMargins,
    sectionPage,
    sideLabel,
    type Margins,
} from './marginPresets';
import { measureLabel, PT_PER_INCH, type MeasureUnit } from './measure';
import { MeasureField } from './MeasureField';
import { changedParts, orientationOf, turned, type PageSetup } from './pageSetupModel';
import { PAPERS, paperOf, type Sides } from './paperSizes';

/** Word's largest margin and page side, 22 in, and its shortest side, 0.1 in
 *  (`engine::point_bounds`). */
const MAX_PT = 22 * PT_PER_INCH;
const MIN_SIDE_PT = 0.1 * PT_PER_INCH;

export interface PageSetupDialogProps {
    open: boolean;
    onClose: () => void;
    /** Default margin width (inches) when the dialog opens. */
    defaultMarginInches?: number;
    /** What has the focus as the dialog opens. Default: its first control. */
    startAt?: PageSetupPart;
}

/** `margins`: "Custom Margins" in the Margins menu; `paper`: "More Paper
 *  Sizes" in the Size menu. */
export type PageSetupPart = 'page' | 'margins' | 'paper';

const SIDES: readonly { side: keyof Margins; label: (mirrored: boolean) => string }[] = [
    { side: 'top', label: () => 'Top' },
    { side: 'bottom', label: () => 'Bottom' },
    { side: 'left', label: (mirrored) => sideLabel('left', mirrored) },
    { side: 'right', label: (mirrored) => sideLabel('right', mirrored) },
];

const PAGE_SIDES: readonly { side: keyof Sides; label: string }[] = [
    { side: 'width', label: 'Width' },
    { side: 'height', label: 'Height' },
];

const ORIENTATIONS: readonly PageOrientation[] = ['Portrait', 'Landscape'];

const A4 = PAPERS.find((p) => p.id === 'a4')!;

export const PageSetupDialog: Component<PageSetupDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const uniform = (): Margins => {
        const pt = (props.defaultMarginInches ?? 1) * PT_PER_INCH;
        return { top: pt, right: pt, bottom: pt, left: pt };
    };
    const [unit, setUnit] = createSignal<MeasureUnit>('in');
    /** The section as the dialog found it. */
    const [before, setBefore] = createSignal<PageSetup>({
        page: A4,
        direction: 'Ltr',
        margins: uniform(),
        mirrorMargins: false,
    });
    const [page, setPage] = createSignal<Sides>(A4);
    /** "Custom size" was chosen: the paper is the sides the user will enter. */
    const [custom, setCustom] = createSignal(false);
    const [direction, setDirection] = createSignal<Direction>('Ltr');
    const [margins, setMargins] = createSignal<Margins>(uniform());
    const [mirrorMargins, setMirrorMargins] = createSignal(false);
    const [error, setError] = createSignal('');
    const [busy, setBusy] = createSignal(false);
    /* An entry refused by the very key or press that also applies keeps the
       dialog open: the user has not seen yet that the value went back. */
    let refused = false;
    const newPress = () => (refused = false);

    /* Seeded once per opening: a selection event that arrives while the
       dialog is open must not take the user's entries away. */
    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                const g = state.sectionGeometry();
                const found: PageSetup = {
                    page: g ? sectionPage(g) : A4,
                    direction: g?.direction ?? 'Ltr',
                    margins: g ? sectionMargins(g) : uniform(),
                    mirrorMargins: g?.mirror_margins ?? false,
                };
                setBefore(found);
                setUnit('in');
                setPage(found.page);
                setCustom(false);
                setDirection(found.direction);
                setMargins(found.margins);
                setMirrorMargins(found.mirrorMargins);
                setError('');
                newPress();
            },
        ),
    );

    const editMargins = (next: Margins) => {
        setMargins(next);
        setError('');
    };
    const editPage = (next: Sides) => {
        setPage(next);
        setCustom(false);
        setError('');
    };
    const range = (least: number) =>
        `from ${measureLabel(least, unit())} to ${measureLabel(MAX_PT, unit())}`;
    let widthRow: HTMLDivElement | undefined;
    const choosePaper = (id: string) => {
        const paper = PAPERS.find((p) => p.id === id);
        if (paper) {
            /* The sheet lies the way the page does. */
            const { width, height } = paper;
            editPage(turned({ width, height }, orientationOf(page())));
        } else {
            setCustom(true);
            widthRow?.querySelector('input')?.select();
        }
    };

    const apply = async () => {
        if (refused || busy()) return;
        const patch = changedParts(before(), {
            page: page(),
            direction: direction(),
            margins: margins(),
            mirrorMargins: mirrorMargins(),
        });
        if (!patch) {
            props.onClose();
            return;
        }
        /* An exact margin of a Word file (below zero there) arrives as the
           distance it is and stays exact while that distance goes back
           (issue #872). */
        const g = state.sectionGeometry();
        const moved = patch.orientation ?? patch.paper ?? patch.margins;
        if (g && moved && !marginsFit(g, margins(), page())) {
            setError('These margins leave no room for text on this page. Make them smaller.');
            return;
        }
        setBusy(true);
        try {
            const evt = await cmd.setPageSetupAtCaret(patch);
            if (evt.type === 'ERROR') setError(refusalText(evt));
            else props.onClose();
        } catch (e) {
            setError(String(e));
        } finally {
            setBusy(false);
        }
    };

    return (
        <Dialog
            open={props.open}
            title="Page Setup"
            description="Paper, direction and margins of the section containing the caret. Mirrored margins are for the whole document."
            onClose={props.onClose}
            size="md"
            footer={
                <>
                    <button
                        class="nge-btn"
                        type="button"
                        onClick={() => editMargins(uniform())}
                    >
                        Reset to default
                    </button>
                    <button class="nge-btn" type="button" onClick={props.onClose}>
                        Cancel
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form="nge-page-setup"
                        disabled={busy()}
                        onPointerDown={newPress}
                        onKeyDown={newPress}
                    >
                        Apply
                    </button>
                </>
            }
        >
            <form
                id="nge-page-setup"
                class="nge-form"
                noValidate
                onKeyDown={newPress}
                onSubmit={(e) => {
                    e.preventDefault();
                    void apply();
                }}
            >
                <div class="nge-form__row">
                    <label class="nge-form__label" for="nge-page-paper">Paper size</label>
                    <select
                        id="nge-page-paper"
                        class="nge-form__select"
                        value={custom() ? 'custom' : (paperOf(page())?.id ?? 'custom')}
                        autofocus={props.startAt === 'paper'}
                        onChange={(e) => choosePaper(e.currentTarget.value)}
                    >
                        <For each={PAPERS}>{(p) => <option value={p.id}>{p.label}</option>}</For>
                        <option value="custom">Custom size</option>
                    </select>
                </div>

                <div class="nge-form__grid-4" ref={widthRow}>
                    <For each={PAGE_SIDES}>
                        {({ side, label }) => (
                            <div class="nge-form__inline">
                                <label class="nge-form__label" for={`nge-page-${side}`}>
                                    {label} ({unit()})
                                </label>
                                <MeasureField
                                    id={`nge-page-${side}`}
                                    title={`Enter a side ${range(MIN_SIDE_PT)}`}
                                    value={page()[side]}
                                    unit={unit()}
                                    min={MIN_SIDE_PT}
                                    max={MAX_PT}
                                    onCommit={(pt) => editPage({ ...page(), [side]: pt })}
                                    onReject={() => {
                                        refused = true;
                                        setError(`Enter a side ${range(MIN_SIDE_PT)}.`);
                                    }}
                                />
                            </div>
                        )}
                    </For>
                </div>

                <div class="nge-form__row">
                    <span class="nge-form__label">Orientation</span>
                    <div class="nge-form__radiogroup" role="radiogroup" aria-label="Orientation">
                        <For each={ORIENTATIONS}>
                            {(orientation) => {
                                const chosen = () => orientationOf(page()) === orientation;
                                return (
                                    <button
                                        type="button"
                                        role="radio"
                                        class="nge-form__radio"
                                        aria-checked={chosen()}
                                        data-selected={chosen()}
                                        onClick={() => setPage(turned(page(), orientation))}
                                    >
                                        <PageIcon
                                            landscape={orientation === 'Landscape'}
                                            size={16}
                                        />
                                        <span>{orientation}</span>
                                    </button>
                                );
                            }}
                        </For>
                    </div>
                </div>

                {/* Issue #705 — which side the section's first column is on.
                    Paragraphs keep their own direction (the toolbar's). */}
                <div class="nge-form__row">
                    <span class="nge-form__label">Section direction</span>
                    <div
                        class="nge-form__radiogroup"
                        role="radiogroup"
                        aria-label="Section direction"
                    >
                        <button
                            type="button"
                            role="radio"
                            class="nge-form__radio"
                            title="The first column is on the left"
                            aria-checked={direction() === 'Ltr'}
                            data-selected={direction() === 'Ltr'}
                            onClick={() => setDirection('Ltr')}
                        >
                            <span aria-hidden="true">→</span>
                            <span>Left-to-right</span>
                        </button>
                        <button
                            type="button"
                            role="radio"
                            class="nge-form__radio"
                            title="The first column is on the right"
                            aria-checked={direction() === 'Rtl'}
                            data-selected={direction() === 'Rtl'}
                            onClick={() => setDirection('Rtl')}
                        >
                            <span aria-hidden="true">←</span>
                            <span>Right-to-left</span>
                        </button>
                    </div>
                </div>

                {/* Issue #610 — Word's "Multiple pages". */}
                <div class="nge-form__row">
                    <label class="nge-form__label" for="nge-page-multiple">Multiple pages</label>
                    <select
                        id="nge-page-multiple"
                        class="nge-form__select"
                        title="Mirror margins: for a document printed on both sides, the inside margin is at the binding of every page"
                        value={mirrorMargins() ? 'mirror' : 'normal'}
                        onChange={(e) => setMirrorMargins(e.currentTarget.value === 'mirror')}
                    >
                        <option value="normal">Normal</option>
                        <option value="mirror">Mirror margins</option>
                    </select>
                </div>

                <div class="nge-form__row">
                    <label class="nge-form__label" for="nge-page-unit">Units</label>
                    <select
                        id="nge-page-unit"
                        class="nge-form__select"
                        value={unit()}
                        onChange={(e) => setUnit(e.currentTarget.value as MeasureUnit)}
                    >
                        <option value="in">Inches</option>
                        <option value="pt">Points</option>
                    </select>
                </div>

                <div role="group" aria-label="Margins">
                    <div class="nge-form__sublabel">Margins ({unit()})</div>
                    <div class="nge-form__grid-4">
                        <For each={SIDES}>
                            {({ side, label }) => (
                                <div class="nge-form__inline">
                                    <label class="nge-form__label" for={`nge-margin-${side}`}>
                                        {label(mirrorMargins())}
                                    </label>
                                    <MeasureField
                                        id={`nge-margin-${side}`}
                                        title={`Enter a margin ${range(0)}`}
                                        value={margins()[side]}
                                        unit={unit()}
                                        min={0}
                                        max={MAX_PT}
                                        autofocus={side === 'top' && props.startAt === 'margins'}
                                        onCommit={(pt) =>
                                            editMargins({ ...margins(), [side]: pt })
                                        }
                                        onReject={() => {
                                            refused = true;
                                            setError(`Enter a margin ${range(0)}.`);
                                        }}
                                    />
                                </div>
                            )}
                        </For>
                    </div>
                </div>

                <p class="nge-form__message" role="alert">
                    <bdi>{error()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
