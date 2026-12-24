/**
 * PictureSizeDialog — Word's "Size and Position" for the selected picture
 * (issue #853): height, width and angle, what is cropped away, and how far a
 * floating picture stands from what it is placed against. A draft until OK,
 * which sends ONE `Command::SetImageFraming`: only what was edited, in one
 * undo step. How the boxes move each other is `pictureSizeForm.ts`.
 */
import {
    For,
    Show,
    createEffect,
    createSignal,
    createUniqueId,
    on,
    type Component,
} from 'solid-js';
import { useEngine } from '@nge/core';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { focusEditorInput } from './focus';
import { measureLabel, type FieldUnit } from './measure';
import { MeasureField } from './MeasureField';
import {
    MAX_DISTANCE_PT,
    MIN_SIDE_PT,
    changeOf,
    draftOf,
    longestSide,
    withCrop,
    withSide,
    type CropSide,
    type PictureSizeDraft,
} from './pictureSizeForm';
import { pictureToolsFor, type ToolPicture } from './pictureToolsState';
import './OptionsForm.css';

export interface PictureSizeDialogProps {
    open: boolean;
    onClose: () => void;
}

const CROPS: readonly { side: CropSide; label: string }[] = [
    { side: 'left', label: 'Left' },
    { side: 'right', label: 'Right' },
    { side: 'top', label: 'Top' },
    { side: 'bottom', label: 'Bottom' },
];

export const PictureSizeDialog: Component<PictureSizeDialogProps> = (props) => {
    const tools = pictureToolsFor(useEngine());
    const id = createUniqueId();
    /* The picture as the dialog opens: its numbers are the ones edited, what
       the engine reports later does not take the user's draft away. */
    const [picture, setPicture] = createSignal<ToolPicture | undefined>(undefined);
    const [draft, setDraft] = createSignal<PictureSizeDraft | undefined>(undefined);
    const [message, setMessage] = createSignal('');
    const [busy, setBusy] = createSignal(false);
    /* An entry refused by the very key or press that also means OK keeps the
       dialog open: the user has not seen yet that the value went back. */
    let refused = false;
    const newPress = () => (refused = false);

    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                const p = tools.picture();
                setPicture(p);
                setDraft(p && draftOf(p));
                setMessage('');
                newPress();
            },
        ),
    );

    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    const edit = (next: PictureSizeDraft) => {
        setDraft(next);
        setMessage('');
    };
    const refuse = (text: string) => {
        refused = true;
        setMessage(text);
    };
    const range = (what: string, min: number, max: number, unit: FieldUnit) => () =>
        refuse(`Enter ${what} from ${measureLabel(min, unit)} to ${measureLabel(max, unit)}.`);

    const apply = async () => {
        const p = picture();
        const d = draft();
        if (refused || busy() || !p || !d) return;
        setBusy(true);
        try {
            const evt = await tools.change(changeOf(p, d));
            if (evt?.type === 'ERROR') setMessage(refusalText(evt));
            else close();
        } finally {
            setBusy(false);
        }
    };

    return (
        <Dialog
            open={props.open && draft() !== undefined}
            title="Size and Position"
            onClose={close}
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={close}>
                        Cancel
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={`${id}-form`}
                        disabled={busy()}
                        data-nge-command="SET_IMAGE_FRAMING"
                        onPointerDown={newPress}
                        onKeyDown={newPress}
                    >
                        OK
                    </button>
                </>
            }
        >
            <Show when={draft()}>
                {(d) => (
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
                        <fieldset class="nge-picture-size">
                            <legend class="nge-form__sublabel nge-picture-size__legend">
                                Size
                            </legend>
                            <label class="nge-form__label" for={`${id}-height`}>
                                Height (in)
                            </label>
                            <MeasureField
                                id={`${id}-height`}
                                unit="in"
                                value={d().height}
                                min={MIN_SIDE_PT}
                                max={longestSide(d(), 'height')}
                                autofocus
                                onCommit={(v) => edit(withSide(d(), 'height', v))}
                                onReject={range(
                                    'a height',
                                    MIN_SIDE_PT,
                                    longestSide(d(), 'height'),
                                    'in',
                                )}
                            />
                            <label class="nge-form__label" for={`${id}-width`}>
                                Width (in)
                            </label>
                            <MeasureField
                                id={`${id}-width`}
                                unit="in"
                                value={d().width}
                                min={MIN_SIDE_PT}
                                max={longestSide(d(), 'width')}
                                onCommit={(v) => edit(withSide(d(), 'width', v))}
                                onReject={range(
                                    'a width',
                                    MIN_SIDE_PT,
                                    longestSide(d(), 'width'),
                                    'in',
                                )}
                            />
                            <label class="nge-options__check nge-picture-size__wide">
                                <input
                                    type="checkbox"
                                    checked={d().lockAspect}
                                    onChange={(e) =>
                                        edit({ ...d(), lockAspect: e.currentTarget.checked })
                                    }
                                />
                                <span>Lock aspect ratio</span>
                            </label>
                            <Show when={picture()?.canTurn}>
                                <label class="nge-form__label" for={`${id}-angle`}>
                                    Rotation (°)
                                </label>
                                <MeasureField
                                    id={`${id}-angle`}
                                    unit="°"
                                    value={d().degrees}
                                    min={-360}
                                    max={360}
                                    onCommit={(v) => edit({ ...d(), degrees: v })}
                                    onReject={range('an angle', -360, 360, '°')}
                                />
                            </Show>
                        </fieldset>
                        <Show when={picture()?.hasFile}>
                            <fieldset class="nge-picture-size">
                                <legend class="nge-form__sublabel nge-picture-size__legend">
                                    Crop from (% of the picture)
                                </legend>
                                <For each={CROPS}>
                                    {(c) => (
                                        <>
                                            <label
                                                class="nge-form__label"
                                                for={`${id}-crop-${c.side}`}
                                            >
                                                {c.label}
                                            </label>
                                            <MeasureField
                                                id={`${id}-crop-${c.side}`}
                                                unit="%"
                                                value={d().crop[c.side]}
                                                min={-10_000}
                                                max={100}
                                                onCommit={(v) => {
                                                    const next = withCrop(d(), c.side, v);
                                                    if (next) edit(next);
                                                    else {
                                                        refuse(
                                                            v > 0
                                                                ? 'Leave some of the picture.'
                                                                : 'This makes the picture larger than a page can be.',
                                                        );
                                                    }
                                                }}
                                                onReject={() =>
                                                    refuse('Enter a crop of 100% at most.')
                                                }
                                            />
                                        </>
                                    )}
                                </For>
                            </fieldset>
                        </Show>
                        <Show when={picture()?.floating}>
                            <fieldset class="nge-picture-size">
                                <legend class="nge-form__sublabel nge-picture-size__legend">
                                    Position
                                </legend>
                                <label class="nge-form__label" for={`${id}-horizontal`}>
                                    Horizontal (in)
                                </label>
                                <MeasureField
                                    id={`${id}-horizontal`}
                                    unit="in"
                                    value={d().horizontal}
                                    min={-MAX_DISTANCE_PT}
                                    max={MAX_DISTANCE_PT}
                                    onCommit={(v) => edit({ ...d(), horizontal: v })}
                                    onReject={range(
                                        'a distance',
                                        -MAX_DISTANCE_PT,
                                        MAX_DISTANCE_PT,
                                        'in',
                                    )}
                                />
                                <label class="nge-form__label" for={`${id}-vertical`}>
                                    Vertical (in)
                                </label>
                                <MeasureField
                                    id={`${id}-vertical`}
                                    unit="in"
                                    value={d().vertical}
                                    min={-MAX_DISTANCE_PT}
                                    max={MAX_DISTANCE_PT}
                                    onCommit={(v) => edit({ ...d(), vertical: v })}
                                    onReject={range(
                                        'a distance',
                                        -MAX_DISTANCE_PT,
                                        MAX_DISTANCE_PT,
                                        'in',
                                    )}
                                />
                            </fieldset>
                        </Show>
                        <p class="nge-form__message" role="alert">
                            <bdi>{message()}</bdi>
                        </p>
                    </form>
                )}
            </Show>
        </Dialog>
    );
};
