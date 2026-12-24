/**
 * ErrorToast - issue #364: the visible half of an engine refusal.
 *
 * A typed `Event::Error` from a keyboard path (a refused tracked deletion)
 * used to reach telemetry only, so the key press appeared to do nothing -
 * the Honest UX rule needs a visible refusal. `createEditorState().
 * lastError()` moves on every error reply; this component turns the
 * errors it has copy for into a transient, non-modal, screen-reader-
 * announced toast. (Issue #365 made a tracked deletion across table cells
 * or over a table a RECORDED one — rows marked deleted — so the engine
 * now refuses only a range whose end addresses no paragraph.)
 *
 * - `.nge-toast` is a PERSISTENT `role="status"` live region (implicitly
 *   polite - the explicit `aria-live` is left off so the engine's own
 *   `Announcements` region stays the only `[aria-live="polite"]` element a
 *   spec / host can select; a region inserted together with its text is
 *   announced unreliably, one whose text changes is announced), holding
 *   the message card only while a message is showing.
 * - Auto-dismisses after `durationMs` (4 s); a newer error replaces the
 *   message and restarts the timer; Escape-free, never steals focus.
 * - Copy comes from a table keyed by `ErrorKind` (`ERROR_TOAST_COPY`); a
 *   host can extend or override it with the `copy` prop. Errors without a
 *   kind, or whose kind has no copy, are not toasted: they are internal
 *   probes or have their own presentation (`PackageTooLarge` is shown by
 *   the File menu). Every error still lands in the Dev HUD's last-error
 *   row. A refusal that the control which asked for it shows itself (the
 *   page box, a PDF export - `errorOwners.ts`) is not toasted either.
 */
import { createEffect, createSignal, onCleanup, Show, type Component } from 'solid-js';
import {
    createEditorState,
    interfaceLanguage,
    tEngine,
    type ErrorEventLike,
    type ErrorKind,
} from '@nge/core';
import { isShownByItsControl, saysItself, unlessSaid } from './errorOwners';
import './ErrorToast.css';

/** `ErrorKind` -> the user-facing sentence (what happened + what to do).
 *  Issue #427: every kind either has copy here or is listed in
 *  [`ERROR_KINDS_WITH_OWN_PRESENTATION`]; `tools/parity` fails on a kind
 *  with neither (floor 0) and `ERROR_KIND_PRESENTATION` below makes `tsc`
 *  refuse a kind the engine adds that this file has not classified. */
export const ERROR_TOAST_COPY: Partial<Record<ErrorKind, string>> = {
    TrackedDeletionRefused:
        'This deletion could not be tracked, so nothing was changed — select the text again, or turn off Track Changes.',
    CannotTrackChange:
        'This change cannot be tracked yet, so nothing was changed — turn off Track Changes to make it.',
    OriginalView:
        'The page shows the original, where an edit would not show, so nothing was changed — choose another markup view to edit.',
    NoSelection: 'Nothing is selected, so nothing was changed — click in the text and try again.',
    NotInParagraph:
        'That spot is no longer in a paragraph, so nothing was changed — click in the text and try again.',
    InStory:
        'That is not available while editing a note, text box, header or footer — click back into the document body first.',
    InTableCell:
        'That is not supported inside a table cell yet — place the cursor outside the table.',
    NoFieldAtCaret: 'There is no field at the cursor — place the cursor inside a field first.',
    NoSuchTarget:
        'The item you were changing no longer exists, so nothing was changed — select it again.',
    NotInHeaderFooter:
        'This only works while editing a header or footer — double-click a header or footer first.',
    UnsupportedHere: 'That is not supported here, so nothing was changed.',
    OutOfRange: 'That value is outside the allowed range, so nothing was changed.',
    EmptyInput: 'That needs some text, but none was given — nothing was changed.',
    NestingTooDeep: 'Text boxes cannot be nested any deeper — nothing was changed.',
    NotReady: 'The editor is still getting ready — wait a moment and try again.',
    Unimplemented: 'That feature is not available yet — nothing was changed.',
    Internal:
        'Something went wrong inside the editor and nothing was changed — try again, and save your work if it persists.',
    InvalidArgument:
        'A value was not valid (a number, or text holding a character a document cannot contain), so nothing was changed — try again, and save your work if it keeps happening.',
    ControlContentLocked:
        'The content of this control is locked, so nothing was changed.',
    ControlLocked:
        'This control is locked and cannot be deleted. Its content can still be changed.',
    ControlNotTypable:
        'Nothing can be typed here — choose a value from the list, or tick the box with Space.',
    FormFieldFull: 'This field is full: it takes no more characters.',
    EquationReadOnly:
        'This equation holds something the editor cannot change yet, so it stays as it is — delete it and insert a new one to replace it.',
    PicturesTooLarge:
        'With these pictures the document would get too large to be opened again, so nothing was changed — make the pictures smaller first.',
    StyleNameTaken: 'There is a style with this name already — choose another one.',
    StyleNameInvalid:
        'A style needs a name of 1 to 253 characters without a comma, a semicolon, a backslash or a brace.',
};

/** Kinds the toast deliberately does not cover: a surface of their own
 *  shows them (`PackageTooLarge` / `EncryptedDocument` / `WrongPassword` /
 *  `InvalidDocument` / `DocumentUnreadable` by the File menu's open banner,
 *  copy in `openErrorCopy.ts`; `Protected` by the engine's own
 *  mode-specific sentence, see [`toastMessageFor`]). */
export const ERROR_KINDS_WITH_OWN_PRESENTATION = [
    'PackageTooLarge',
    'EncryptedDocument',
    'WrongPassword',
    'InvalidDocument',
    'DocumentUnreadable',
    'Protected',
] as const satisfies readonly ErrorKind[];

/** Exhaustiveness guard: `tsc` fails when `ErrorKind` gains a variant that
 *  is in neither list above (the Rust side is `tools/parity`). */
export const ERROR_KIND_PRESENTATION: Record<ErrorKind, 'toast' | 'own'> = {
    TrackedDeletionRefused: 'toast',
    CannotTrackChange: 'toast',
    OriginalView: 'toast',
    NoSelection: 'toast',
    NotInParagraph: 'toast',
    InStory: 'toast',
    InTableCell: 'toast',
    NoFieldAtCaret: 'toast',
    NoSuchTarget: 'toast',
    NotInHeaderFooter: 'toast',
    UnsupportedHere: 'toast',
    OutOfRange: 'toast',
    EmptyInput: 'toast',
    NestingTooDeep: 'toast',
    /* Issue #454 - these three are said like the others: somebody gave a
       command and it did not happen. What the app asks for by itself is said
       by a surface of its own (`errorOwners.ts`) or asked again. */
    NotReady: 'toast',
    Unimplemented: 'toast',
    Internal: 'toast',
    InvalidArgument: 'toast',
    ControlContentLocked: 'toast',
    ControlLocked: 'toast',
    ControlNotTypable: 'toast',
    FormFieldFull: 'toast',
    EquationReadOnly: 'toast',
    PicturesTooLarge: 'toast',
    StyleNameTaken: 'toast',
    StyleNameInvalid: 'toast',
    PackageTooLarge: 'own',
    EncryptedDocument: 'own',
    WrongPassword: 'own',
    InvalidDocument: 'own',
    DocumentUnreadable: 'own',
    Protected: 'own',
};

/** The engine's own sentence, without its `<Command>: `. */
const ownWords = (error: { message: string }): string =>
    error.message.replace(/^[A-Za-z][A-Za-z0-9]*: /, '');

/** What a surface that stays open on a refusal (a dialog) says about it: the
 *  toast's sentence, else the engine's own. What is in the way
 *  (`UnsupportedHere`) only the engine's own says, where it has the words.
 *  Nobody else says it then. */
export function refusalText(error: { kind?: ErrorKind | undefined; message: string }): string {
    saysItself(error);
    const own = ownWords(error);
    const said = tEngine(own);
    if (error.kind === 'UnsupportedHere' && (interfaceLanguage() === 'en' || said !== own)) {
        return `${said.charAt(0).toUpperCase()}${said.slice(1).replace(/\.$/, '')}.`;
    }
    const copy = error.kind === undefined ? undefined : ERROR_TOAST_COPY[error.kind];
    return copy === undefined ? said : tEngine(copy);
}

export interface ErrorToastProps {
    /** Auto-dismiss delay in ms (default 4000). */
    durationMs?: number;
    /** Extra / overriding copy per error kind. */
    copy?: Partial<Record<ErrorKind, string>>;
}

/** The toast text for an error, or `undefined` when it is not toasted.
 *  Issue #345 — a `Protected` refusal (the open document's enforced
 *  `w:documentProtection`) without host copy shows the engine's own,
 *  mode-specific explanation ("This document is protected (filling in
 *  forms): only form fields …"), its `<Command>: ` prefix dropped. */
export function toastMessageFor(
    error: (ErrorEventLike & { kind?: ErrorKind | undefined }) | undefined,
    copy: Partial<Record<ErrorKind, string>> = ERROR_TOAST_COPY,
): string | undefined {
    if (!error || error.kind === undefined || isShownByItsControl(error)) return undefined;
    const text = copy[error.kind];
    return text === undefined && error.kind === 'Protected' ? ownWords(error) : text;
}

export const ErrorToast: Component<ErrorToastProps> = (props) => {
    const state = createEditorState();
    const [message, setMessage] = createSignal<string | undefined>(undefined);
    let timer: ReturnType<typeof setTimeout> | undefined;

    const say = (text: string) => {
        setMessage(text);
        if (timer !== undefined) clearTimeout(timer);
        timer = setTimeout(() => {
            timer = undefined;
            setMessage(undefined);
        }, props.durationMs ?? 4000);
    };
    createEffect(() => {
        const error = state.lastError();
        const text = toastMessageFor(error, { ...ERROR_TOAST_COPY, ...props.copy });
        if (error !== undefined && text !== undefined) unlessSaid(error, () => say(text));
    });
    onCleanup(() => {
        if (timer !== undefined) clearTimeout(timer);
    });

    return (
        <div class="nge-toast" role="status" aria-atomic="true">
            <Show when={message()}>
                {(text) => (
                    <div class="nge-toast__message" data-nge-toast="error">
                        <span class="nge-toast__icon" aria-hidden="true">
                            !
                        </span>
                        <span class="nge-toast__text">{tEngine(text())}</span>
                    </div>
                )}
            </Show>
        </div>
    );
};
