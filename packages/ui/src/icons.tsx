/**
 * icons — issue #863: the ONE icon set of the ribbon, the status bar and the
 * panes. Lines on a 20 x 20 grid, drawn for this project, in the colour of the
 * text beside them, so light, dark, hover and disabled need no second picture.
 *
 * Decorative (`aria-hidden`): the button that shows one carries the name. The
 * little pages of the layout menus, which draw the choice itself (its columns,
 * its margins), are `layoutIcons.tsx`.
 */
import { For, Show, type Component } from 'solid-js';
import './icons.css';

/** A sheet of paper. */
const PAGE = 'M5.5 2.5h9a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-13a1 1 0 0 1 1-1z';
/** A comment. */
const BUBBLE =
    'M4 3.5h12A1.5 1.5 0 0 1 17.5 5v7.5A1.5 1.5 0 0 1 16 14h-5.5L7 17v-3H4a1.5 1.5 0 0 1-1.5-1.5V5A1.5 1.5 0 0 1 4 3.5z';
/** The lines of a list, beside its markers. */
const ITEMS = 'M8.5 5H17M8.5 10H17M8.5 15H17';
/** Paragraph mark. */
const PILCROW = 'M12.5 2.5H8.75a2.75 2.75 0 0 0 0 5.5H9.5M9.5 2.5v9.5M12 2.5V12';
/** A table's frame. */
const GRID = 'M4 3h12a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z';

const ICONS = {
    /* The strip */
    undo: 'M7 3.5 3 7.5l4 4M3.5 7.5H12a4.5 4.5 0 0 1 0 9H8',
    redo: 'M13 3.5l4 4-4 4M16.5 7.5H8a4.5 4.5 0 0 0 0 9h4',
    comments: `${BUBBLE}M6 7.3h8M6 10.2h5`,
    edit: 'M12.6 3.8l3.6 3.6L7 16.6l-4 .4.4-4zM10.8 5.6l3.6 3.6',
    chevron: 'M5.5 8 10 12.5 14.5 8',
    'chevron-up': 'M5.5 12 10 7.5l4.5 4.5',
    more: 'M4.5 10h.01M10 10h.01M15.5 10h.01',
    info: 'M10 2.75a7.25 7.25 0 1 0 0 14.5a7.25 7.25 0 0 0 0-14.5zM10 9.2v4.6M10 6.4h.01',
    close: 'M5 5l10 10M15 5 5 15',
    check: 'M4 10.5 8.2 14.7 16.5 5.8',

    /* Clipboard */
    paste: 'M7 4H5.5A1.5 1.5 0 0 0 4 5.5v10A1.5 1.5 0 0 0 5.5 17h9a1.5 1.5 0 0 0 1.5-1.5v-10A1.5 1.5 0 0 0 14.5 4H13M8 2.5h4a1 1 0 0 1 1 1v1.5H7V3.5a1 1 0 0 1 1-1z',
    cut: 'M3.5 14.7a2.2 2.2 0 1 0 4.4 0a2.2 2.2 0 1 0-4.4 0M12.1 14.7a2.2 2.2 0 1 0 4.4 0a2.2 2.2 0 1 0-4.4 0M7 12.9 13.3 3M13 12.9 6.7 3',
    'paste-text':
        'M7 4H5.5A1.5 1.5 0 0 0 4 5.5v10A1.5 1.5 0 0 0 5.5 17h9a1.5 1.5 0 0 0 1.5-1.5v-10A1.5 1.5 0 0 0 14.5 4H13M8 2.5h4a1 1 0 0 1 1 1v1.5H7V3.5a1 1 0 0 1 1-1zM7.5 9.5v-1h5v1M10 8.5V14M9 14h2',
    copy: 'M7 6.5A1.5 1.5 0 0 1 8.5 5h6A1.5 1.5 0 0 1 16 6.5v9a1.5 1.5 0 0 1-1.5 1.5h-6A1.5 1.5 0 0 1 7 15.5zM13 5v-.5A1.5 1.5 0 0 0 11.5 3h-6A1.5 1.5 0 0 0 4 4.5v9A1.5 1.5 0 0 0 5.5 15H7',
    painter: 'M5 3h9a1 1 0 0 1 1 1v2.5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM15 5h1.5a1 1 0 0 1 1 1v2.5a1 1 0 0 1-1 1H10a.5.5 0 0 0-.5.5v2M8.5 12h2a.5.5 0 0 1 .5.5v4a.5.5 0 0 1-.5.5h-2a.5.5 0 0 1-.5-.5v-4a.5.5 0 0 1 .5-.5z',

    /* Characters */
    'font-larger': 'M2 16.5 6.8 4.5h.4L12 16.5M3.6 12.5h6.8M13.5 6.5 16 4l2.5 2.5',
    'font-smaller': 'M3 16.5 7 6.5h.4l4 10M4.3 13.2h5.8M13.5 4.5 16 7l2.5-2.5',
    bold: 'M6 3.5h4.75a3.1 3.1 0 0 1 0 6.25H6zM6 9.75h5.5a3.35 3.35 0 0 1 0 6.75H6z',
    italic: 'M8.5 3.5H15M5 16.5h6.5M12 3.5l-4 13',
    underline: 'M5.5 3v5.75a4.5 4.5 0 0 0 9 0V3M4.5 17h11',
    strike: 'M14 5.6c-.7-1.3-2.1-2.1-4-2.1-2.3 0-4 1.1-4 2.9 0 1.5 1.1 2.3 3.2 2.9M3 10h14M6 14.2c.7 1.4 2.1 2.3 4.1 2.3 2.4 0 4.1-1.1 4.1-3 0-.5-.1-1-.4-1.4',
    subscript: 'M3 4.5l7.5 9M10.5 4.5l-7.5 9M13.6 13.4c.2-.8.9-1.4 1.8-1.4 1 0 1.8.6 1.8 1.5 0 1.3-2.3 2-3.5 3.5h3.7',
    superscript: 'M3 7.5l7.5 9M10.5 7.5l-7.5 9M13.6 4.4c.2-.8.9-1.4 1.8-1.4 1 0 1.8.6 1.8 1.5 0 1.3-2.3 2-3.5 3.5h3.7',
    'change-case': 'M2 15.5 6.2 4.5h.4l4.2 11M3.5 12h5.8M17.5 9.7v5.8M17.5 12.6a2.6 2.9 0 1 1-5.2 0a2.6 2.9 0 1 1 5.2 0z',
    caps: 'M1.8 15.5 5.6 4.5h.4l3.8 11M3 12h5.6M12 4.5v11M12 4.5h2.7a2.6 2.6 0 0 1 0 5.2H12M12 9.7h3.2a2.9 2.9 0 0 1 0 5.8H12',
    'small-caps': 'M1.8 15.5 6 4.5h.4l4.2 11M3.2 12h6M13 9v6.5M13 9h2.1a1.6 1.6 0 0 1 0 3.2H13M13 12.2h2.5a1.65 1.65 0 0 1 0 3.3H13',
    'clear-formatting': 'M2.5 14.5 6.8 3.5h.4l3 7.6M4 10.7h5.2M10 15.2l4.2-4.2a.7.7 0 0 1 1 0l2 2a.7.7 0 0 1 0 1L14.2 17h-2.4zM11.9 13.3l3 3M9 17h8.5',
    font: 'M2.5 16.5 8 3.5h.5L14 16.5M4.6 11.5h7.3M12.5 3.5H17v4.5M17 3.5l-4 4',
    'text-color': 'M5 13 9.75 2.5h.5L15 13M6.7 9.3h6.6',
    highlight: 'M12.3 2.8l4.4 4.4-6.2 6.2-2.6.3-2.1 1.1h-3l2.4-2.6.9-3.2zM6.1 9l4.4 4.4',

    /* Paragraphs */
    bullets: `${ITEMS}M3.3 5a.9.9 0 1 0 1.8 0a.9.9 0 1 0-1.8 0M3.3 10a.9.9 0 1 0 1.8 0a.9.9 0 1 0-1.8 0M3.3 15a.9.9 0 1 0 1.8 0a.9.9 0 1 0-1.8 0`,
    numbering: 'M8.5 4H17M8.5 10H17M8.5 16H17',
    'heading-numbers': 'M8 4H17M11.5 10H17M15.8 16H17',
    'list-remove': `${ITEMS}M2.7 8.4l3.1 3.2M5.8 8.4l-3.1 3.2`,
    outdent: 'M3 4h14M10 8h7M10 12h7M3 16h14M6.3 7.3 3.3 10l3 2.7',
    indent: 'M3 4h14M10 8h7M10 12h7M3 16h14M3.7 7.3l3 2.7-3 2.7',
    'align-start': 'M3 4.5h14M3 8.2h9M3 11.8h14M3 15.5h9',
    'align-center': 'M3 4.5h14M5.5 8.2h9M3 11.8h14M5.5 15.5h9',
    'align-end': 'M3 4.5h14M8 8.2h9M3 11.8h14M8 15.5h9',
    'align-justify': 'M3 4.5h14M3 8.2h14M3 11.8h14M3 15.5h14',
    ltr: `${PILCROW}M3.5 16h13M14 13.7l2.5 2.3-2.5 2.3`,
    rtl: `${PILCROW}M16.5 16h-13M6 13.7 3.5 16 6 18.3`,
    sort: 'M3.2 8.8 5.7 3l2.5 5.8M4.1 6.9h3.2M3.4 11.5h4.6l-4.6 5.5h4.6M14 3.5v13M11 13.5l3 3 3-3',
    paragraph: 'M16 3H8.5a4 4 0 0 0 0 8H10M10 3v14M13.5 3v14',
    'line-spacing': 'M9.5 4.5H17M9.5 10H17M9.5 15.5H17M4.8 4v12M2.8 6.2l2-2.2 2 2.2M2.8 13.8l2 2.2 2-2.2',
    borders: `${GRID}M10 3v14M3 10h14`,
    shading: 'M8.5 2.5l6.7 6.7-5.4 5.3a1.4 1.4 0 0 1-2 0L3 9.8a1.4 1.4 0 0 1 0-2l4-4M3.2 9.2h12M17 11.2c.8 1.1 1.2 1.8 1.2 2.4a1.2 1.2 0 0 1-2.4 0c0-.6.4-1.3 1.2-2.4z',
    styles: 'M3 4.5h8M3 8.2h5M3 11.8h4M8.5 16.5 12.8 6.5h.4l4.3 10M10.2 13h5.6',
    find: 'M8.5 3a5.5 5.5 0 1 0 0 11a5.5 5.5 0 0 0 0-11zM12.5 12.5 17 17',

    /* Insert */
    'page-break': 'M5 2.5v4a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1v-4M5 17.5v-4a1 1 0 0 1 1-1h8a1 1 0 0 1 1 1v4M2.5 10h2M7 10h2M11.5 10h2M16 10h1.5',
    table: `${GRID}M3 7.7h14M3 12.3h14M7.7 3v14M12.3 3v14`,
    picture: 'M4 3.5h12a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1zM3.3 15.7l4.5-4.8a1 1 0 0 1 1.4 0l5.2 5.4M11.6 13l1.5-1.6a1 1 0 0 1 1.4 0l2.3 2.4M11.7 7.2a1.1 1.1 0 1 0 2.2 0a1.1 1.1 0 1 0-2.2 0',
    link: 'M8.4 11.6a3.1 3.1 0 0 0 4.4 0l2.7-2.7a3.1 3.1 0 0 0-4.4-4.4L9.9 5.7M11.6 8.4a3.1 3.1 0 0 0-4.4 0l-2.7 2.7a3.1 3.1 0 0 0 4.4 4.4l1.2-1.2',
    bookmark: 'M6 3h8a.5.5 0 0 1 .5.5V17L10 13.7 5.5 17V3.5A.5.5 0 0 1 6 3z',
    'comment-add': `${BUBBLE}M10 6.2v5.2M7.4 8.8h5.2`,
    header: `${PAGE}M4.5 6.8h11M7 4.7h6`,
    footer: `${PAGE}M4.5 13.2h11M7 15.3h6`,
    'header-footer': `${PAGE}M4.5 6.2h11M4.5 13.8h11`,
    'page-number': `${PAGE}M9.1 6.5l-.9 7M12 6.5l-.9 7M7.2 8.6h6M6.8 11.4h6`,
    symbol: 'M4 16.5h4v-2.4A5.7 5.7 0 0 1 4.5 9a5.5 5.5 0 0 1 11 0 5.7 5.7 0 0 1-3.5 5.1v2.4h4',
    emoji: 'M10 2.75a7.25 7.25 0 1 0 0 14.5a7.25 7.25 0 0 0 0-14.5zM6.7 11.6c.7 1.4 1.9 2.1 3.3 2.1s2.6-.7 3.3-2.1M7.5 7.6v.6M12.5 7.6v.6',
    'horizontal-line': 'M2.5 10h15M5.5 5h9M5.5 15h9',
    'text-box': 'M3.5 4h13a.5.5 0 0 1 .5.5v11a.5.5 0 0 1-.5.5h-13a.5.5 0 0 1-.5-.5v-11a.5.5 0 0 1 .5-.5zM7 8.2V7h6v1.2M10 7v6M8.8 13h2.4',
    shapes: 'M3.5 8.5h8v8h-8zM8.63 8.5a4 4 0 1 1 2.87 2.87',
    'chart-column': 'M3 3v14h14M5.7 17v-5h2.6v5M9.7 17V6.5h2.6V17M13.7 17V9.5h2.6V17',
    'chart-bar': 'M3 3v14h14M3 4.7h9v2.6H3M3 8.7h12.5v2.6H3M3 12.7h6v2.6H3',
    'chart-line': 'M3 3v14h14M5.5 13.5 9 9l3 2.5 4.5-6',
    'chart-area': 'M3 3v14h14V5l-6.5 6L7 8.5l-4 4.5',
    'chart-pie': 'M10 2.75a7.25 7.25 0 1 0 0 14.5a7.25 7.25 0 0 0 0-14.5zM10 2.75V10l5.1 5.1',
    'chart-doughnut': 'M10 2.75a7.25 7.25 0 1 0 0 14.5a7.25 7.25 0 0 0 0-14.5zM10 6.9a3.1 3.1 0 1 0 0 6.2a3.1 3.1 0 0 0 0-6.2zM10 2.75V6.9M12.2 12.2l2.9 2.9',
    'shape-line': 'M4 4l12 12',
    'shape-arrow': 'M4 4l12 12M16 10.5V16h-5.5',
    'shape-rectangle': 'M3 5.5h14v9H3z',
    'shape-rounded-rectangle': 'M5.5 5.5h9A2.5 2.5 0 0 1 17 8v4a2.5 2.5 0 0 1-2.5 2.5h-9A2.5 2.5 0 0 1 3 12V8a2.5 2.5 0 0 1 2.5-2.5z',
    'shape-ellipse': 'M10 5c3.9 0 7 2.2 7 5s-3.1 5-7 5-7-2.2-7-5 3.1-5 7-5z',
    'shape-speech-bubble': 'M3 4h14v9H9l-3.5 4v-4H3z',
    field: 'M6.5 3.5h-2A1.5 1.5 0 0 0 3 5v10a1.5 1.5 0 0 0 1.5 1.5h2M13.5 3.5h2A1.5 1.5 0 0 1 17 5v10a1.5 1.5 0 0 1-1.5 1.5h-2M7 8.2h6M7 11.8h4',
    'field-codes': 'M7.5 3.5c-1.6 0-2 .8-2 2v2c0 1.4-.6 2.5-2 2.5 1.4 0 2 1.1 2 2.5v2c0 1.2.4 2 2 2M12.5 3.5c1.6 0 2 .8 2 2v2c0 1.4.6 2.5 2 2.5-1.4 0-2 1.1-2 2.5v2c0 1.2-.4 2-2 2',
    equation: 'M2.5 11h2.2l2.3 5.5L10.3 4h7.2M11.5 9l4.5 5.5M16 9l-4.5 5.5',

    /* Layout */
    orientation: 'M6 14.5H3.5a.5.5 0 0 1-.5-.5V3.5a.5.5 0 0 1 .5-.5h6.8a.5.5 0 0 1 .5.5V6M9 8.5h7.5a.5.5 0 0 1 .5.5v7a.5.5 0 0 1-.5.5H9a.5.5 0 0 1-.5-.5V9a.5.5 0 0 1 .5-.5z',
    'page-size': 'M8 2.5h8a.5.5 0 0 1 .5.5v10.5a.5.5 0 0 1-.5.5H8a.5.5 0 0 1-.5-.5V3a.5.5 0 0 1 .5-.5zM4 3v10.5M2.7 4.4 4 3l1.3 1.4M2.7 12.1 4 13.5l1.3-1.4M8 16.8h8M9.3 15.6 8 16.8 9.3 18M14.7 15.6l1.3 1.2-1.3 1.2',
    'page-color': `${PAGE}M10 6.5c1.8 2.3 2.7 3.8 2.7 5a2.7 2.7 0 0 1-5.4 0c0-1.2.9-2.7 2.7-5z`,
    watermark: `${PAGE}M7 13.7l2.6-6.9h.3l2.9 6.9M8 11.3h3.9`,
    /* The mark at the end of a line whose last word goes on below. */
    hyphenation: 'M3 5h14M3 10h8.5M14.5 10H17M3 15h10',
    'page-setup': `${PAGE}M7.3 6h5.4M7.3 9h5.4M7.3 12h3`,
    'indent-left': 'M3 3.5v13M7 6h10M7 10h7M7 14h10',
    'indent-right': 'M17 3.5v13M3 6h10M6 10h7M3 14h10',
    'space-before': 'M3 11.5h14M3 15.5h14M10 2.5v5.5M7.7 6 10 8.2 12.3 6',
    'space-after': 'M3 4.5h14M3 8.5h14M10 17.5V12M7.7 14 10 11.8l2.3 2.2',

    /* References */
    contents: 'M3 4.5h9.5M5 8.2h7.5M5 11.8h7.5M3 15.5h9.5M15.5 4.5H17M15.5 8.2H17M15.5 11.8H17M15.5 15.5H17',
    footnote: `${PAGE}M7.3 12h3.5M7.3 14.7h5.4M9.2 6.2l1.4-1v4.3`,
    endnote: `${PAGE}M7.3 5.5h5.4M7.3 8.2h5.4M9.2 12l1.4-1v4.3`,
    caption: 'M4 3h12a.5.5 0 0 1 .5.5v7a.5.5 0 0 1-.5.5H4a.5.5 0 0 1-.5-.5v-7A.5.5 0 0 1 4 3zM3.8 10.7l3.3-3.4a.6.6 0 0 1 .9 0l3.3 3.5M10.2 9.4l1.6-1.6a.6.6 0 0 1 .9 0l3 3M5.5 14h9M7.5 17h5',
    figures: 'M3 3.5h4.5V8H3zM3 12h4.5v4.5H3zM10 5.7h7M10 14.2h7',
    'cross-reference': 'M3 4.5h14M3 8h5.5M3 11.5h3.5M3 15.5h5.5M17 9v3.2a1 1 0 0 1-1 1h-6M12.3 10.9 10 13.2l2.3 2.3',
    refresh: 'M16.5 10a6.5 6.5 0 1 1-1.9-4.6L16.5 7.3M16.5 3.3v4h-4',

    /* Review */
    'word-count': 'M3 4.5h14M3 8.2h14M3 11.8h5M3 15.5h5M11.5 12.1l1.5-1v5.4M15 13c0-1 .6-1.7 1.4-1.7s1.4.6 1.4 1.4c0 1.4-2.2 2.2-2.9 3.8h3',
    'comment-delete': `${BUBBLE}M7.9 6.7l4.2 4.2M12.1 6.7l-4.2 4.2`,
    'comment-previous': `${BUBBLE}M11.2 6.3 8.7 8.8l2.5 2.5`,
    'comment-next': `${BUBBLE}M8.8 6.3l2.5 2.5-2.5 2.5`,
    'track-changes': 'M10.5 17h-5a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h8a1 1 0 0 1 1 1v3M7.3 6.5h4.4M7.3 9.5h3M16 9.2l1.8 1.8-5 5-2.2.4.4-2.2z',
    accept: 'M11 17H5.5a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h8a1 1 0 0 1 1 1v4.5M7.3 6.5h4.4M7.3 9.5h3M10.5 13.5l2.3 2.3 4.7-4.7',
    reject: 'M9.5 17h-4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h8a1 1 0 0 1 1 1v5M7.3 6.5h4.4M7.3 9.5h3M12.5 12l4.5 4.5M17 12l-4.5 4.5',
    'accept-all': 'M9.3 17H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1h7.5a1 1 0 0 1 1 1v3.7M6.5 2.7h7.8a1 1 0 0 1 1 1v5.5M5.7 8.4h4.1M5.7 11.4h2.6M10.5 13.7l2.3 2.3 4.7-4.7',
    'reject-all': 'M8.5 17H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1h7.5a1 1 0 0 1 1 1v3.7M6.5 2.7h7.8a1 1 0 0 1 1 1v5.5M5.7 8.4h4.1M5.7 11.4h2.6M12.5 12l4.5 4.5M17 12l-4.5 4.5',
    'change-previous': `${PAGE}M11.7 6.8 8.3 10l3.4 3.2`,
    'change-next': `${PAGE}M8.3 6.8l3.4 3.2-3.4 3.2`,
    'markup-view': `${PAGE}M8 6.5h5M8 10h5M8 13.5h3M2 8.3v3.4`,
    previous: 'M12.5 4.5 7 10l5.5 5.5',
    next: 'M7.5 4.5 13 10l-5.5 5.5',

    /* View */
    ruler: 'M3 6.5h14a.5.5 0 0 1 .5.5v6a.5.5 0 0 1-.5.5H3a.5.5 0 0 1-.5-.5V7a.5.5 0 0 1 .5-.5zM5.5 6.5v3M8.5 6.5v2M11.5 6.5v3M14.5 6.5v2',
    'formatting-marks': 'M15 3.5H8.25a3.75 3.75 0 0 0 0 7.5H9.5M9.5 3.5v13M13 3.5v13',
    'hidden-text': 'M5.75 12.5 10 3l4.25 9.5M7.3 9h5.4M3.5 16.5h.01M6.75 16.5h.01M10 16.5h.01M13.25 16.5h.01M16.5 16.5h.01',
    anchor: 'M10 6a1.75 1.75 0 1 0 0-3.5A1.75 1.75 0 0 0 10 6zM10 6v11.5M6.5 9h7M3.5 11.5c.3 3.5 3 6 6.5 6s6.2-2.5 6.5-6',
    navigation: 'M4 3.5h12a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1zM8.5 3.5v13M5 6.7h1.5M5 9.2h1.5M5 11.7h1.5',
    'dark-mode': 'M16.7 12.3A7 7 0 0 1 7.7 3.3a7 7 0 1 0 9 9z',
    'light-mode': 'M10 6.7a3.3 3.3 0 1 0 0 6.6a3.3 3.3 0 0 0 0-6.6zM10 2v1.7M10 16.3V18M2 10h1.7M16.3 10H18M4.3 4.3l1.2 1.2M14.5 14.5l1.2 1.2M4.3 15.7l1.2-1.2M14.5 5.5l1.2-1.2',
    'system-mode': 'M3.5 4h13a.5.5 0 0 1 .5.5v8a.5.5 0 0 1-.5.5h-13a.5.5 0 0 1-.5-.5v-8a.5.5 0 0 1 .5-.5zM10 13v3.5M6.5 16.5h7',
    minus: 'M4.5 10h11',
    plus: 'M10 4.5v11M4.5 10h11',
    'zoom-in': 'M8.5 3a5.5 5.5 0 1 0 0 11a5.5 5.5 0 0 0 0-11zM12.5 12.5 17 17M8.5 6v5M6 8.5h5',
    'fit-width': 'M3 4v12M17 4v12M5.5 10h9M7.6 7.8 5.4 10l2.2 2.2M12.4 7.8l2.2 2.2-2.2 2.2',
    lock: 'M6.5 9V6.5a3.5 3.5 0 0 1 7 0V9M5.5 9h9A1.5 1.5 0 0 1 16 10.5v5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 4 15.5v-5A1.5 1.5 0 0 1 5.5 9zM10 12v2',
    settings:
        'M10 7.4a2.6 2.6 0 1 0 0 5.2a2.6 2.6 0 0 0 0-5.2zM8.5 4.2L8.7 2.1L11.3 2.1L11.5 4.2L13.1 4.9L14.7 3.5L16.5 5.3L15.1 6.9L15.8 8.5L17.9 8.7L17.9 11.3L15.8 11.5L15.1 13.1L16.5 14.7L14.7 16.5L13.1 15.1L11.5 15.8L11.3 17.9L8.7 17.9L8.5 15.8L6.9 15.1L5.3 16.5L3.5 14.7L4.9 13.1L4.2 11.5L2.1 11.3L2.1 8.7L4.2 8.5L4.9 6.9L3.5 5.3L5.3 3.5L6.9 4.9z',
    language: 'M10 2.75a7.25 7.25 0 1 0 0 14.5a7.25 7.25 0 0 0 0-14.5zM2.9 10h14.2M10 2.75c2 2 3 4.4 3 7.25s-1 5.25-3 7.25c-2-2-3-4.4-3-7.25s1-5.25 3-7.25z',

    /* Pictures */
    crop: 'M5.5 2.5v12h12M2.5 5.5h12v12',
    'rotate-right': 'M16.1 11.9A6.5 6.5 0 1 1 14.5 5.4M15.7 1.5v4.9h-4.9',
    'rotate-left': 'M3.9 11.9A6.5 6.5 0 1 0 5.5 5.4M4.3 1.5v4.9h4.9',
    'flip-horizontal': 'M7.5 4v12H2zM12.5 4v12H18zM10 2.5v2M10 7v2M10 11.5v2M10 16v2',
    'flip-vertical': 'M4 7.5h12V2zM4 12.5h12V18zM2.5 10h2M7 10h2M11.5 10h2M16 10h2',
    'picture-size': 'M3.5 9V3.5H9M16.5 11v5.5H11M4 4l12 12',
    'picture-change': 'M3.5 9V4.5a1 1 0 0 1 1-1H11M9 1.5l2 2-2 2M16.5 11v4.5a1 1 0 0 1-1 1H9M11 14.5l-2 2 2 2M6 6.5h8v7H6zM6.3 12.8l2.2-2.4 1.9 2 1.2-1.2 2.1 2.2',
    'picture-reset': 'M9 3.5h6.5a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1V11M6 2 3.5 4.5 6 7M3.8 4.5H8a3.7 3.7 0 0 1 3.7 3.7v2',
    'alt-text': 'M4 3.5h12a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1zM6 7.5h8M6 10h8M6 12.5h5',
    'shape-fill': 'M8.7 3 3.4 8.3a1 1 0 0 0 0 1.4l4.4 4.4a1 1 0 0 0 1.4 0L15 8.3zM3.3 9h11M16.2 11.3c.9 1.2 1.3 2 1.3 2.6a1.3 1.3 0 0 1-2.6 0c0-.6.4-1.4 1.3-2.6zM3 17h14',
    'shape-outline': 'M12.8 3.5l3.2 3.2-7.6 7.6-3.9.7.7-3.9zM11 5.3l3.2 3.2M3 17.3h14',
    'text-margins': 'M4 3.5h12a.5.5 0 0 1 .5.5v12a.5.5 0 0 1-.5.5H4a.5.5 0 0 1-.5-.5V4a.5.5 0 0 1 .5-.5zM7 7.5h6M7 10h6M7 12.5h4',
    'wrap-inline': 'M3 4h14M3 16h14M3 12.5h3M14 12.5h3M7.5 6.8h5v5.7h-5z',
    'wrap-square': 'M3 4h14M3 16h14M3 8h2.5M3 12h2.5M14.5 8H17M14.5 12H17M7.5 7h5v6h-5z',
    'wrap-tight': 'M3 4h14M3 16h14M3 8h4M3 12h4M13 8h4M13 12h4M10 6.5l3 3.5-3 3.5L7 10z',
    'wrap-through': 'M3 4h14M3 16h14M3 8h4M3 12h4M13 8h4M13 12h4M10 6.5l3 3.5-3 3.5L7 10zM9 10h2',
    'wrap-top-and-bottom': 'M3 3.5h14M3 16.5h14M5.5 6.5h9v7h-9z',
    'wrap-behind': 'M5.5 5h9v10h-9zM3 8.3h14M3 11.7h14',
    'wrap-in-front': 'M5.5 5h9v10h-9zM5.7 13.2l2.8-3 2.4 2.5 1.4-1.4 2 2M3 8.3h1M16 8.3h1M3 11.7h1M16 11.7h1',

    /* Tables */
    'table-design': `${GRID}M3 7.7h14M7.7 7.7V17M11 14.5l3.8-3.8 1.2 1.2-3.8 3.8-1.6.4z`,
    'table-layout': `${GRID}M3 7.7h14M10 7.7V17M5.3 12.3h2.4M12.3 12.3h2.4`,
    'text-line': 'M2.5 14.5 6 5.5l3.5 9M3.8 11.3h4.4M11.8 10h5.7M15.2 7.7l2.3 2.3-2.3 2.3',
    'row-above': 'M3 10.5h14v6H3zM10 10.5v6M10 2.5V8M7.3 5.2h5.4',
    'row-below': 'M3 3.5h14v6H3zM10 3.5v6M10 12v5.5M7.3 14.8h5.4',
    'column-left': 'M10.5 3h6v14h-6zM10.5 10h6M2.5 10H8M5.2 7.3v5.4',
    'column-right': 'M3.5 3h6v14h-6zM3.5 10h6M12 10h5.5M14.8 7.3v5.4',
    'delete-cells': `${GRID}M3 8h14M8 3v14M11 11l4 4M15 11l-4 4`,
    'merge-cells': `${GRID}M3 7h14M3 13h14M5.5 10h3M7.2 8.8 8.5 10l-1.3 1.2M14.5 10h-3M12.8 8.8 11.5 10l1.3 1.2`,
    'split-cell': `${GRID}M10 3v3.5M10 8.2v3.6M10 13.5V17M7.5 10h-3M5.8 8.8 4.5 10l1.3 1.2M12.5 10h3M14.2 8.8l1.3 1.2-1.3 1.2`,
} as const;

export type IconName = keyof typeof ICONS;

/** They read from the start of the line to its end: turned round where the
 *  shell runs from right to left. Letters, pages, pictures and what is called
 *  left or right are not. */
const MIRRORED: ReadonlySet<IconName> = new Set<IconName>([
    'undo',
    'redo',
    'bullets',
    'numbering',
    'heading-numbers',
    'list-remove',
    'outdent',
    'indent',
    'line-spacing',
    'contents',
    'figures',
    'cross-reference',
    'comments',
    'comment-previous',
    'comment-next',
    'change-previous',
    'change-next',
    'previous',
    'next',
    'navigation',
]);

/** The numbers in front of the lines of an icon, a row each. In a thinner line,
 *  or three of them are one dark stroke; and they stay readable where the icon
 *  turns round with the shell. */
const NUMBERS: Partial<Record<IconName, readonly string[]>> = {
    numbering: [
        'M2.7 3 4.2 2.1V5.9',
        'M2.7 9.2a1.35 1.2 0 0 1 2.7 0c0 .8-.9 1.5-2.7 2.7h2.8',
        'M2.8 14.1h2.4l-1.5 1.5a1.2 1.2 0 1 1-1.2 1.7',
    ],
    'heading-numbers': [
        'M2.6 3 4 2.1V5.9',
        'M2.6 9 4 8.1V11.9M5.8 11.9h.01M7.3 9 8.7 8.1V11.9',
        'M2.6 15 4 14.1V17.9M5.8 17.9h.01M7.3 15 8.7 14.1V17.9M10.5 17.9h.01M12 15 13.4 14.1V17.9',
    ],
};

export const ICON_NAMES = Object.keys(ICONS) as IconName[];

export interface IconProps {
    name: IconName;
    /** Side in CSS px. Default 20. */
    size?: number;
}

export const Icon: Component<IconProps> = (props) => (
    <svg
        class="nge-icon"
        classList={{ 'nge-icon--mirror': MIRRORED.has(props.name) }}
        data-icon={props.name}
        width={props.size ?? 20}
        height={props.size ?? 20}
        viewBox="0 0 20 20"
        aria-hidden="true"
    >
        <path
            d={ICONS[props.name]}
            stroke-width={props.name === 'more' ? 2.4 : props.name === 'bold' ? 2 : undefined}
        />
        <For each={NUMBERS[props.name]}>{(row) => <path class="nge-icon__number" d={row} />}</For>
    </svg>
);

/** The arrow on a button that opens a menu. */
export const Chevron: Component = () => (
    <svg
        class="nge-icon nge-icon--chevron"
        width="12"
        height="12"
        viewBox="0 0 20 20"
        aria-hidden="true"
    >
        <path d={ICONS.chevron} />
    </svg>
);

/** The mark of a menu row that is on; an empty place when it is off. */
export const Tick: Component<{ on: boolean }> = (props) => (
    <span class="nge-menu__check" aria-hidden="true">
        <Show when={props.on}>
            <Icon name="check" size={16} />
        </Show>
    </span>
);
