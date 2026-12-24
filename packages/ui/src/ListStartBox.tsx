/**
 * ListStartBox — "Start at…" of the numbering menu (issue #1222): the number of
 * the item at the caret, typed into a box; the items behind it count on
 * (`Command::SetListNumbering`, one undo step). In the digits of either script.
 */
import { createSignal, createUniqueId, type Component } from 'solid-js';
import { createEditorCommands } from '@nge/core';
import type { PopoverController } from './createPopover';
import { refusalText } from './ErrorToast';
import { t } from './language';
import { readCount } from './lineNumbersModel';
import { START_AT } from './pageNumbersModel';
import { toWesternDigits } from './typedNumber';
import './ListStartBox.css';

export const ListStartBox: Component<{ popover: PopoverController; number: number }> = (props) => {
    const cmd = createEditorCommands();
    const id = createUniqueId();
    /* The number as the box opened. */
    const [text, setText] = createSignal(String(props.number));
    const [message, setMessage] = createSignal('');

    const apply = async () => {
        const value = readCount(toWesternDigits(text()), START_AT);
        if (value === undefined) {
            setMessage(t('Enter a number from {min} to {max}.', START_AT));
            return;
        }
        const evt = await cmd.setListNumbering({ StartAt: { value } });
        if (evt.type === 'ERROR') setMessage(refusalText(evt));
        else props.popover.close();
    };

    return (
        <div class="nge-popover" aria-label={t('Start at…')} {...props.popover.box}>
            <form
                class="nge-list-start"
                noValidate
                onSubmit={(e) => {
                    e.preventDefault();
                    void apply();
                }}
            >
                <label for={id}>{t('Number of this item')}</label>
                <input
                    id={id}
                    class="nge-form__input"
                    type="text"
                    inputmode="numeric"
                    autocomplete="off"
                    dir="ltr"
                    value={text()}
                    onInput={(e) => {
                        setText(e.currentTarget.value);
                        setMessage('');
                    }}
                />
                <button
                    class="nge-btn nge-btn--primary"
                    type="submit"
                    data-nge-command="SET_LIST_NUMBERING"
                >
                    {t('OK')}
                </button>
                <p class="nge-form__message" role="alert">
                    <bdi>{message()}</bdi>
                </p>
            </form>
        </div>
    );
};
