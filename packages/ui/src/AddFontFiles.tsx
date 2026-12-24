/**
 * AddFontFiles — the button that takes font files of the user's own (issue
 * #1307): in the "Your fonts" box, and in the bar about text no font here has
 * (issue #907).
 */
import type { Component } from 'solid-js';
import { t } from './language';

export interface AddFontFilesProps {
    /** What the button says. */
    label: string;
    /** Files are being read: another choice waits for them. */
    busy: boolean;
    onFiles: (files: File[]) => void;
    ref?: (button: HTMLButtonElement) => void;
    autofocus?: boolean;
}

export const AddFontFiles: Component<AddFontFilesProps> = (props) => {
    let input: HTMLInputElement | undefined;
    return (
        <>
            <button
                ref={(button) => props.ref?.(button)}
                class="nge-btn"
                type="button"
                autofocus={props.autofocus ?? false}
                aria-disabled={props.busy}
                onClick={() => {
                    if (!props.busy) input?.click();
                }}
            >
                {props.label}
            </button>
            <input
                ref={input}
                type="file"
                accept=".ttf,.otf,.ttc"
                multiple
                hidden
                aria-label={t('Font files')}
                onChange={(e) => {
                    const files = [...(e.currentTarget.files ?? [])];
                    /* The same file again is a change too. */
                    e.currentTarget.value = '';
                    if (files.length > 0 && !props.busy) props.onFiles(files);
                }}
            />
        </>
    );
};
