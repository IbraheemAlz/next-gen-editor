/**
 * ChangePicture — another file in the place of the selected picture (issue
 * #1237): on the Picture tab and in the menu of the page. What stays of the
 * old one and what goes is the engine's to say (`REPLACE_PICTURE`).
 */
import type { Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    readPictures,
    useEngine,
    type PictureAddress,
} from '@nge/core';
import { focusEditorInput } from './focus';
import { Icon } from './icons';
import { PICTURE_FILES } from './InsertImageButton';
import { t } from './language';
import { pictureToolsFor } from './pictureToolsState';
import { protectionGate } from './protectionGate';

/** Asks for a file and puts it in the place of the picture that is selected. */
export function createPictureChange(): () => void {
    const engine = useEngine();
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = pictureToolsFor(engine);
    const gate = protectionGate(state, 'replacePicture');
    /* The browser's box is open: some forget an input nobody holds. */
    let box: HTMLInputElement | undefined;

    const put = async (file: File, at: PictureAddress, holds: () => boolean): Promise<void> => {
        const { pictures, leftOut } = await readPictures([file]);
        engine.reportPasteNotes?.(leftOut);
        const [image] = pictures;
        if (image && holds()) await cmd.replacePicture(at, image);
    };
    return () => {
        tools.finishCrop();
        /* The box gives the keys back to who has them now. */
        focusEditorInput();
        const picture = tools.picture();
        if (!picture?.canReplace || gate.locked()) return;
        const revision = state.documentRevision();
        /* The address of a picture is its place in the text. */
        const holds = (): boolean =>
            state.documentRevision() === revision || tools.picture()?.key === picture.key;
        box = document.createElement('input');
        box.type = 'file';
        box.accept = PICTURE_FILES;
        box.onchange = () => {
            const file = box?.files?.[0];
            box = undefined;
            if (!file) return;
            put(file, picture, holds).catch((e: unknown) => console.error('change picture', e));
        };
        box.click();
    };
}

export const ChangePictureButton: Component = () => {
    const tools = pictureToolsFor(useEngine());
    const gate = protectionGate(createEditorState(), 'replacePicture');
    return (
        <button
            class="nge-btn"
            type="button"
            data-nge-command="REPLACE_PICTURE"
            title={gate.title(t('Put another picture file in its place'))}
            disabled={!tools.picture()?.canReplace || gate.locked()}
            onClick={createPictureChange()}
        >
            <Icon name="picture-change" />
            <span class="nge-btn__word">{t('Change Picture')}</span>
        </button>
    );
};
