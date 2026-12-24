/**
 * layoutIcons — the little pages of the layout menus: a sheet with its text
 * (or its margins, its borders) drawn as lines, in the current text colour.
 * They show the PAGE, so they do not mirror in a right-to-left host.
 * Decorative (`aria-hidden`): the label beside them names the choice.
 */
import { For, Show, type Component, type ParentComponent } from 'solid-js';
import type { PageBorderSides, PageNumberPlace } from '@nge/core';
import type { ColumnPreset } from './columnsModel';
import type { Margins } from './marginPresets';
import type { NumberedArea } from './pageNumbersModel';
import { PAGE_SIZES, upright, type Paper } from './pageSizes';

const PAGE = { x: 4.5, y: 2.5, width: 15, height: 19 };

/** On a button the lines are as heavy as those of the other icons, and
 *  farther apart. */
const isSmall = (size: number | undefined): boolean => size !== undefined && size <= 20;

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

/** The distance between two lines of text. */
const lineGap = (size: number | undefined): number => (isSmall(size) ? 4 : 2.5);

const Drawing: ParentComponent<{ size?: number | undefined }> = (props) => (
    <svg
        class="nge-icon"
        width={props.size ?? 24}
        height={props.size ?? 24}
        viewBox="0 0 24 24"
        style={{ 'stroke-width': isSmall(props.size) ? '1.6' : '1' }}
        aria-hidden="true"
    >
        {props.children}
    </svg>
);

const Sheet: ParentComponent<{ size?: number | undefined }> = (props) => (
    <Drawing size={props.size}>
        <rect x={PAGE.x} y={PAGE.y} width={PAGE.width} height={PAGE.height} rx="0.5" />
        {props.children}
    </Drawing>
);

/** A sheet laid out in the preset's columns. */
export const ColumnsIcon: Component<{ columns: ColumnPreset | 'more'; size?: number }> = (
    props,
) => {
    const lines = () => {
        const out: string[] = [];
        for (const [x, width] of COLUMN_BANDS[props.columns]) {
            for (let y = 6; y <= 18.5; y += lineGap(props.size)) out.push(`M${x} ${y}h${width}`);
        }
        return out.join('');
    };
    return (
        <Sheet size={props.size}>
            <path d={lines()} />
        </Sheet>
    );
};

/** The border of a page, one side after the other. */
const BORDER_LINES: Record<keyof PageBorderSides, string> = {
    top: 'M7 5H17',
    left: 'M7 5V19',
    bottom: 'M7 19H17',
    right: 'M17 5V19',
};

/** A sheet with a line along each of `sides`; the others are dotted in.
 *  `shadow`: the box is thicker below and on the right (issue #1170). */
export const PageBordersIcon: Component<{
    sides: PageBorderSides;
    shadow?: boolean;
    size?: number;
}> = (props) => (
    <Sheet size={props.size}>
        <Show when={props.shadow}>
            <path d="M8.75 19.75H17.75V6.75" stroke-width={2} stroke-linecap="square" />
        </Show>
        <For each={Object.entries(BORDER_LINES) as [keyof PageBorderSides, string][]}>
            {([side, d]) => (
                <path
                    d={d}
                    stroke-width={props.sides[side] ? 2 : 1}
                    stroke-linecap="square"
                    stroke-dasharray={props.sides[side] ? undefined : '0.5 2.5'}
                />
            )}
        </For>
    </Sheet>
);

/** A sheet whose lines carry a number each. */
export const LineNumbersIcon: Component<{ size?: number }> = (props) => (
    <Sheet size={props.size}>
        <path d="M10 6h7M10 10h7M10 14h7M10 18h7" />
        <path d="M7 5v2M7 9v2M7 13v2M7 17v2" stroke-width="1.5" />
    </Sheet>
);

/** Where a number stands across the sheet. */
const NUMBER_X: Record<PageNumberPlace, number> = { Left: 7, Center: 10.5, Right: 14 };

/** A sheet with its page number in the header or footer. */
export const PageNumberIcon: Component<{
    area: NumberedArea;
    place: PageNumberPlace;
    size?: number;
}> = (props) => (
    <Sheet size={props.size}>
        <path d={props.area === 'Header' ? 'M7 11h10M7 14h10M7 17h10' : 'M7 7h10M7 10h10M7 13h10'} />
        <rect
            x={NUMBER_X[props.place]}
            y={props.area === 'Header' ? 5 : 16.5}
            width="3"
            height="2.5"
            fill="currentColor"
        />
    </Sheet>
);

/** A sheet whose first letter stands as tall as its first lines. */
export const DropCapIcon: Component<{ inMargin?: boolean; size?: number }> = (props) => (
    <Sheet size={props.size}>
        <path
            d={props.inMargin ? 'M10 6h7M10 9h7M10 12h7M10 15h7M10 18h7' : 'M13 6h4M13 9h4M13 12h4M7 15h10M7 18h10'}
        />
        <path d={props.inMargin ? 'M6 6h3M7.5 6v6' : 'M7.5 6h4M9.5 6v6'} stroke-width="1.75" />
    </Sheet>
);

/** The longest sheet of the list fills the picture's height. */
const LONGEST_PT = Math.max(...PAGE_SIZES.map(({ paper }) => paper.height));
/** The least a side is drawn with: a small sheet stays a sheet. */
const LEAST = 6;

/** A sheet of this size as it lies, its text running across it. The sizes are
 *  drawn closer to each other than they are. */
export const PageIcon: Component<{ page: Paper; size?: number }> = (props) => {
    const box = () => {
        const { width, height } = props.page;
        const long = 12 + 9 * Math.min(1, upright(props.page).height / LONGEST_PT);
        const k = long / Math.max(width, height, 1);
        const [w, h] = [Math.max(LEAST, width * k), Math.max(LEAST, height * k)];
        return { x: 12 - w / 2, y: 12 - h / 2, w, h };
    };
    const lines = () => {
        const { x, y, w, h } = box();
        const out: string[] = [];
        for (let at = y + 3; at <= y + h - 2.5; at += lineGap(props.size)) {
            out.push(`M${x + 2.5} ${at}h${w - 5}`);
        }
        return out.join('');
    };
    return (
        <Drawing size={props.size}>
            <rect x={box().x} y={box().y} width={box().w} height={box().h} rx="0.5" />
            <path d={lines()} />
        </Drawing>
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
