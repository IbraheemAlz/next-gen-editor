/**
 * FileMessages - what the File menu says while a request is under way, for the
 * live region at the bottom of the window (`PrintMessage` is the print's own):
 *
 *   - `SaveMessage` (issue #895): a save into the user's own file. The browser
 *     shows a download itself, of a file written in place it says nothing.
 *   - `FontWaitMessage` (issue #1025): a PDF that waits for a font.
 *   - `OneMoreClick`: the browser shows its own boxes only right after a click
 *     or a key, and a save took too long for the Open behind it.
 *
 * A failure is not here: it is an alert, in the banner.
 */
import { Match, Switch, type Component } from 'solid-js';

export interface SaveMessageProps {
    /** The file being written, once that takes a while. */
    saving: string | undefined;
    /** The file just written. */
    saved: string | undefined;
}

export const SaveMessage: Component<SaveMessageProps> = (props) => (
    <Switch>
        <Match when={props.saving}>
            {(file) => (
                <div class="nge-fm__note">
                    <span class="nge-fm__spinner" aria-hidden="true" />
                    <span>Saving “{file()}”…</span>
                </div>
            )}
        </Match>
        <Match when={props.saved}>
            {(file) => <div class="nge-fm__note">Saved “{file()}”.</div>}
        </Match>
    </Switch>
);

export interface FontWaitMessageProps {
    /** What waits. */
    what: 'export' | 'print';
    onNow: () => void;
    onCancel: () => void;
}

export const FontWaitMessage: Component<FontWaitMessageProps> = (props) => (
    <div class="nge-fm__note">
        <span class="nge-fm__spinner" aria-hidden="true" />
        <span>
            Waiting for a font this document uses.{' '}
            {props.what === 'print' ? 'Printed' : 'Exported'} now, its characters would be missing.
        </span>
        <button class="nge-btn" type="button" onClick={props.onNow}>
            {props.what === 'print' ? 'Print now' : 'Export now'}
        </button>
        <button class="nge-btn" type="button" onClick={props.onCancel}>
            Cancel
        </button>
    </div>
);

export interface OneMoreClickProps {
    onChoose: () => void;
    onDismiss: () => void;
}

export const OneMoreClick: Component<OneMoreClickProps> = (props) => (
    <div class="nge-fm__note">
        <span>The browser needs one more click before it shows your files.</span>
        <button class="nge-btn nge-btn--primary" type="button" onClick={props.onChoose}>
            Choose a file…
        </button>
        <button class="nge-btn" type="button" onClick={props.onDismiss}>
            Dismiss
        </button>
    </div>
);
