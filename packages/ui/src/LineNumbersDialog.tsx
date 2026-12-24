/**
 * LineNumbersDialog — Word's "Line Numbers" (issue #865), for the sections
 * the selection touches: on or off, the first number, the distance from the
 * text, which numbers show, and where the count restarts. A draft until OK,
 * which gives all of them what it shows in ONE `Command::SetLineNumbering`,
 * once something was changed.
 */
import { createEffect, createSignal, createUniqueId, For, on, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { Dialog } from './Dialog';
import { restarted } from './dialogAnswer';
import { refusalText } from './ErrorToast';
import { t } from './language';
import {
    COUNT_BY,
    LINE_NUMBER_RESTARTS,
    lineNumbersDraft,
    lineNumbersPatch,
    MAX_FROM_TEXT_PT,
    readCount,
    START_AT,
    type LineNumbersDraft,
} from './lineNumbersModel';
import { MEASURE_STEP, measureLabel, measureText, readMeasure } from './measure';
import { showNumber } from './numberKeys';
import './OptionsForm.css';

export interface LineNumbersDialogProps {
    open: boolean;
    onClose: () => void;
}

/** The dialog lists the restarts in its own order. */
const RESTARTS = ['EachPage', 'EachSection', 'Continuous'].flatMap(
    (id) => LINE_NUMBER_RESTARTS.find((r) => r.id === id) ?? [],
);

export const LineNumbersDialog: Component<LineNumbersDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const id = createUniqueId();
    const [draft, setDraft] = createSignal<LineNumbersDraft>(lineNumbersDraft(undefined));
    const [message, setMessage] = createSignal('');
    const [busy, setBusy] = createSignal(false);
    /* An entry refused by the very key or press that also means OK keeps the
       dialog open: the user has not seen yet that the value went back. */
    let refused = false;
    const newPress = () => (refused = false);
    /** What it opened with: selected sections that differ stay as they are
     *  until the user changes something. */
    let opened = draft();

    /* The section as the dialog opens; later selection events must not take
       the user's draft away. */
    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                opened = lineNumbersDraft(state.sectionGeometry());
                setDraft(opened);
                setMessage('');
                newPress();
            },
        ),
    );

    const edit = (change: Partial<LineNumbersDraft>) => {
        setDraft({ ...draft(), ...change });
        setMessage('');
    };
    const refuse = (text: string) => {
        refused = true;
        setMessage(text);
    };

    const onCount = (
        input: HTMLInputElement,
        field: 'startAt' | 'countBy',
        wanted: string,
        limits: { min: number; max: number },
    ) => {
        const n = readCount(input.value, limits);
        if (n === undefined) refuse(t(wanted, limits));
        else if (n !== draft()[field]) edit({ [field]: n });
        showNumber(input, String(draft()[field]));
    };

    /* Empty is Word's "Auto", and so is 0. */
    const distance = () => (draft().fromText === 0 ? '' : measureText(draft().fromText, 'in'));
    const onDistance = (input: HTMLInputElement) => {
        if (input.value === distance()) return;
        const pt =
            input.value.trim() === '' && !input.validity.badInput
                ? 0
                : readMeasure(input.value, 'in', 0, MAX_FROM_TEXT_PT);
        if (pt === undefined) {
            refuse(
                t('Enter a distance up to {max}, or nothing for Auto.', {
                    max: measureLabel(MAX_FROM_TEXT_PT, 'in'),
                }),
            );
        } else {
            edit({ fromText: pt });
        }
        showNumber(input, distance());
    };

    const apply = async () => {
        if (refused || busy()) return;
        if (draft() === opened) {
            props.onClose();
            return;
        }
        setBusy(true);
        try {
            const evt = await cmd.setLineNumbering(lineNumbersPatch(draft(), opened));
            if (evt.type === 'ERROR') setMessage(refusalText(evt));
            else props.onClose();
        } catch {
            setMessage(restarted());
        } finally {
            setBusy(false);
        }
    };

    return (
        <Dialog
            open={props.open}
            title={t('Line Numbers')}
            onClose={props.onClose}
            size="sm"
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={props.onClose}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={`${id}-form`}
                        disabled={busy()}
                        data-nge-command="SET_LINE_NUMBERING"
                        onPointerDown={newPress}
                        onKeyDown={newPress}
                    >
                        {t('OK')}
                    </button>
                </>
            }
        >
            <form
                id={`${id}-form`}
                class="nge-form"
                noValidate
                onKeyDown={newPress}
                onSubmit={(e) => {
                    e.preventDefault();
                    void apply();
                }}
            >
                <label class="nge-options__check">
                    <input
                        type="checkbox"
                        checked={draft().on}
                        onChange={(e) => edit({ on: e.currentTarget.checked })}
                    />
                    <span>{t('Add line numbering')}</span>
                </label>
                <fieldset class="nge-options__grid" disabled={!draft().on}>
                    <label class="nge-form__label" for={`${id}-start`}>
                        {t('Start at')}
                    </label>
                    <input
                        id={`${id}-start`}
                        class="nge-form__input"
                        type="number"
                        data-nge-typed=""
                        min={START_AT.min}
                        max={START_AT.max}
                        step={1}
                        value={draft().startAt}
                        onChange={(e) =>
                            onCount(
                                e.currentTarget,
                                'startAt',
                                'Enter a first number from {min} to {max}.',
                                START_AT,
                            )
                        }
                    />
                    <label class="nge-form__label" for={`${id}-distance`}>
                        {t('From text (in)')}
                    </label>
                    <input
                        id={`${id}-distance`}
                        class="nge-form__input"
                        type="number"
                        data-nge-typed=""
                        min={0}
                        max={measureText(MAX_FROM_TEXT_PT, 'in')}
                        step={MEASURE_STEP.in}
                        placeholder={t('Auto')}
                        value={distance()}
                        onChange={(e) => onDistance(e.currentTarget)}
                    />
                    <label class="nge-form__label" for={`${id}-by`}>
                        {t('Count by')}
                    </label>
                    <input
                        id={`${id}-by`}
                        class="nge-form__input"
                        type="number"
                        data-nge-typed=""
                        min={COUNT_BY.min}
                        max={COUNT_BY.max}
                        step={1}
                        value={draft().countBy}
                        onChange={(e) =>
                            onCount(
                                e.currentTarget,
                                'countBy',
                                'Enter a step from {min} to {max}.',
                                COUNT_BY,
                            )
                        }
                    />
                    <div
                        class="nge-options__group"
                        role="radiogroup"
                        aria-labelledby={`${id}-restart`}
                    >
                        <div class="nge-form__sublabel" id={`${id}-restart`}>
                            {t('Numbering')}
                        </div>
                        <For each={RESTARTS}>
                            {(r) => (
                                <label class="nge-options__check">
                                    <input
                                        type="radio"
                                        name={`${id}-restart`}
                                        checked={draft().restart === r.id}
                                        onChange={() => edit({ restart: r.id })}
                                    />
                                    <span>{t(r.option)}</span>
                                </label>
                            )}
                        </For>
                    </div>
                </fieldset>
                <p class="nge-form__message" role="alert">
                    <bdi>{message()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
