/**
 * BorderEditor — the lines of the selected cells (issues #45 / #1067), each a
 * button of the diagram: a click on one gives it the line of the pen
 * (`LinePen`) or takes it away, so every line can look different. "All" gives
 * the four sides the line of the pen, "None" takes every line away, the two
 * across a cell with them. The box in the middle shows the lines as they will
 * look. A line that is switched off is one of style `None`; one without a value
 * is a line the cells do not share.
 *
 * Controlled: renders `props.value` and reports edits via `props.onChange`.
 */
import { For, Show, untrack, type Component } from 'solid-js';
import type { BridgeBorderStroke } from '@nge/core';
import { penLike } from './borderDraft';
import {
    BORDER_NAMES,
    DIAGONALS,
    isDrawn,
    LINE_NAMES,
    NO_LINE,
    SIDES,
    type CellLine,
    type CellLines,
} from './cellPropertiesForm';
import { interfaceLanguage, t } from './language';
import { createLinePen, LinePen } from './LinePen';
import { LineSketch } from './LineSketch';
import './BorderEditor.css';

const LINES: readonly CellLine[] = [...SIDES, ...DIAGONALS];

export interface BorderEditorProps {
    value: CellLines;
    onChange: (next: CellLines) => void;
    /** Unique prefix for input ids so two editors can coexist. */
    idPrefix: string;
    onRefused: (why: string) => void;
}

export const BorderEditor: Component<BorderEditorProps> = (props) => {
    /* It opens with the first line one sees, else with Word's. */
    const pen = createLinePen(
        untrack(() => penLike(LINES.map((line) => props.value[line]).find(isDrawn))),
    );

    const edgeOn = (edge: CellLine): boolean => isDrawn(props.value[edge]);
    const pressed = (edge: CellLine) =>
        props.value[edge] === undefined ? 'mixed' : edgeOn(edge);

    const toggleEdge = (edge: CellLine) =>
        props.onChange({ ...props.value, [edge]: edgeOn(edge) ? NO_LINE : pen.line() });

    const setLines = (edges: readonly CellLine[], stroke: BridgeBorderStroke) =>
        props.onChange({
            ...props.value,
            ...Object.fromEntries(edges.map((edge) => [edge, stroke])),
        });

    return (
        <div class="nge-borders">
            <LinePen pen={pen} idPrefix={props.idPrefix} onRefused={props.onRefused} />

            <div class="nge-borders__diagram" role="group" aria-label={t('Edges')}>
                <div class="nge-borders__presets">
                    <button
                        class="nge-btn nge-btn--sm"
                        type="button"
                        onClick={() => setLines(SIDES, pen.line())}
                    >
                        {t('All')}
                    </button>
                    <button
                        class="nge-btn nge-btn--sm"
                        type="button"
                        onClick={() => setLines(LINES, NO_LINE)}
                    >
                        {t('None')}
                    </button>
                </div>
                <div class="nge-borders__grid">
                    <For each={LINES}>
                        {(edge) => (
                            <button
                                class={`nge-borders__edge nge-borders__edge--${edge}`}
                                classList={{ 'nge-borders__edge--on': edgeOn(edge) }}
                                type="button"
                                aria-pressed={pressed(edge)}
                                aria-label={t(BORDER_NAMES[edge])}
                                title={t(BORDER_NAMES[edge])}
                                onClick={() => toggleEdge(edge)}
                            >
                                <Show
                                    when={(DIAGONALS as readonly CellLine[]).includes(edge)}
                                    fallback={
                                        /* In Arabic two sides begin with the same letter. */
                                        interfaceLanguage() === 'ar'
                                            ? t(LINE_NAMES[edge])
                                            : LINE_NAMES[edge].charAt(0)
                                    }
                                >
                                    <LineSketch lines={{ [edge]: pen.line() }} size={14} bare />
                                </Show>
                            </button>
                        )}
                    </For>
                    <LineSketch lines={props.value} size={40} />
                </div>
            </div>
        </div>
    );
};
