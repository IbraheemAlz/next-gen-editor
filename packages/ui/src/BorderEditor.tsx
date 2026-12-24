/**
 * BorderEditor — a reusable per-edge border editor shared by the cell
 * (issue #45) and paragraph (issue #41) border pickers.
 *
 * Model: a "pen" (style + width + colour) plus a 4-edge diagram. Picking
 * the pen sets the stroke that clicking an edge paints onto THAT edge
 * only, so each of top/right/bottom/left holds an independent stroke —
 * genuinely distinct per-edge styles, not one value fanned to all four.
 * "All" paints every edge with the current pen; "None" clears them. The box
 * in the middle shows the lines as they will look.
 *
 * Controlled: renders `props.value` and reports edits via `props.onChange`.
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import { type BridgeBorderStroke, type BridgeBorderStyle } from '@nge/core';
import {
    DEFAULT_BORDER_EIGHTH_PT,
    MAX_BORDER_EIGHTH_PT,
    MIN_BORDER_EIGHTH_PT,
    penWidth,
} from './borderPen';
import {
    DIAGONALS,
    isDrawn,
    LINE_NAMES,
    NO_LINE,
    SIDES,
    type CellLine,
    type CellLines,
} from './cellPropertiesForm';
import { LineSketch } from './LineSketch';
import { NumberField } from './NumberField';
import { fromHex } from './pagePalette';
import './BorderEditor.css';

const BORDER_STYLES: BridgeBorderStyle[] = [
    'Single',
    'Double',
    'Dotted',
    'Dashed',
];

export interface BorderEditorProps {
    value: CellLines;
    onChange: (next: CellLines) => void;
    /** Unique prefix for input ids so two editors can coexist. */
    idPrefix: string;
    /** The lines of table cells: the two across a cell too (issue #1067). A
     *  line switched off is then one of style `None`, and one without a value
     *  a line the cells do not share. */
    cells?: boolean;
}

export const BorderEditor: Component<BorderEditorProps> = (props) => {
    const lines = (): readonly CellLine[] => (props.cells ? [...SIDES, ...DIAGONALS] : SIDES);
    const off = () => (props.cells ? NO_LINE : undefined);
    /* The "pen": what a click paints onto an edge. Independent of the
       stored per-edge strokes so different edges can carry different
       styles (pick pen → click top; change pen → click bottom). */
    const [penStyle, setPenStyle] = createSignal<BridgeBorderStyle>('Single');
    /** As typed; `penWidth` is what it draws. */
    const [penWidthEighth, setPenWidthEighth] = createSignal<number>(DEFAULT_BORDER_EIGHTH_PT);
    const [penColorHex, setPenColorHex] = createSignal('#000000');

    const pen = (): BridgeBorderStroke => ({
        style: penStyle(),
        size_eighth_pt: penWidth(penWidthEighth()),
        color: fromHex(penColorHex()),
    });

    const edgeOn = (edge: CellLine): boolean => isDrawn(props.value[edge]);
    const pressed = (edge: CellLine) =>
        props.cells && props.value[edge] === undefined ? 'mixed' : edgeOn(edge);

    const toggleEdge = (edge: CellLine) =>
        props.onChange({ ...props.value, [edge]: edgeOn(edge) ? off() : pen() });

    const setLines = (edges: readonly CellLine[], stroke: BridgeBorderStroke | undefined) =>
        props.onChange({
            ...props.value,
            ...Object.fromEntries(edges.map((edge) => [edge, stroke])),
        });

    return (
        <div class="nge-borders">
            <div class="nge-borders__pen">
                <div class="nge-form__row">
                    <label
                        class="nge-form__label"
                        for={`${props.idPrefix}-border-style`}
                    >
                        Style
                    </label>
                    <select
                        id={`${props.idPrefix}-border-style`}
                        class="nge-form__select"
                        value={penStyle()}
                        onChange={(e) =>
                            setPenStyle(e.currentTarget.value as BridgeBorderStyle)
                        }
                    >
                        {BORDER_STYLES.map((s) => (
                            <option value={s}>{s}</option>
                        ))}
                    </select>
                </div>

                <div class="nge-form__row">
                    <label
                        class="nge-form__label"
                        for={`${props.idPrefix}-border-width`}
                    >
                        Width
                    </label>
                    <div class="nge-form__inline">
                        <NumberField
                            id={`${props.idPrefix}-border-width`}
                            class="nge-form__input"
                            min={MIN_BORDER_EIGHTH_PT}
                            max={MAX_BORDER_EIGHTH_PT}
                            step={1}
                            value={penWidthEighth()}
                            onNumber={setPenWidthEighth}
                            onLeave={() => setPenWidthEighth(penWidth)}
                            style={{ width: '72px' }}
                        />
                        <span class="nge-form__hint">
                            ⅛ pt — {(penWidth(penWidthEighth()) / 8).toFixed(2)} pt
                        </span>
                    </div>
                </div>

                <div class="nge-form__row">
                    <label
                        class="nge-form__label"
                        for={`${props.idPrefix}-border-color`}
                    >
                        Colour
                    </label>
                    <div class="nge-form__inline">
                        <input
                            id={`${props.idPrefix}-border-color-picker`}
                            class="nge-form__input nge-form__input--color"
                            type="color"
                            value={penColorHex()}
                            onInput={(e) => setPenColorHex(e.currentTarget.value)}
                            aria-label="Border colour picker"
                        />
                        <input
                            id={`${props.idPrefix}-border-color`}
                            class="nge-form__input"
                            type="text"
                            dir="ltr"
                            value={penColorHex()}
                            onInput={(e) => setPenColorHex(e.currentTarget.value)}
                        />
                    </div>
                </div>
            </div>

            <div class="nge-borders__diagram" role="group" aria-label="Edges">
                <div class="nge-borders__presets">
                    <button
                        class="nge-btn nge-btn--sm"
                        type="button"
                        onClick={() => setLines(SIDES, pen())}
                    >
                        All
                    </button>
                    <button
                        class="nge-btn nge-btn--sm"
                        type="button"
                        onClick={() => setLines(lines(), off())}
                    >
                        None
                    </button>
                </div>
                <div class="nge-borders__grid">
                    <For each={lines()}>
                        {(edge) => (
                            <button
                                class={`nge-borders__edge nge-borders__edge--${edge}`}
                                classList={{ 'nge-borders__edge--on': edgeOn(edge) }}
                                type="button"
                                aria-pressed={pressed(edge)}
                                aria-label={`${LINE_NAMES[edge]} border`}
                                title={`${LINE_NAMES[edge]} border`}
                                onClick={() => toggleEdge(edge)}
                            >
                                <Show
                                    when={(DIAGONALS as readonly CellLine[]).includes(edge)}
                                    fallback={LINE_NAMES[edge].charAt(0)}
                                >
                                    <LineSketch lines={{ [edge]: pen() }} size={14} bare />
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
