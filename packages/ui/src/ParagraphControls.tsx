/**
 * ParagraphControls — the paragraph's own numbers (issue #863 split the old
 * strip into the places Word has them in): on Home the indent steps, the line
 * spacing and the shading; on Layout the boxes for the indents and the spacing
 * (issue #815). Every one of them acts on all paragraphs of the selection and
 * shows what they have in common; a box is blank where they differ.
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    formatShortcutLabel,
    requestUi,
    useEngine,
    withShortcut,
    type FormatShortcutId,
} from '@nge/core';
import { ColorButton, TEXT_SWATCHES } from './ColorPickers';
import { createMenu } from './createMenu';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { PT_PER_INCH } from './measure';
import { protectionGate } from './protectionGate';
import { MAX_SPACING_PT, SPACING_STEP_PT } from './spacingPt';
import { ToolbarNumber } from './ToolbarNumber';

/** One step of the indent for each paragraph, from the indent it shows; a list
 *  item changes its level (issue #848: what Ctrl+M / Ctrl+Shift+M post). */
export const IndentButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'formatSelection');
    const disabled = () => state.selection() === undefined || gate.locked();
    return (
        <>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label={t('Decrease indent')}
                title={gate.title(withShortcut(t('Decrease indent'), 'indent-less'))}
                disabled={disabled()}
                data-nge-again
                onClick={() => void cmd.formatSelection('IndentLess')}
            >
                <Icon name="outdent" />
            </button>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label={t('Increase indent')}
                title={gate.title(withShortcut(t('Increase indent'), 'indent-more'))}
                disabled={disabled()}
                data-nge-again
                onClick={() => void cmd.formatSelection('IndentMore')}
            >
                <Icon name="indent" />
            </button>
        </>
    );
};

const LINE_SPACINGS: readonly { lines: number; key?: FormatShortcutId }[] = [
    { lines: 1, key: 'spacing-single' },
    { lines: 1.15 },
    { lines: 1.5, key: 'spacing-one-and-half' },
    { lines: 2, key: 'spacing-double' },
    { lines: 2.5 },
    { lines: 3 },
];

/** What Word's "Add Space Before / After Paragraph" adds. */
const ADDED_SPACE_PT = 12;

export const LineSpacingMenu: Component = () => {
    const engine = useEngine();
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setLineSpacing', 'setParagraphSpacing');
    const isLine = (lines: number) => {
        const now = state.paragraphSpacing().line;
        return now !== undefined && Math.abs(now - lines) < 0.005;
    };
    const Space: Component<{ side: 'before' | 'after' }> = (props) => {
        const has = () => {
            const { before_pt, after_pt } = state.paragraphSpacing();
            return ((props.side === 'before' ? before_pt : after_pt) ?? 0) > 0;
        };
        return (
            <li role="none">
                <button
                    class="nge-menu__item"
                    type="button"
                    role="menuitem"
                    onClick={() => {
                        const pt = has() ? 0 : ADDED_SPACE_PT;
                        menu.close();
                        void cmd.setParagraphSpacing(
                            props.side === 'before' ? { beforePt: pt } : { afterPt: pt },
                        );
                    }}
                >
                    {t(
                        props.side === 'before'
                            ? has()
                                ? 'Remove space before paragraph'
                                : 'Add space before paragraph'
                            : has()
                              ? 'Remove space after paragraph'
                              : 'Add space after paragraph',
                    )}
                </button>
            </li>
        );
    };
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Line spacing')}
                title={gate.title(t('Line and paragraph spacing'))}
                disabled={state.selection() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="line-spacing" />
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={LINE_SPACINGS}>
                        {({ lines, key }) => (
                            <li role="none">
                                <button
                                    class="nge-menu__item"
                                    type="button"
                                    role="menuitemradio"
                                    aria-checked={isLine(lines)}
                                    onClick={() => {
                                        menu.close();
                                        void cmd.setLineSpacing(lines);
                                    }}
                                >
                                    {Number.isInteger(lines) ? lines.toFixed(1) : lines}
                                    <Show when={key}>
                                        {(id) => (
                                            <span class="nge-menu__aside">
                                                {formatShortcutLabel(id())}
                                            </span>
                                        )}
                                    </Show>
                                </button>
                            </li>
                        )}
                    </For>
                    <li role="separator" class="nge-menu__separator" />
                    <Space side="before" />
                    <Space side="after" />
                    <li role="separator" class="nge-menu__separator" />
                    <li role="none">
                        <button
                            class="nge-menu__item"
                            type="button"
                            role="menuitem"
                            onClick={() => {
                                menu.close();
                                requestUi(engine, 'paragraph-dialog');
                            }}
                        >
                            {t('Line spacing options…')}
                        </button>
                    </li>
                </ul>
            </Show>
        </div>
    );
};

export const ParagraphShadingButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'setParagraphShading');
    const [last, setLast] = createSignal<string | undefined>(undefined);
    return (
        <ColorButton
            label={t('Paragraph shading colour')}
            icon="shading"
            swatches={TEXT_SWATCHES}
            color={last()}
            clearLabel={t('No colour')}
            gate={gate}
            onPick={([r, g, b], hex) => {
                setLast(hex);
                void cmd.setParagraphShading({ r, g, b, a: 255 });
            }}
            onClear={() => {
                setLast(undefined);
                void cmd.setParagraphShading(undefined);
            }}
        />
    );
};

/** Word's limit for an indent, on either side of the margin. */
const MAX_INDENT_PT = 22 * PT_PER_INCH;

/** The indents from the left and the right margin. The document counts them
 *  from the side its text starts on, the boxes from the sides of the page
 *  (issue #1200): the engine turns each paragraph's around by its own
 *  direction. */
export const IndentBoxes: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'setParagraphProperties');
    const Box: Component<{ side: 'left' | 'right' }> = (props) => (
        <ToolbarNumber
            face={
                <>
                    <Icon name={props.side === 'left' ? 'indent-left' : 'indent-right'} />
                    <span class="nge-btn__word">
                        {t(props.side === 'left' ? 'Left' : 'Right')}
                    </span>
                </>
            }
            label={t(props.side === 'left' ? 'Indent left (in)' : 'Indent right (in)')}
            title={gate.title(
                t(
                    props.side === 'left'
                        ? 'Indent from the left margin, in inches'
                        : 'Indent from the right margin, in inches',
                ),
            )}
            value={
                props.side === 'left'
                    ? state.paragraphSpacing().left_pt
                    : state.paragraphSpacing().right_pt
            }
            unit="in"
            step={0.1}
            min={-MAX_INDENT_PT}
            max={MAX_INDENT_PT}
            disabled={state.selection() === undefined || gate.locked()}
            data-nge-command="SET_PARAGRAPH_PROPERTIES"
            onCommit={(pt) =>
                cmd.setParagraphProperties({
                    set: props.side === 'left' ? { left_pt: pt } : { right_pt: pt },
                })
            }
        />
    );
    return (
        <>
            <Box side="left" />
            <Box side="right" />
        </>
    );
};

export const SpacingBoxes: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'setParagraphSpacing');
    const Box: Component<{ side: 'before' | 'after' }> = (props) => (
        <ToolbarNumber
            face={
                <>
                    <Icon name={props.side === 'before' ? 'space-before' : 'space-after'} />
                    <span class="nge-btn__word">
                        {t(props.side === 'before' ? 'Before' : 'After')}
                    </span>
                </>
            }
            label={t(props.side === 'before' ? 'Spacing before (pt)' : 'Spacing after (pt)')}
            title={gate.title(
                t(
                    props.side === 'before'
                        ? 'Spacing before the paragraph, in points'
                        : 'Spacing after the paragraph, in points',
                ),
            )}
            value={
                props.side === 'before'
                    ? state.paragraphSpacing().before_pt
                    : state.paragraphSpacing().after_pt
            }
            unit="pt"
            step={SPACING_STEP_PT}
            min={0}
            max={MAX_SPACING_PT}
            disabled={state.selection() === undefined || gate.locked()}
            data-nge-command="SET_PARAGRAPH_SPACING"
            onCommit={(pt) =>
                cmd.setParagraphSpacing(
                    props.side === 'before' ? { beforePt: pt } : { afterPt: pt },
                )
            }
        />
    );
    return (
        <>
            <Box side="before" />
            <Box side="after" />
        </>
    );
};
