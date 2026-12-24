/**
 * SuperSubButtons — the subscript (X₂) and superscript (X²) switches.
 *
 * `TextAttrs.script` holds a `VerticalScript` (Normal | Superscript |
 * Subscript): it is *named* `script` but carries the vertical position, not
 * the writing system.
 */
import { type Component } from 'solid-js';
import { FormatToggle } from './FormatToggle';

export const SuperSubButtons: Component = () => (
    <>
        <FormatToggle
            attr="Subscript"
            label="Subscript"
            icon="subscript"
            shortcut="subscript"
            class="nge-vscript__btn"
            on={(a) => a.script === 'Subscript'}
            mixed={(m) => m.subscript === true}
        />
        <FormatToggle
            attr="Superscript"
            label="Superscript"
            icon="superscript"
            shortcut="superscript"
            class="nge-vscript__btn"
            on={(a) => a.script === 'Superscript'}
            mixed={(m) => m.superscript === true}
        />
    </>
);
