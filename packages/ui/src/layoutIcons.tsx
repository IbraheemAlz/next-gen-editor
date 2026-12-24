/**
 * layoutIcons — the little pages of the Columns and Margins menus: a sheet
 * with its text drawn as lines, in the current text colour. They show the
 * PAGE, so they do not mirror in a right-to-left host. Decorative
 * (`aria-hidden`): the label beside them names the choice.
 */
import { For, type Component, type ParentComponent } from 'solid-js';
import type { ColumnPreset } from './columnsModel';
import type { Margins } from './marginPresets';

const PAGE = { x: 4.5, y: 2.5, width: 15, height: 19 };
const LINE_GAP = 2.5;

/** The sheet's text columns, left to right: `[x, width]`. */
const COLUMN_BANDS: Record<ColumnPreset | 'more', readonly (readonly [number, number])[]> = {
    one: [[7, 10]],
    two: [
        [7, 4.25],
        [12.75, 4.25],
    ],
    three: [
        [7, 2.5],
        [10.75, 2.5],
        [14.5, 2.5],
    ],
    left: [
        [7, 2.75],
        [11.25, 5.75],
    ],
    right: [
        [7, 5.75],
        [14.25, 2.75],
    ],
    more: [
        [7, 1.75],
        [9.75, 1.75],
        [12.5, 1.75],
        [15.25, 1.75],
    ],
};

const Sheet: ParentComponent<{ size?: number | undefined }> = (props) => (
    <svg
        width={props.size ?? 24}
        height={props.size ?? 24}
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        aria-hidden="true"
    >
        <rect x={PAGE.x} y={PAGE.y} width={PAGE.width} height={PAGE.height} rx="0.5" />
        {props.children}
    </svg>
);

/** A sheet laid out in the preset's columns. */
export const ColumnsIcon: Component<{ columns: ColumnPreset | 'more'; size?: number }> = (
    props,
) => {
    const lines = () => {
        const out: string[] = [];
        for (const [x, width] of COLUMN_BANDS[props.columns]) {
            for (let y = 6; y <= 18.5; y += LINE_GAP) out.push(`M${x} ${y}h${width}`);
        }
        return out.join('');
    };
    return (
        <Sheet size={props.size}>
            <path d={lines()} />
        </Sheet>
    );
};

/** A sheet with the margins drawn to scale (a letter page). */
export const MarginsIcon: Component<{ margins: Margins; size?: number }> = (props) => {
    const k = PAGE.width / 612;
    const left = () => PAGE.x + props.margins.left * k;
    const right = () => PAGE.x + PAGE.width - props.margins.right * k;
    const top = () => PAGE.y + props.margins.top * k;
    const bottom = () => PAGE.y + PAGE.height - props.margins.bottom * k;
    const guides = () => [
        `M${left()} ${PAGE.y}V${PAGE.y + PAGE.height}`,
        `M${right()} ${PAGE.y}V${PAGE.y + PAGE.height}`,
        `M${PAGE.x} ${top()}H${PAGE.x + PAGE.width}`,
        `M${PAGE.x} ${bottom()}H${PAGE.x + PAGE.width}`,
    ];
    return (
        <Sheet size={props.size}>
            <For each={guides()}>{(d) => <path d={d} stroke-dasharray="1.5 1" />}</For>
        </Sheet>
    );
};
