/**
 * ClipboardButton — Home > Paste, with Cut and Copy in its list as in Word
 * (issue #863). The clipboard belongs to the host's text input, which also has
 * the keys: it answers these requests, with everything it knows about the
 * selection.
 */
import { Show, type Component } from 'solid-js';
import { createEditorState, onApple, requestUi, useEngine, type UiRequest } from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon, type IconName } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';

const key = (letter: string) => (onApple() ? `⌘${letter}` : `Ctrl+${letter}`);

export const ClipboardButton: Component = () => {
    const engine = useEngine();
    const state = createEditorState();
    const pasteGate = protectionGate(state, 'pasteHtml', 'pastePlain');
    const cutGate = protectionGate(state, 'deleteAtCaret');
    const menu = createMenu();
    const ready = () => state.selection() !== undefined;
    const Row: Component<{
        request: UiRequest;
        icon: IconName;
        name: string;
        keys: string;
        locked?: boolean;
        title?: string | undefined;
    }> = (props) => (
        <li role="none">
            <button
                role="menuitem"
                class="nge-menu__item"
                type="button"
                title={props.title}
                disabled={props.locked}
                onClick={() => {
                    menu.close();
                    requestUi(engine, props.request);
                }}
            >
                <Icon name={props.icon} />
                {props.name}
                <kbd class="nge-menu__aside">{key(props.keys)}</kbd>
            </button>
        </li>
    );
    return (
        <div class="nge-split">
            <button
                class="nge-btn"
                type="button"
                title={pasteGate.title(t('Paste ({keys})', { keys: key('V') }))}
                disabled={!ready() || pasteGate.locked()}
                onClick={() => requestUi(engine, 'paste')}
            >
                <Icon name="paste" />
                <span class="nge-btn__word">{t('Paste')}</span>
            </button>
            <button
                class="nge-btn nge-split__arrow"
                type="button"
                aria-label={t('Clipboard options')}
                title={t('Cut, Copy, Paste')}
                disabled={!ready()}
                {...menu.trigger}
            >
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <Row
                        request="cut"
                        icon="cut"
                        name={t('Cut')}
                        keys="X"
                        locked={cutGate.locked()}
                        title={cutGate.title('') || undefined}
                    />
                    <Row request="copy" icon="copy" name={t('Copy')} keys="C" />
                    <li role="separator" class="nge-menu__separator" />
                    <Row
                        request="paste"
                        icon="paste"
                        name={t('Paste')}
                        keys="V"
                        locked={pasteGate.locked()}
                        title={pasteGate.title('') || undefined}
                    />
                    <Row
                        request="paste-text"
                        icon="paste-text"
                        name={t('Keep text only')}
                        keys="Shift+V"
                        locked={pasteGate.locked()}
                        title={pasteGate.title(
                            t('The words alone; they take the look of the text around them'),
                        )}
                    />
                </ul>
            </Show>
        </div>
    );
};
