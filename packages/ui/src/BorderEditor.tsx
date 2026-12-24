/**
 * BorderEditor — a reusable per-edge border editor shared by the cell
 * (issue #45) and paragraph (issue #41) border pickers.
 *
 * Model: a "pen" (style + width + colour) plus a 4-edge diagram. Picking
 * the pen sets the stroke that clicking an edge paints onto THAT edge
 * only, so each of top/right/bottom/left holds an independent stroke —
 * genuinely distinct per-edge styles, not one value fanned to all four.
 * "All" paints every edge with the current pen; "None" clears them.
 *
 * Controlled: renders `props.value` (a `BridgeCellBorders`, reused as the
 * paragraph-border wire type) and reports edits via `props.onChange`.
 */
import { createSignal, type Component } from 'solid-js';
import {
    type BridgeBorderStroke,
    type BridgeBorderStyle,
    type BridgeCellBorders,
} from '@nge/core';
import {
    DEFAULT_BORDER_EIGHTH_PT,
    MAX_BORDER_EIGHTH_PT,
    MIN_BORDER_EIGHTH_PT,
    penWidth,
} from './borderPen';
import { interfaceLanguage, t } from './language';
import { NumberField } from './NumberField';
import { fromHex } from './pagePalette';
import './BorderEditor.css';

const BORDER_STYLES: BridgeBorderStyle[] = [
    'Single',
    'Double',
    'Dotted',
    'Dashed',
];

type Edge = 'top' | 'right' | 'bottom' | 'left';
const EDGES: Edge[] = ['top', 'right', 'bottom', 'left'];
const EDGE_NAMES: Record<Edge, string> = {
    top: 'Top border',
    right: 'Right border',
    bottom: 'Bottom border',
    left: 'Left border',
};

export interface BorderEditorProps {
    value: BridgeCellBorders;
    onChange: (next: BridgeCellBorders) => void;
    /** Unique prefix for input ids so two editors can coexist. */
    idPrefix: string;
}

export const BorderEditor: Component<BorderEditorProps> = (props) => {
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

    const edgeOn = (edge: Edge): boolean => props.value[edge] !== undefined;

    const setEdge = (edge: Edge, stroke: BridgeBorderStroke | undefined) => {
        props.onChange({ ...props.value, [edge]: stroke });
    };

    const toggleEdge = (edge: Edge) => {
        if (edgeOn(edge)) {
            setEdge(edge, undefined);
        } else {
            /* Painting an edge also adopts it as the pen so a subsequent
               style tweak targets the edge the user just enabled. */
            setEdge(edge, pen());
        }
    };

    const applyAll = () => {
        const stroke = pen();
        props.onChange({
            top: stroke,
            right: stroke,
            bottom: stroke,
            left: stroke,
        });
    };

    const clearAll = () => {
        props.onChange({
            top: undefined,
            right: undefined,
            bottom: undefined,
            left: undefined,
        });
    };

    const edgeLabel = (edge: Edge): string =>
        edge.charAt(0).toUpperCase() + edge.slice(1);

    return (
        <div class="nge-borders">
            <div class="nge-borders__pen">
                <div class="nge-form__row">
                    <label
                        class="nge-form__label"
                        for={`${props.idPrefix}-border-style`}
                    >
                        {t('Style')}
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
                            <option value={s}>{t(s)}</option>
                        ))}
                    </select>
                </div>

                <div class="nge-form__row">
                    <label
                        class="nge-form__label"
                        for={`${props.idPrefix}-border-width`}
                    >
                        {t('Width')}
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
                            {t('⅛ pt — {n} pt', {
                                n: (penWidth(penWidthEighth()) / 8).toFixed(2),
                            })}
                        </span>
                    </div>
                </div>

                <div class="nge-form__row">
                    <label
                        class="nge-form__label"
                        for={`${props.idPrefix}-border-color`}
                    >
                        {t('Colour')}
                    </label>
                    <div class="nge-form__inline">
                        <input
                            id={`${props.idPrefix}-border-color-picker`}
                            class="nge-form__input nge-form__input--color"
                            type="color"
                            value={penColorHex()}
                            onInput={(e) => setPenColorHex(e.currentTarget.value)}
                            aria-label={t('Border colour picker')}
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

            <div class="nge-borders__diagram" role="group" aria-label={t('Edges')}>
                <div class="nge-borders__presets">
                    <button
                        class="nge-btn nge-btn--sm"
                        type="button"
                        onClick={applyAll}
                    >
                        {t('All')}
                    </button>
                    <button
                        class="nge-btn nge-btn--sm"
                        type="button"
                        onClick={clearAll}
                    >
                        {t('None')}
                    </button>
                </div>
                <div class="nge-borders__grid">
                    {EDGES.map((edge) => (
                        <button
                            class={`nge-borders__edge nge-borders__edge--${edge}${
                                edgeOn(edge) ? ' nge-borders__edge--on' : ''
                            }`}
                            type="button"
                            aria-pressed={edgeOn(edge)}
                            aria-label={t(EDGE_NAMES[edge])}
                            title={t(EDGE_NAMES[edge])}
                            onClick={() => toggleEdge(edge)}
                        >
                            {/* In Arabic two sides begin with the same letter. */}
                            {interfaceLanguage() === 'ar'
                                ? t(edgeLabel(edge))
                                : edgeLabel(edge).charAt(0)}
                        </button>
                    ))}
                    <span class="nge-borders__center" aria-hidden="true" />
                </div>
            </div>
        </div>
    );
};
