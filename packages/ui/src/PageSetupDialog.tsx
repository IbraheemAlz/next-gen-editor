/**
 * PageSetupDialog — Word's Page Setup for the sections the selection touches
 * (issue #998; a caret: its own): paper and orientation (`<w:pgSz>`), the
 * section's direction (`<w:sectPr><w:bidi/>`, issue #705), where the text of a
 * page stands between its margins (`<w:vAlign>`, issue #1080) and the four
 * margins (`<w:pgMar>`); and, for the whole document, mirrored margins
 * (`<w:mirrorMargins/>`, issue #610: Word's "Multiple pages"), which name the
 * side margins Inside and Outside.
 *
 * Opens with the sections' own values, read back through
 * `createEditorState().sectionGeometry()` (1-inch margins before the engine
 * has reported a section); a field they do not agree on is empty and says
 * "Mixed". Lengths stay the exact points they are until the user edits them;
 * the fields only SHOW them, rounded, in the chosen unit (`measure.ts`). A
 * page that is turned turns its margins with it, in the fields at once (issue
 * #974); what is entered afterwards counts.
 *
 * Apply sends what the user changed and nothing else (`pageSetupModel.ts`),
 * in ONE command (`Command::SetPageSetup`): one visit is one undo step (issue
 * #874), and an Apply without a change leaves the document alone (issue
 * #812). "Apply to" is what the change is for: those sections, the text from
 * the caret on or the selected text (issue #1076: the engine puts in the
 * section breaks they need), or the whole document.
 */
import { createSignal, createEffect, For, on, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type BridgeSectionGeometry,
    type PageSetupScope,
    type PageVerticalAlignment,
} from '@nge/core';
import { Dialog } from './Dialog';
import { restarted } from './dialogAnswer';
import { refusalText } from './ErrorToast';
import { t, tn } from './language';
import { PageIcon } from './layoutIcons';
import { marginsFit, sideLabel, type Margins } from './marginPresets';
import { measureLabel, PT_PER_INCH, type MeasureUnit } from './measure';
import { MeasureField } from './MeasureField';
import {
    allMargins,
    applyChoices,
    applyHint,
    changedParts,
    pageSetupPatch,
    sectionSetup,
    shownPage,
    withOrientation,
    withPage,
    type ApplyPlace,
    type PageSetup,
    type Side,
} from './pageSetupModel';
import { laid, LETTER, PAGE_SIZES, pageSizeOf, type Paper } from './pageSizes';

/** Word's largest margin and largest page, 22 in, and its smallest page
 *  (`engine::point_bounds`). */
const MAX_PT = 22 * PT_PER_INCH;
const MIN_PAGE_PT = 0.1 * PT_PER_INCH;

export interface PageSetupDialogProps {
    open: boolean;
    onClose: () => void;
    /** Default margin width (inches) when the dialog opens. */
    defaultMarginInches?: number;
    /** What has the focus as the dialog opens: its first control, or the
     *  margins ("Custom Margins" in the Margins menu). */
    startAt?: 'page' | 'margins';
}

const SIDES: readonly { side: Side; label: (mirrored: boolean) => string }[] = [
    { side: 'top', label: () => 'Top' },
    { side: 'bottom', label: () => 'Bottom' },
    { side: 'left', label: (mirrored) => sideLabel('left', mirrored) },
    { side: 'right', label: (mirrored) => sideLabel('right', mirrored) },
];

const WANTED = {
    width: 'Enter a width from {min} to {max}',
    height: 'Enter a height from {min} to {max}',
    margin: 'Enter a margin from {min} to {max}',
} as const;

/** Word's words, in Word's order. */
const VERTICAL: readonly PageVerticalAlignment[] = ['Top', 'Center', 'Justified', 'Bottom'];

export const PageSetupDialog: Component<PageSetupDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const uniform = (): Margins => {
        const pt = (props.defaultMarginInches ?? 1) * PT_PER_INCH;
        return { top: pt, right: pt, bottom: pt, left: pt };
    };
    const fresh = (): PageSetup => ({
        paper: undefined,
        orientation: 'Portrait',
        direction: 'Ltr',
        margins: uniform(),
        verticalAlignment: 'Top',
        mirrorMargins: false,
    });
    const [unit, setUnit] = createSignal<MeasureUnit>('in');
    /** The sections as the dialog found them, and what the user makes of it. */
    const [section, setSection] = createSignal<BridgeSectionGeometry>();
    const [found, setFound] = createSignal<PageSetup>(fresh());
    const [draft, setDraft] = createSignal<PageSetup>(fresh());
    const [applyTo, setApplyTo] = createSignal<PageSetupScope>('Selection');
    const [place, setPlace] = createSignal<ApplyPlace>({
        sections: 1,
        touched: 1,
        selected: false,
        inTable: false,
    });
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
                const setup = g ? sectionSetup(g) : fresh();
                setSection(g);
                const kind = state.selectionKind()?.kind ?? 'LINEAR';
                setPlace({
                    sections: g?.section_count ?? 1,
                    touched: g?.selected_sections ?? 1,
                    selected: kind !== 'LINEAR' || state.selectionWords() !== undefined,
                    inTable: state.cellProperties() !== undefined,
                });
                setFound(setup);
                setDraft(setup);
                setApplyTo('Selection');
                setUnit('in');
                setError('');
                newPress();
            },
        ),
    );

    /* The engine refuses what no section's record holds (issue #814). */
    const onlyRecorded = () => state.protection() === 'trackedChanges';
    const edit = (next: PageSetup) => {
        setDraft(next);
        setError('');
    };
    /** What a field takes, for its tooltip and the message after a refusal. */
    const wanted = (field: keyof typeof WANTED) =>
        t(WANTED[field], {
            min: measureLabel(field === 'margin' ? 0 : MIN_PAGE_PT, unit()),
            max: measureLabel(MAX_PT, unit()),
        });
    const refuse = (text: string) => {
        refused = true;
        setError(text);
    };

    const paperSize = () => {
        const { paper } = draft();
        return paper ? (pageSizeOf(paper) ?? 'custom') : 'mixed';
    };
    const editPage = (measure: Partial<Paper>) => {
        const g = section();
        /* Of sections with different pages the last one gives what is not
           entered; the field shows it. */
        const page = shownPage(draft()) ?? (g && { width: g.width_pt, height: g.height_pt });
        if (page) edit(withPage(found(), draft(), { ...page, ...measure }));
    };
    const hint = () => {
        const changed = changedParts(found(), draft()) !== undefined;
        return applyHint(applyTo(), place().sections, changed);
    };

    const apply = async () => {
        if (refused || busy()) return;
        const patch = pageSetupPatch(found(), draft(), applyTo());
        if (!patch) {
            props.onClose();
            return;
        }
        /* An exact margin of a Word file (below zero there) arrives as the
           distance it is and stays exact while that distance goes back
           (issue #872). */
        const [g, page, { margins }] = [section(), shownPage(draft()), draft()];
        const moved = patch.paper ?? patch.orientation ?? patch.margins;
        if (g && page && moved && allMargins(margins) && !marginsFit(g, margins, page)) {
            setError(
                t('These margins leave no room for text on this page. Make them smaller.'),
            );
            return;
        }
        setBusy(true);
        try {
            const evt = await cmd.setPageSetupAtCaret(patch);
            if (evt.type === 'ERROR') setError(refusalText(evt));
            else props.onClose();
        } catch {
            setError(restarted());
        } finally {
            setBusy(false);
        }
    };

    return (
        <Dialog
            open={props.open}
            title={t('Page Setup')}
            description={t(
                'Paper, orientation, direction, vertical alignment and margins of {sections}. Mirrored margins are for the whole document.',
                {
                    sections: tn(
                        place().touched,
                        'the section containing the caret',
                        'the {n} selected sections',
                    ),
                },
            )}
            onClose={props.onClose}
            size="md"
            footer={
                <>
                    <button
                        class="nge-btn"
                        type="button"
                        onClick={() => edit({ ...draft(), margins: uniform() })}
                    >
                        {t('Reset to default')}
                    </button>
                    <button class="nge-btn" type="button" onClick={props.onClose}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form="nge-page-setup"
                        disabled={busy()}
                        onPointerDown={newPress}
                        onKeyDown={newPress}
                    >
                        {t('Apply')}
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
                    <label class="nge-form__label" for="nge-page-size">{t('Paper size')}</label>
                    <select
                        id="nge-page-size"
                        class="nge-form__select"
                        title={t('A size of its own: enter the width and the height of the page')}
                        value={paperSize()}
                        onChange={(e) => {
                            const size = PAGE_SIZES.find((s) => s.id === e.currentTarget.value);
                            if (size) edit({ ...draft(), paper: size.paper });
                        }}
                    >
                        <Show when={paperSize() === 'mixed'}>
                            <option value="mixed" disabled>{t('Mixed')}</option>
                        </Show>
                        <For each={PAGE_SIZES}>
                            {(s) => <option value={s.id}>{t(s.label)}</option>}
                        </For>
                        <Show when={paperSize() === 'custom'}>
                            <option value="custom">{t('Custom size')}</option>
                        </Show>
                    </select>
                </div>

                <div class="nge-form__row">
                    <span class="nge-form__label">{t('Orientation')}</span>
                    <div class="nge-form__radiogroup" role="radiogroup" aria-label={t('Orientation')}>
                        <button
                            type="button"
                            role="radio"
                            class="nge-form__radio"
                            aria-checked={draft().orientation === 'Portrait'}
                            data-selected={draft().orientation === 'Portrait'}
                            onClick={() => edit(withOrientation(found(), draft(), 'Portrait'))}
                        >
                            <PageIcon page={laid(LETTER, 'Portrait')} />
                            <span>{t('Portrait')}</span>
                        </button>
                        <button
                            type="button"
                            role="radio"
                            class="nge-form__radio"
                            aria-checked={draft().orientation === 'Landscape'}
                            data-selected={draft().orientation === 'Landscape'}
                            onClick={() => edit(withOrientation(found(), draft(), 'Landscape'))}
                        >
                            <PageIcon page={laid(LETTER, 'Landscape')} />
                            <span>{t('Landscape')}</span>
                        </button>
                    </div>
                </div>

                {/* Issue #705 — which side the section's first column is on.
                    Paragraphs keep their own direction (the toolbar's). */}
                <div class="nge-form__row">
                    <span class="nge-form__label">{t('Section direction')}</span>
                    <div
                        class="nge-form__radiogroup"
                        role="radiogroup"
                        aria-label={t('Section direction')}
                    >
                        <button
                            type="button"
                            role="radio"
                            class="nge-form__radio"
                            title={t('The first column is on the left')}
                            aria-checked={draft().direction === 'Ltr'}
                            data-selected={draft().direction === 'Ltr'}
                            onClick={() => edit({ ...draft(), direction: 'Ltr' })}
                        >
                            <span aria-hidden="true">→</span>
                            <span>{t('Left-to-right')}</span>
                        </button>
                        <button
                            type="button"
                            role="radio"
                            class="nge-form__radio"
                            title={t('The first column is on the right')}
                            aria-checked={draft().direction === 'Rtl'}
                            data-selected={draft().direction === 'Rtl'}
                            onClick={() => edit({ ...draft(), direction: 'Rtl' })}
                        >
                            <span aria-hidden="true">←</span>
                            <span>{t('Right-to-left')}</span>
                        </button>
                    </div>
                </div>

                {/* Issue #1080 — Word has it on the Layout tab of this
                    dialog. */}
                <div class="nge-form__row">
                    <label class="nge-form__label" for="nge-page-valign">
                        {t('Vertical alignment')}
                    </label>
                    <select
                        id="nge-page-valign"
                        class="nge-form__select"
                        title={t(
                            'Where the text of a page stands between the top and the bottom margin. Justified: the paragraphs of a full page are spread over it',
                        )}
                        value={draft().verticalAlignment ?? 'mixed'}
                        onChange={(e) => {
                            const value = e.currentTarget.value;
                            const verticalAlignment = VERTICAL.find((v) => v === value);
                            if (verticalAlignment) edit({ ...draft(), verticalAlignment });
                        }}
                    >
                        <Show when={draft().verticalAlignment === undefined}>
                            <option value="mixed" disabled>{t('Mixed')}</option>
                        </Show>
                        <For each={VERTICAL}>{(v) => <option value={v}>{t(v)}</option>}</For>
                    </select>
                </div>

                {/* Issue #610 — Word's "Multiple pages". */}
                <div class="nge-form__row">
                    <label class="nge-form__label" for="nge-page-multiple">
                        {t('Multiple pages')}
                    </label>
                    <select
                        id="nge-page-multiple"
                        class="nge-form__select"
                        disabled={onlyRecorded()}
                        title={t(
                            onlyRecorded()
                                ? 'Mirrored margins cannot be recorded as a tracked change: this document is protected (tracked changes only)'
                                : 'Mirror margins: for a document printed on both sides, the inside margin is at the binding of every page',
                        )}
                        value={draft().mirrorMargins ? 'mirror' : 'normal'}
                        onChange={(e) =>
                            edit({ ...draft(), mirrorMargins: e.currentTarget.value === 'mirror' })
                        }
                    >
                        <option value="normal">{t('Normal')}</option>
                        <option value="mirror">{t('Mirror margins')}</option>
                    </select>
                </div>

                <div class="nge-form__row">
                    <label class="nge-form__label" for="nge-page-unit">{t('Units')}</label>
                    <select
                        id="nge-page-unit"
                        class="nge-form__select"
                        value={unit()}
                        onChange={(e) => setUnit(e.currentTarget.value as MeasureUnit)}
                    >
                        <option value="in">{t('Inches')}</option>
                        <option value="pt">{t('Points')}</option>
                    </select>
                </div>

                <div>
                    <div class="nge-form__sublabel">
                        {t('Page ({unit})', { unit: t(unit()) })}
                    </div>
                    <div class="nge-form__grid-4" role="group" aria-label={t('Page')}>
                        <For each={['width', 'height'] as const}>
                            {(measure) => (
                                <div class="nge-form__inline">
                                    <label class="nge-form__label" for={`nge-page-${measure}`}>
                                        {t(measure === 'width' ? 'Width' : 'Height')}
                                    </label>
                                    <MeasureField
                                        id={`nge-page-${measure}`}
                                        title={wanted(measure)}
                                        value={shownPage(draft())?.[measure]}
                                        mixed
                                        unit={unit()}
                                        min={MIN_PAGE_PT}
                                        max={MAX_PT}
                                        onCommit={(pt) => editPage({ [measure]: pt })}
                                        onReject={() => refuse(`${wanted(measure)}.`)}
                                    />
                                </div>
                            )}
                        </For>
                    </div>
                </div>

                <div>
                    <div class="nge-form__sublabel">
                        {t('Margins ({unit})', { unit: t(unit()) })}
                    </div>
                    <div class="nge-form__grid-4" role="group" aria-label={t('Margins')}>
                        <For each={SIDES}>
                            {({ side, label }) => (
                                <div class="nge-form__inline">
                                    <label class="nge-form__label" for={`nge-margin-${side}`}>
                                        {t(label(draft().mirrorMargins))}
                                    </label>
                                    <MeasureField
                                        id={`nge-margin-${side}`}
                                        title={wanted('margin')}
                                        value={draft().margins[side]}
                                        mixed
                                        unit={unit()}
                                        min={0}
                                        max={MAX_PT}
                                        autofocus={side === 'top' && props.startAt === 'margins'}
                                        onCommit={(pt) =>
                                            edit({
                                                ...draft(),
                                                margins: { ...draft().margins, [side]: pt },
                                            })
                                        }
                                        onReject={() => refuse(`${wanted('margin')}.`)}
                                    />
                                </div>
                            )}
                        </For>
                    </div>
                </div>

                <div class="nge-form__row">
                    <label class="nge-form__label" for="nge-page-apply-to">
                        {t('Apply to')}
                    </label>
                    <select
                        id="nge-page-apply-to"
                        class="nge-form__select"
                        value={applyTo()}
                        onChange={(e) => {
                            setApplyTo(e.currentTarget.value as PageSetupScope);
                            setError('');
                        }}
                    >
                        <For each={applyChoices(place())}>
                            {(c) => (
                                <option value={c.scope} disabled={c.disabled === true}>
                                    {c.label}
                                </option>
                            )}
                        </For>
                    </select>
                </div>
                <Show when={hint()}>
                    <div class="nge-form__hint" role="status">
                        {hint()}
                    </div>
                </Show>

                <p class="nge-form__message" role="alert">
                    <bdi>{error()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
