/**
 * FontOptions — the rows of every font list (the box in the ribbon, the Font
 * dialog, Drop Cap): the editor's fonts, then under a heading each those inside
 * the open document (issue #1306) and the user's own (issue #1307).
 *
 * A `<select>` writes its value after these rows: read `registry.groups()` in
 * the effect that does.
 */
import { For, type Component } from 'solid-js';
import { useFontRegistry, type FontChoice } from '@nge/core';
import { t } from './language';

export const FontOptions: Component<{
    /** A dot behind the fonts that are not loaded yet. */
    marked?: boolean;
}> = (props) => {
    const registry = useFontRegistry();
    const Row: Component<{ font: FontChoice }> = (row) => (
        <option value={row.font.id}>
            {row.font.label}
            {props.marked && registry.stateOf(row.font.id) !== 'loaded' ? ' ·' : ''}
        </option>
    );
    return (
        <>
            <For each={registry.fonts()}>{(font) => <Row font={font} />}</For>
            <For each={registry.groups()}>
                {(group) => (
                    <optgroup label={t(group.label)}>
                        <For each={group.fonts}>{(font) => <Row font={font} />}</For>
                    </optgroup>
                )}
            </For>
        </>
    );
};
