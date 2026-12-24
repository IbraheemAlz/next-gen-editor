/**
 * pictureIcons — the picture tools' pictograms, drawn in the current text
 * colour. They show what happens on the PAGE, so they do not mirror in a
 * right-to-left host. Decorative (`aria-hidden`): the button names itself.
 */
import type { Component, ParentComponent } from 'solid-js';

const Icon: ParentComponent = (props) => (
    <svg
        width="16"
        height="16"
        viewBox="0 0 16 16"
        fill="none"
        stroke="currentColor"
        stroke-width="1.5"
        aria-hidden="true"
    >
        {props.children}
    </svg>
);

export const CropIcon: Component = () => (
    <Icon>
        <path d="M4.5 1v10.5H15M1 4.5h10.5V15" />
    </Icon>
);

/** A turn to the right; to the left it is the same, mirrored. */
const TURN = 'M12.9 9.5A5.2 5.2 0 1 1 11.6 4.3M12.6 1.2v3.9H8.7';

export const RotateRightIcon: Component = () => (
    <Icon>
        <path d={TURN} />
    </Icon>
);

export const RotateLeftIcon: Component = () => (
    <Icon>
        <path d={TURN} transform="matrix(-1 0 0 1 16 0)" />
    </Icon>
);

/** Two halves either side of the axis: the one there is, the one it makes. */
const Halves: Component = () => (
    <>
        <path d="M6 3v10H1.2z" fill="currentColor" />
        <path d="M10 3v10h4.8z" />
        <path d="M8 1v14" stroke-dasharray="2 1.5" stroke-width="1" />
    </>
);

export const FlipHorizontalIcon: Component = () => (
    <Icon>
        <Halves />
    </Icon>
);

export const FlipVerticalIcon: Component = () => (
    <Icon>
        <g transform="rotate(90 8 8)">
            <Halves />
        </g>
    </Icon>
);
