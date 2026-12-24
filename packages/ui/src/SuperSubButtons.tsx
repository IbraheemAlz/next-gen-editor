/**
 * SuperSubButtons — the subscript (X₂) and superscript (X²) switches.
 *
 * `TextAttrs.script` holds a `VerticalScript` (Normal | Superscript |
 * Subscript): it is *named* `script` but carries the vertical position, not
 * the writing system.
 */
import { type Component } from 'solid-js';
import { FormatToggle } from './FormatToggle';
import { t } from './language';

export const SuperSubButtons: Component = () => (
    <>
        <FormatToggle
            attr="Subscript"
            label={t('Subscript')}
            icon="subscript"
            shortcut="subscript"
            class="nge-vscript__btn"
            on={(a) => a.script === 'Subscript'}
            mixed={(m) => m.subscript === true}
        />
        <FormatToggle
            attr="Superscript"
            label={t('Superscript')}
            icon="superscript"
            shortcut="superscript"
            class="nge-vscript__btn"
            on={(a) => a.script === 'Superscript'}
            mixed={(m) => m.superscript === true}
        />
    </>
);
