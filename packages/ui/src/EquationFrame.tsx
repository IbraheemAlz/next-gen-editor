/**
 * EquationFrame — the box around the equation the caret is in (issue #898),
 * over ONE page card (mount one per page, like `ContentControls`). A DOM
 * overlay, never drawn into the canvas. An empty equation is only its place to
 * type into, so without the box one could not tell where it ends.
 *
 * It says once, for a screen reader, that the caret went into an equation and
 * what the equation reads as; what is typed there the input itself echoes.
 */
import { createEffect, createMemo, createSignal, Index, on, type Component } from 'solid-js';
import { createEditorState, deviceRatioFor } from '@nge/core';
import { t } from './language';
import './Equation.css';

export interface EquationFrameProps {
    /** 0-based index of the page this overlay covers. */
    pageIdx: number;
}

export const EquationFrame: Component<EquationFrameProps> = (props) => {
    const state = createEditorState();

    /** The equation the caret is in, on this page, in page-local CSS px. */
    const boxes = createMemo(() => {
        const inside = state.selectionKind()?.kind === 'EQUATION';
        const equation = inside ? state.equation() : undefined;
        if (!equation) return [];
        const geo = state.pageGeometry();
        const top = geo.tops[props.pageIdx] ?? (props.pageIdx === 0 ? 0 : undefined);
        if (top === undefined) return [];
        const height = geo.heights[props.pageIdx] ?? Number.POSITIVE_INFINITY;
        const ratio = deviceRatioFor(state.zoom(), window.devicePixelRatio || 1);
        return equation.rects.flatMap((r) =>
            r.y + r.h <= top || r.y >= top + height
                ? []
                : [{ x: r.x / ratio, y: (r.y - top) / ratio, w: r.w / ratio, h: r.h / ratio }],
        );
    });

    /** Which equation it is; nothing while the caret is in none here. */
    const entered = createMemo(() => {
        const at = boxes().length > 0 ? state.selection()?.start : undefined;
        return at && JSON.stringify(at);
    });
    const [said, setSaid] = createSignal('');
    createEffect(
        on(entered, (now) => {
            const text = state.equation()?.text;
            setSaid(
                now === undefined
                    ? ''
                    : text
                      ? t('Equation: {text}', { text })
                      : t('Equation, empty'),
            );
        }),
    );

    return (
        <div class="nge-equation-frames" data-page-index={props.pageIdx}>
            {/* By place, not by box: with every key it moves, and stays the
                same element. */}
            <Index each={boxes()}>
                {(b) => (
                    <div
                        class="nge-equation-frame"
                        aria-hidden="true"
                        style={{
                            left: `${b().x}px`,
                            top: `${b().y}px`,
                            width: `${b().w}px`,
                            height: `${b().h}px`,
                        }}
                    />
                )}
            </Index>
            <span class="nge-equation-frames__status" role="status">
                {said()}
            </span>
        </div>
    );
};
