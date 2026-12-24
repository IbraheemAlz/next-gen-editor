/**
 * PageSetupDialog — modal editor for the section containing the caret:
 * orientation (`Command::SetPageOrientation`, `<w:pgSz>`), the section's
 * direction (`Command::SetSectionDirection`, `<w:sectPr><w:bidi/>`, issue
 * #705) and the four margins (`Command::SetPageMargins`, `<w:pgMar>`).
 *
 * Opens with the section's own values, read back through
 * `createEditorState().sectionGeometry()` (1-inch margins before the engine
 * has reported a section). Margins stay the exact points they are until the
 * user edits them; the fields only SHOW them, rounded, in the chosen unit
 * (`measure.ts`).
 *
 * Apply sends what the user changed and nothing else: a changed setting is
 * one undo step, and an Apply without a change leaves the document alone
 * (issue #812).
 */
import { createSignal, createEffect, For, on, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type Direction,
    type Event,
    type PageOrientation,
} from '@nge/core';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { marginsFit, sameMargins, sectionMargins, type Margins } from './marginPresets';
import { measureLabel, PT_PER_INCH, type MeasureUnit } from './measure';
import { MeasureField } from './MeasureField';

/** Word's largest margin, 22 in (`engine::point_bounds`). */
const MAX_MARGIN_PT = 22 * PT_PER_INCH;

export interface PageSetupDialogProps {
    open: boolean;
    onClose: () => void;
    /** Default margin width (inches) when the dialog opens. */
    defaultMarginInches?: number;
    /** What has the focus as the dialog opens: its first control, or the
     *  margins ("Custom Margins" in the Margins menu). */
    startAt?: 'page' | 'margins';
}

interface PageSetup {
    orientation: PageOrientation;
    direction: Direction;
    margins: Margins;
}

const SIDES: readonly { side: keyof Margins; label: string }[] = [
    { side: 'top', label: 'Top' },
    { side: 'bottom', label: 'Bottom' },
    { side: 'left', label: 'Left' },
    { side: 'right', label: 'Right' },
];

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
        orientation: 'Portrait',
        direction: 'Ltr',
        margins: uniform(),
    });
    const [orientation, setOrientation] = createSignal<PageOrientation>('Portrait');
    const [direction, setDirection] = createSignal<Direction>('Ltr');
    const [margins, setMargins] = createSignal<Margins>(uniform());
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
                    orientation: g?.orientation ?? 'Portrait',
                    direction: g?.direction ?? 'Ltr',
                    margins: g ? sectionMargins(g) : uniform(),
                };
                setBefore(found);
                setUnit('in');
                setOrientation(found.orientation);
                setDirection(found.direction);
                setMargins(found.margins);
                setError('');
                newPress();
            },
        ),
    );

    const editMargins = (next: Margins) => {
        setMargins(next);
        setError('');
    };
    const marginRange = () =>
        `from ${measureLabel(0, unit())} to ${measureLabel(MAX_MARGIN_PT, unit())}`;

    const apply = async () => {
        if (refused || busy()) return;
        const from = before();
        const turned = orientation() !== from.orientation;
        const newMargins = !sameMargins(margins(), from.margins);
        const g = state.sectionGeometry();
        /* All of it before anything is sent: the page would be turned already
           when the engine refused the margins. A Word file can hold a
           negative top or bottom margin, which the command does not take. */
        if (newMargins && SIDES.some(({ side }) => margins()[side] < 0)) {
            setError(`Enter margins ${marginRange()}.`);
            return;
        }
        if (g && (turned || newMargins) && !marginsFit(g, margins(), turned)) {
            setError('These margins leave no room for text on this page. Make them smaller.');
            return;
        }
        const changes: (() => Promise<Event>)[] = [];
        if (turned) changes.push(() => cmd.setPageOrientationAtCaret(orientation()));
        if (direction() !== from.direction) {
            changes.push(() => cmd.setSectionDirectionAtCaret(direction()));
        }
        if (newMargins) {
            const m = margins();
            changes.push(() => cmd.setPageMarginsAtCaret(m.top, m.right, m.bottom, m.left));
        }
        setBusy(true);
        try {
            for (const change of changes) {
                const evt = await change();
                if (evt.type === 'ERROR') {
                    setError(refusalText(evt));
                    return;
                }
            }
            props.onClose();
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
            description="Orientation, direction and margins of the section containing the caret."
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
                    <span class="nge-form__label">Orientation</span>
                    <div class="nge-form__radiogroup" role="radiogroup" aria-label="Orientation">
                        <button
                            type="button"
                            role="radio"
                            class="nge-form__radio"
                            aria-checked={orientation() === 'Portrait'}
                            data-selected={orientation() === 'Portrait'}
                            onClick={() => setOrientation('Portrait')}
                        >
                            <span aria-hidden="true">▯</span>
                            <span>Portrait</span>
                        </button>
                        <button
                            type="button"
                            role="radio"
                            class="nge-form__radio"
                            aria-checked={orientation() === 'Landscape'}
                            data-selected={orientation() === 'Landscape'}
                            onClick={() => setOrientation('Landscape')}
                        >
                            <span aria-hidden="true">▭</span>
                            <span>Landscape</span>
                        </button>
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

                <div>
                    <div class="nge-form__sublabel">Margins ({unit()})</div>
                    <div class="nge-form__grid-4">
                        <For each={SIDES}>
                            {({ side, label }) => (
                                <div class="nge-form__inline">
                                    <label class="nge-form__label" for={`nge-margin-${side}`}>
                                        {label}
                                    </label>
                                    <MeasureField
                                        id={`nge-margin-${side}`}
                                        title={`Enter a margin ${marginRange()}`}
                                        value={margins()[side]}
                                        unit={unit()}
                                        min={0}
                                        max={MAX_MARGIN_PT}
                                        autofocus={side === 'top' && props.startAt === 'margins'}
                                        onCommit={(pt) =>
                                            editMargins({ ...margins(), [side]: pt })
                                        }
                                        onReject={() => {
                                            refused = true;
                                            setError(`Enter a margin ${marginRange()}.`);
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
