/**
 * ConvertDialog — what "Convert Text to Table" and "Convert Table to Text"
 * share (issue #920): an OK that sends one command, and the reason under the
 * boxes when the engine refuses it.
 */
import { createEffect, createUniqueId, on, type Component, type JSX } from 'solid-js';
import type { Event } from '@nge/core';
import { Dialog } from './Dialog';
import { createAnswer } from './dialogAnswer';
import { focusEditorInput } from './focus';
import { t } from './language';
import './OptionsForm.css';

export const noCharacter = (): string => t('Type the character to separate the text with.');

export const ConvertDialog: Component<{
    open: boolean;
    title: string;
    'data-nge-command': 'CONVERT_TEXT_TO_TABLE' | 'CONVERT_TABLE_TO_TEXT';
    onClose: () => void;
    /** The reply, or what is missing in the form. */
    apply: () => Promise<Event> | string;
    /** Changes with everything the user sets: an old message goes. */
    input: () => unknown;
    children: JSX.Element;
}> = (props) => {
    const id = createUniqueId();
    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    const answer = createAnswer(close);
    createEffect(on([() => props.open, () => props.input()], () => answer.say('')));

    const apply = () => {
        const asked = props.apply();
        if (typeof asked !== 'string') return asked;
        answer.say(asked);
        return false;
    };
    return (
        <Dialog
            open={props.open}
            title={props.title}
            onClose={close}
            size="sm"
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={close}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={id}
                        {...{ 'data-nge-command': props['data-nge-command'] }}
                        disabled={answer.busy()}
                    >
                        {t('OK')}
                    </button>
                </>
            }
        >
            <form
                id={id}
                class="nge-form"
                noValidate
                onSubmit={(e) => {
                    e.preventDefault();
                    void answer.send(apply);
                }}
                onKeyDown={(e) => {
                    /* Enter is OK in every field, as in Word; the browser
                       leaves out a list. */
                    if (e.key !== 'Enter' || !(e.target instanceof HTMLSelectElement)) return;
                    e.preventDefault();
                    e.currentTarget.requestSubmit();
                }}
            >
                {props.children}
                <p class="nge-form__message" role="alert">
                    <bdi>{answer.problem()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
