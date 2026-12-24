/**
 * TableStylePreview — one tile of the table style gallery (issue #864): the
 * engine's 5 x 5 sample cells as a small picture. Colours are the
 * document's, so they are never themed.
 */
import { For, type Component } from 'solid-js';
import type { TableStyleTile } from '@nge/core';

const SIDE = 5;
const W = 11;
const H = 8;

export const TableStylePreview: Component<{ tile: TableStyleTile; rtl: boolean }> = (props) => {
    const at = (i: number) => ({ x: (i % SIDE) * W, y: Math.floor(i / SIDE) * H });
    return (
        <svg
            class="nge-tdesign__preview"
            viewBox={`-1 -1 ${SIDE * W + 2} ${SIDE * H + 2}`}
            aria-hidden="true"
        >
            <g transform={props.rtl ? `translate(${SIDE * W} 0) scale(-1 1)` : undefined}>
                <rect width={SIDE * W} height={SIDE * H} fill="#FFFFFF" />
                <For each={props.tile.cells}>
                    {(cell, i) => {
                        const { x, y } = at(i());
                        return (
                            <>
                                <rect
                                    x={x}
                                    y={y}
                                    width={W}
                                    height={H}
                                    fill={cell.fill ?? 'none'}
                                />
                                <line
                                    x1={x + 2}
                                    x2={x + W - 2}
                                    y1={y + H / 2}
                                    y2={y + H / 2}
                                    stroke={cell.text ?? '#000000'}
                                    stroke-width={cell.bold ? 1.6 : 0.8}
                                />
                            </>
                        );
                    }}
                </For>
                <For each={props.tile.cells}>
                    {(cell, i) => {
                        const { x, y } = at(i());
                        const sides = [
                            { color: cell.top, x1: x, y1: y, x2: x + W, y2: y },
                            { color: cell.bottom, x1: x, y1: y + H, x2: x + W, y2: y + H },
                            { color: cell.start, x1: x, y1: y, x2: x, y2: y + H },
                            { color: cell.end, x1: x + W, y1: y, x2: x + W, y2: y + H },
                        ];
                        return (
                            <For each={sides.filter((s) => s.color !== undefined)}>
                                {(s) => (
                                    <line
                                        x1={s.x1}
                                        y1={s.y1}
                                        x2={s.x2}
                                        y2={s.y2}
                                        stroke={s.color}
                                        stroke-width={0.8}
                                    />
                                )}
                            </For>
                        );
                    }}
                </For>
            </g>
        </svg>
    );
};
