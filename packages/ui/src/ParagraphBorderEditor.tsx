/**
 * ParagraphBorderEditor — the edges of a paragraph (issues #657 / #824): the
 * pen (`LinePen`), a diagram whose edges take the pen's line at a click or
 * give it back, the line between two paragraphs among them, Word's settings
 * "None", "Box" and "Shadow" (issue #1170), and the distance of each line from
 * the text.
 *
 * Controlled: renders `props.value` and reports edits, with the edges they are
 * about, via `props.onChange`. The rules are `borderDraft.ts`; the look is the
 * cell editor's (`BorderEditor`).
 */
import { For, untrack, type Component } from 'solid-js';
import type { BorderEdges, BridgeBorderStroke, BridgeCellBorders } from '@nge/core';
import {
    BORDER_SETTINGS,
    borderSetting,
    clicked,
    EDGE_NAMES,
    lineLabel,
    MAX_SPACE_PT,
    openingPen,
    PARAGRAPH_EDGES,
    paragraphLine,
    shadowOn,
    SIDES,
    withEdges,
    type BorderSetting,
    type Edge,
} from './borderDraft';
import { interfaceLanguage, t } from './language';
import { LinePen, createLinePen } from './LinePen';
import { measureLabel } from './measure';
import { MeasureField } from './MeasureField';
import './BorderEditor.css';
import './ParagraphBorderEditor.css';

export interface ParagraphBorderEditorProps {
    value: BridgeCellBorders;
    /** The edges where the selected paragraphs have other lines, or some have
     *  none. */
    mixed: BorderEdges;
    /** The borders after the edit, and the edges it set. */
    onChange: (next: BridgeCellBorders, edges: readonly Edge[]) => void;
    /** What a box does not take was typed; it shows the old value again. */
    onRefused: (why: string) => void;
}

const MARKS: Record<Edge, string> = { top: 'T', right: 'R', bottom: 'B', left: 'L', between: '–' };
/** One Arabic letter says nothing: there the button has its word. */
const WORDS: Record<Edge, string> = {
    top: 'Top',
    right: 'Right',
    bottom: 'Bottom',
    left: 'Left',
    between: '–',
};
/** As they stand in Word's box, two in a row. */
const SPACES = [
    ['top', 'Top'],
    ['left', 'Left'],
    ['bottom', 'Bottom'],
    ['right', 'Right'],
] as const;

export const ParagraphBorderEditor: Component<ParagraphBorderEditorProps> = (props) => {
    const pen = createLinePen(untrack(() => openingPen(props.value)));
    const set = (
        edges: readonly Edge[],
        line: (edge: Edge) => BridgeBorderStroke | undefined,
    ): void => props.onChange(withEdges(props.value, edges, line), edges);
    const mixed = (edge: Edge): boolean => props.mixed[edge] === true;
    /** The pen's line on `edge`, with a shadow or without one, or
     *  (`undefined`) as each paragraph has it. */
    const drawn = (edge: Edge, shadow: boolean | undefined): BridgeBorderStroke => {
        const line = paragraphLine(pen.line(), edge, props.value[edge], mixed(edge));
        return shadow === undefined ? line : { ...line, shadow };
    };
    const choose = (setting: BorderSetting): void => {
        if (setting === 'none') set(PARAGRAPH_EDGES, () => undefined);
        else set(SIDES, (edge) => drawn(edge, setting === 'shadow'));
    };

    const EdgeButton: Component<{ edge: Edge }> = (own) => {
        const now = () => props.value[own.edge];
        const title = (): string => {
            const line = now();
            const name = t(EDGE_NAMES[own.edge]);
            if (mixed(own.edge)) return t('{edge}: the paragraphs differ', { edge: name });
            return line ? `${name}: ${lineLabel(line)}` : name;
        };
        return (
            <button
                class={`nge-borders__edge nge-borders__edge--${own.edge}`}
                classList={{
                    'nge-borders__edge--on': !mixed(own.edge) && now() !== undefined,
                }}
                type="button"
                aria-pressed={mixed(own.edge) ? 'mixed' : now() !== undefined}
                aria-label={t(EDGE_NAMES[own.edge])}
                title={title()}
                onClick={() =>
                    set([own.edge], (edge) => {
                        const shadow = shadowOn(props.value, edge, mixed(edge));
                        return clicked(now(), drawn(edge, shadow), mixed(edge));
                    })
                }
            >
                {interfaceLanguage() === 'en' ? MARKS[own.edge] : t(WORDS[own.edge])}
            </button>
        );
    };

    /** The distance of one line from the text, empty where it is not one. An
     *  edge without a line has none, and a picture border keeps the one it
     *  has; where the paragraphs differ, a click gives them one line first. */
    const SpaceField: Component<{ edge: Edge; label: string }> = (own) => {
        const now = () => {
            const line = props.value[own.edge];
            return mixed(own.edge) || line?.style === 'Art' ? undefined : line;
        };
        const id = () => `nge-para-border-space-${own.edge}`;
        return (
            <>
                <label class="nge-form__sublabel" for={id()}>
                    {own.label}
                </label>
                <MeasureField
                    id={id()}
                    unit="pt"
                    min={0}
                    max={MAX_SPACE_PT}
                    value={now()?.space_pt}
                    mixed={now() !== undefined}
                    onCommit={(pt) => {
                        const line = now();
                        if (line) set([own.edge], () => ({ ...line, space_pt: Math.round(pt) }));
                    }}
                    onReject={() =>
                        props.onRefused(
                            t('Enter a distance up to {max}.', {
                                max: measureLabel(MAX_SPACE_PT, 'pt'),
                            }),
                        )
                    }
                />
            </>
        );
    };

    return (
        <div class="nge-borders">
            <LinePen pen={pen} idPrefix="nge-para" onRefused={props.onRefused} />

            <div class="nge-borders__diagram" role="group" aria-label={t('Edges')}>
                <div class="nge-borders__presets" role="group" aria-label={t('Setting')}>
                    <For each={BORDER_SETTINGS}>
                        {([setting, label]) => (
                            <button
                                class="nge-btn nge-btn--sm"
                                type="button"
                                aria-pressed={borderSetting(props.value, props.mixed) === setting}
                                onClick={() => choose(setting)}
                            >
                                {t(label)}
                            </button>
                        )}
                    </For>
                </div>
                <div class="nge-borders__grid">
                    <For each={PARAGRAPH_EDGES}>{(edge) => <EdgeButton edge={edge} />}</For>
                </div>
            </div>

            <fieldset class="nge-borders__space">
                <legend class="nge-form__label">
                    {t('From text (0 to {max} pt)', { max: MAX_SPACE_PT })}
                </legend>
                <For each={SPACES}>
                    {([edge, label]) => <SpaceField edge={edge} label={t(label)} />}
                </For>
            </fieldset>
        </div>
    );
};
