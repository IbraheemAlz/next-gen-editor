/**
 * LineSketch — a small picture of a cell with its lines (issue #1067): the
 * preview of the border editor and the pictures of the Borders menu. Only a
 * picture: whoever shows it says the same in words.
 */
import { For, Show, type Component } from 'solid-js';
import type { BridgeBorderStroke } from '@nge/core';
import { DIAGONALS, isDrawn, SIDES, type CellLine, type CellLines } from './cellPropertiesForm';
import { toHex } from './pagePalette';
import './LineSketch.css';

export interface LineSketchProps {
    lines: CellLines;
    /** Its side in pixels. */
    size: number;
    /** Without the dotted frame that stands for the cell. */
    bare?: boolean;
}

const PLACE: Record<CellLine, readonly [number, number, number, number]> = {
    top: [0, 0, 1, 0],
    right: [1, 0, 1, 1],
    bottom: [0, 1, 1, 1],
    left: [0, 0, 0, 1],
    tl2br: [0, 0, 1, 1],
    tr2bl: [1, 0, 0, 1],
};

/** From an eighth of a point to a pixel, kept small enough for the picture. */
const width = (line: BridgeBorderStroke) => Math.min(4, Math.max(1, line.size_eighth_pt / 6));

const DASHES: { [style in BridgeBorderStroke['style']]?: string } = {
    Dotted: '1 2',
    Dashed: '4 2',
    DashSmallGap: '4 1',
    DotDash: '4 2 1 2',
    DotDotDash: '4 2 1 2 1 2',
};
/** Whether a line consists of several; the picture shows two of them. */
const isCompound = (line: BridgeBorderStroke) => /^(Double|Triple|Thin|Thick.)/.test(line.style);

export const LineSketch: Component<LineSketchProps> = (props) => {
    /* Room for half of the thickest line. */
    const at = (v: number) => 2 + v * (props.size - 4);
    const place = (line: CellLine) => {
        const [x1, y1, x2, y2] = PLACE[line];
        return { x1: at(x1), y1: at(y1), x2: at(x2), y2: at(y2) };
    };
    return (
        <svg
            class="nge-linesketch"
            width={props.size}
            height={props.size}
            viewBox={`0 0 ${props.size} ${props.size}`}
            aria-hidden="true"
        >
            <Show when={!props.bare}>
                <rect
                    class="nge-linesketch__cell"
                    x={2}
                    y={2}
                    width={props.size - 4}
                    height={props.size - 4}
                />
            </Show>
            <For each={[...SIDES, ...DIAGONALS]}>
                {(line) => (
                    <Show when={isDrawn(props.lines[line]) && props.lines[line]}>
                        {(stroke) => (
                            <>
                                <line
                                    {...place(line)}
                                    stroke={stroke().color ? toHex(stroke().color!) : 'currentColor'}
                                    stroke-width={isCompound(stroke()) ? 3 : width(stroke())}
                                    stroke-dasharray={DASHES[stroke().style]}
                                />
                                <Show when={isCompound(stroke())}>
                                    <line {...place(line)} class="nge-linesketch__gap" />
                                </Show>
                            </>
                        )}
                    </Show>
                )}
            </For>
        </svg>
    );
};
