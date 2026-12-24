/**
 * DropCapDialog — Word's "Drop Cap" (issue #865), for the paragraph of the
 * caret: where the letter goes, its font, how many lines tall it is and how
 * far from the text. A draft until OK, which sends ONE `Command::SetDropCap`.
 */
import {
    createEffect,
    createSignal,
    createUniqueId,
    For,
    on,
    Show,
    type Component,
} from 'solid-js';
import { createEditorCommands, createEditorState, useFontRegistry } from '@nge/core';
import { Dialog } from './Dialog';
import {
    DROP_CAP_KINDS,
    dropCapDraft,
    dropCapOf,
    LINES_TO_DROP,
    MAX_DISTANCE_PT,
    type DropCapDraft,
} from './dropCapModel';
import { refusalText } from './ErrorToast';
import { t } from './language';
import { readCount } from './lineNumbersModel';
import { MEASURE_STEP, measureLabel, measureText, readMeasure } from './measure';
import { showNumber } from './numberKeys';
import './OptionsForm.css';

export interface DropCapDialogProps {
    open: boolean;
    onClose: () => void;
}

export const DropCapDialog: Component<DropCapDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const registry = useFontRegistry();
    const id = createUniqueId();
    const [draft, setDraft] = createSignal<DropCapDraft>(dropCapDraft(undefined));
    const [message, setMessage] = createSignal('');
    const [busy, setBusy] = createSignal(false);
    /* An entry refused by the very key or press that also means OK keeps the
       dialog open: the user has not seen yet that the value went back. */
    let refused = false;
    const newPress = () => (refused = false);

    /* The paragraph as the dialog opens; later selection events must not
       take the user's draft away. */
    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                setDraft(dropCapDraft(state.dropCap()));
                setMessage('');
                newPress();
            },
        ),
    );

    const edit = (change: Partial<DropCapDraft>) => {
        setDraft({ ...draft(), ...change });
        setMessage('');
    };
    const refuse = (text: string) => {
        refused = true;
        setMessage(text);
    };

    const onLines = (input: HTMLInputElement) => {
        const n = readCount(input.value, LINES_TO_DROP);
        if (n === undefined) {
            refuse(t('Enter a number of lines from {min} to {max}.', LINES_TO_DROP));
        } else if (n !== draft().lines) {
            edit({ lines: n });
        }
        input.value = String(draft().lines);
    };
    const distance = () => measureText(draft().distancePt, 'in');
    const onDistance = (input: HTMLInputElement) => {
        if (input.value === distance()) return;
        const pt = readMeasure(input.value, 'in', 0, MAX_DISTANCE_PT);
        if (pt === undefined) {
            refuse(
                t('Enter a distance up to {max}.', { max: measureLabel(MAX_DISTANCE_PT, 'in') }),
            );
        } else {
            edit({ distancePt: pt });
        }
        showNumber(input, distance());
    };

    const shipped = (font: string) => registry.fonts().some((f) => f.id === font);
    /* The select's value is written after its options (a file's own font is
       one of them only while it is chosen). */
    let fontEl: HTMLSelectElement | undefined;
    createEffect(() => {
        const font = draft().font;
        registry.fonts();
        if (props.open && fontEl && fontEl.value !== font) fontEl.value = font;
    });

    const apply = async () => {
        if (refused || busy()) return;
        setBusy(true);
        try {
            const d = draft();
            if (d.kind !== 'None' && shipped(d.font)) await registry.ensureFont(d.font);
            const evt = await cmd.setDropCap(dropCapOf(d));
            if (evt.type === 'ERROR') setMessage(refusalText(evt));
            else props.onClose();
        } catch (e) {
            setMessage(e instanceof Error ? e.message : String(e));
        } finally {
            setBusy(false);
        }
    };

    return (
        <Dialog
            open={props.open}
            title={t('Drop Cap')}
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
                        data-nge-command="SET_DROP_CAP"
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
                <div
                    class="nge-options__group"
                    role="radiogroup"
                    aria-labelledby={`${id}-position`}
                >
                    <div class="nge-form__sublabel" id={`${id}-position`}>
                        {t('Position')}
                    </div>
                    <For each={DROP_CAP_KINDS}>
                        {(k) => (
                            <label class="nge-options__check">
                                <input
                                    type="radio"
                                    name={`${id}-position`}
                                    checked={draft().kind === k.id}
                                    onChange={() => edit({ kind: k.id })}
                                />
                                <span>{t(k.label)}</span>
                            </label>
                        )}
                    </For>
                </div>
                <fieldset
                    class="nge-options__grid nge-options__grid--names"
                    disabled={draft().kind === 'None'}
                >
                    <label class="nge-form__label" for={`${id}-font`}>
                        {t('Font')}
                    </label>
                    <select
                        ref={fontEl}
                        id={`${id}-font`}
                        class="nge-form__select"
                        onChange={(e) => edit({ font: e.currentTarget.value })}
                    >
                        <option value="">{t('Font of the text')}</option>
                        <Show when={draft().font !== '' && !shipped(draft().font)}>
                            <option value={draft().font}>{draft().font}</option>
                        </Show>
                        <For each={registry.fonts()}>
                            {(f) => <option value={f.id}>{f.label}</option>}
                        </For>
                    </select>
                    <label class="nge-form__label" for={`${id}-lines`}>
                        {t('Lines to drop')}
                    </label>
                    <input
                        id={`${id}-lines`}
                        class="nge-form__input"
                        type="number"
                        min={LINES_TO_DROP.min}
                        max={LINES_TO_DROP.max}
                        step={1}
                        value={draft().lines}
                        onChange={(e) => onLines(e.currentTarget)}
                    />
                    <label class="nge-form__label" for={`${id}-distance`}>
                        {t('Distance from text (in)')}
                    </label>
                    <input
                        id={`${id}-distance`}
                        class="nge-form__input"
                        type="number"
                        data-nge-typed=""
                        min={0}
                        max={measureText(MAX_DISTANCE_PT, 'in')}
                        step={MEASURE_STEP.in}
                        value={distance()}
                        onChange={(e) => onDistance(e.currentTarget)}
                    />
                </fieldset>
                <p class="nge-form__message" role="alert">
                    <bdi>{message()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
