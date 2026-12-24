/**
 * PictureTools — Word's tools for the frame of the selected picture (issue
 * #853): crop, turn, mirror, "Size and Position", and back to the picture as
 * it came. Every one of these is ONE `Command::SetImageFraming`, one undo
 * step. "Alt text" (issue #896) says what it shows.
 *
 * No props: it works on `pictureToolsFor(engine)`, so it can stand in the bar
 * above the picture and in any toolbar. It shows only what can be done: a
 * drawing or a chart has a size, a place and a description, but nothing to
 * crop or turn; a horizontal line has a size.
 *
 * Word's words: "Rotate Right 90°", "Flip Horizontal". A picture that is
 * turned already is mirrored as it is SEEN (`mirrored`).
 */
import { Show, createSignal, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, useEngine } from '@nge/core';
import { AltTextDialog } from './AltTextDialog';
import { focusEditorInput } from './focus';
import { PictureSizeDialog } from './PictureSizeDialog';
import {
    CropIcon,
    FlipHorizontalIcon,
    FlipVerticalIcon,
    RotateLeftIcon,
    RotateRightIcon,
} from './pictureIcons';
import { UNFRAMED, mirrored, resetSize, turnedBy, type Framing } from './pictureModel';
import { pictureToolsFor } from './pictureToolsState';
import { protectionGate } from './protectionGate';
import './PictureTools.css';

export const PictureTools: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = pictureToolsFor(useEngine());
    const gate = protectionGate(state, 'setImageFraming');
    const altGate = protectionGate(state, 'setImageAltText');
    const [sizing, setSizing] = createSignal(false);
    const [describing, setDescribing] = createSignal(false);

    const reframe = (next: (f: Framing) => Framing): void => {
        /* What was cropped so far counts: it is its own step. */
        tools.finishCrop();
        const p = tools.picture();
        if (p?.hasFile) void tools.change({ framing: next(p.framing) });
        focusEditorInput();
    };

    const reset = async (): Promise<void> => {
        tools.finishCrop();
        const p = tools.picture();
        if (!p?.hasFile) return;
        focusEditorInput();
        const evt = await cmd.getPictureDetails(p);
        const natural = evt.type === 'PICTURE_DETAILS' ? evt.details?.natural_size : undefined;
        /* Another picture meanwhile: not the one that was asked about. */
        if (tools.picture()?.key !== p.key) return;
        await tools.change({ framing: UNFRAMED, size: resetSize(p.framing, p.size, natural) });
    };

    return (
        <Show when={tools.picture()}>
            {(picture) => (
                <div
                    class="nge-picture-tools"
                    role="toolbar"
                    aria-label="Picture"
                    onPointerDown={(e) => e.stopPropagation()}
                >
                    <Show when={picture().hasFile}>
                        <div class="nge-picture-tools__group">
                            <button
                                class="nge-btn"
                                type="button"
                                aria-pressed={tools.cropping()}
                                data-active={tools.cropping()}
                                data-nge-command="SET_IMAGE_FRAMING"
                                title={gate.title(
                                    'Drag the black handles inward. Enter, Escape or a click outside the picture finishes.',
                                )}
                                disabled={gate.locked()}
                                onClick={() => {
                                    if (tools.cropping()) tools.finishCrop();
                                    else tools.startCrop();
                                    focusEditorInput();
                                }}
                            >
                                <CropIcon />
                                <span>Crop</span>
                            </button>
                        </div>
                        <div class="nge-picture-tools__group" role="group" aria-label="Rotate">
                            <button
                                class="nge-btn nge-btn--icon"
                                type="button"
                                data-nge-command="SET_IMAGE_FRAMING"
                                aria-label="Rotate left 90°"
                                title={gate.title('Rotate left 90°')}
                                disabled={gate.locked()}
                                onClick={() => reframe((f) => turnedBy(f, -90))}
                            >
                                <RotateLeftIcon />
                            </button>
                            <button
                                class="nge-btn nge-btn--icon"
                                type="button"
                                data-nge-command="SET_IMAGE_FRAMING"
                                aria-label="Rotate right 90°"
                                title={gate.title('Rotate right 90°')}
                                disabled={gate.locked()}
                                onClick={() => reframe((f) => turnedBy(f, 90))}
                            >
                                <RotateRightIcon />
                            </button>
                            <button
                                class="nge-btn nge-btn--icon"
                                type="button"
                                data-nge-command="SET_IMAGE_FRAMING"
                                aria-label="Flip horizontal"
                                title={gate.title('Flip horizontal')}
                                disabled={gate.locked()}
                                onClick={() => reframe((f) => mirrored(f, 'horizontal'))}
                            >
                                <FlipHorizontalIcon />
                            </button>
                            <button
                                class="nge-btn nge-btn--icon"
                                type="button"
                                data-nge-command="SET_IMAGE_FRAMING"
                                aria-label="Flip vertical"
                                title={gate.title('Flip vertical')}
                                disabled={gate.locked()}
                                onClick={() => reframe((f) => mirrored(f, 'vertical'))}
                            >
                                <FlipVerticalIcon />
                            </button>
                        </div>
                    </Show>
                    <div class="nge-picture-tools__group">
                        <button
                            class="nge-btn"
                            type="button"
                            title={gate.title('The size, the angle and the place in numbers')}
                            disabled={gate.locked()}
                            onClick={() => {
                                tools.finishCrop();
                                setSizing(true);
                            }}
                        >
                            Size…
                        </button>
                        <Show when={picture().hasFile}>
                            <button
                                class="nge-btn"
                                type="button"
                                data-nge-command="SET_IMAGE_FRAMING"
                                title={gate.title(
                                    'The whole picture again, upright and in its own size',
                                )}
                                disabled={gate.locked()}
                                onClick={() => void reset()}
                            >
                                Reset
                            </button>
                        </Show>
                    </div>
                    <Show when={!picture().line}>
                        <div class="nge-picture-tools__group">
                            <button
                                class="nge-btn"
                                type="button"
                                data-nge-command="SET_IMAGE_ALT_TEXT"
                                title={altGate.title(
                                    'What somebody who cannot see it is told about it',
                                )}
                                disabled={altGate.locked()}
                                onClick={() => {
                                    tools.finishCrop();
                                    setDescribing(true);
                                }}
                            >
                                Alt text…
                            </button>
                        </div>
                    </Show>
                    <PictureSizeDialog open={sizing()} onClose={() => setSizing(false)} />
                    <AltTextDialog open={describing()} onClose={() => setDescribing(false)} />
                </div>
            )}
        </Show>
    );
};
