/**
 * MenuRow — a row of the page's menu (issue #1185), as data: what it says, what
 * it does and, while it can do nothing here, why. Label and hint are the
 * English words; they are translated here, where they are drawn.
 */
import { Show, type Component } from 'solid-js';
import { Icon, Tick, type IconName } from './icons';
import { t } from './language';

export interface MenuRow {
    readonly label: string;
    readonly hint?: string;
    readonly icon?: IconName;
    /** The key that does the same. */
    readonly keys?: string;
    /** Why it cannot be chosen now, ready to read; it is grey then. */
    readonly why?: () => string | undefined;
    /** It is a switch: is it on? */
    readonly on?: () => boolean;
    readonly danger?: boolean;
    readonly run: () => unknown;
}

export const MenuRowItem: Component<{ row: MenuRow; onChoose: (row: MenuRow) => void }> = (
    props,
) => {
    const why = () => props.row.why?.();
    const hint = () => (props.row.hint === undefined ? undefined : t(props.row.hint));
    return (
        <li role="none">
            <button
                class="nge-menu__item"
                classList={{ 'nge-menu__item--danger': props.row.danger === true }}
                type="button"
                role={props.row.on ? 'menuitemcheckbox' : 'menuitem'}
                aria-checked={props.row.on?.()}
                title={why() ?? hint()}
                disabled={why() !== undefined}
                onClick={() => props.onChoose(props.row)}
            >
                <Show when={!props.row.on && props.row.icon} fallback={<Tick on={props.row.on?.() === true} />}>
                    {(icon) => <Icon name={icon()} size={16} />}
                </Show>
                {t(props.row.label)}
                <Show when={props.row.keys}>
                    {(keys) => <kbd class="nge-menu__aside">{keys()}</kbd>}
                </Show>
            </button>
        </li>
    );
};
