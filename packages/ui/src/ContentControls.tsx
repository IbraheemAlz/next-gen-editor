/**
 * ContentControls - issue #862: what is drawn around the content control the
 * selection is in, over ONE page card (mount one per page, like
 * `CommentHighlights`). A DOM overlay, never drawn into the canvas.
 *
 * As in Word: nothing at rest; with the caret inside, a thin frame with a
 * small tab above its start (six dots, then the title), in the control's own
 * colour. Around whole paragraphs it is one frame from the text's start to
 * the margin, inside a line it hugs the text. A control whose appearance is
 * "hidden" gets neither (the button of a list or a date stays: it is the
 * only way in by mouse). A press on the tab selects the whole content.
 *
 * A list and a date have a button at the frame's end that opens the list or
 * the calendar; Alt+Down does the same from the text. Both close with Escape,
 * a press outside, or the caret leaving the control, and hand the focus back
 * to the document. What is chosen goes through `cmd.setControlValue`; a check
 * box is ticked by the click itself (`ts/src/input/pointer.ts`) or by Space
 * (the engine).
 *
 * Everything shown comes from `createEditorState().contentControl`.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    For,
    on,
    onCleanup,
    onMount,
    Show,
    type Component,
    type JSX,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    deviceRatioFor,
    type ControlKind,
    type ControlState,
} from '@nge/core';
import { DatePopup } from './ContentControlDate';
import type { Ymd } from './controlCalendar';
import { createMenu } from './createMenu';
import { focusEditorInput } from './focus';
import { t } from './language';
import { protectionGate } from './protectionGate';
import './ContentControls.css';

export interface ContentControlsProps {
    /** 0-based index of the page this overlay covers. */
    pageIdx: number;
}

interface Box {
    /** Position in `ControlState.rects`. */
    index: number;
    x: number;
    y: number;
    w: number;
    h: number;
}

/** What a kind is called where the control has no title, and to a screen
 *  reader. */
const KIND_NAME: Record<ControlKind['type'], string> = {
    RICH_TEXT: 'text',
    PLAIN_TEXT: 'text',
    CHECK_BOX: 'check box',
    DROP_DOWN_LIST: 'drop-down list',
    COMBO_BOX: 'combo box',
    DATE: 'date',
    PICTURE: 'picture',
    REPEATING_SECTION: 'repeating section',
    REPEATING_SECTION_ITEM: 'item of a repeating section',
    OTHER: 'content control',
};

const isList = (k: ControlKind): k is Extract<ControlKind, { type: 'DROP_DOWN_LIST' | 'COMBO_BOX' }> =>
    k.type === 'DROP_DOWN_LIST' || k.type === 'COMBO_BOX';

/** What a screen reader hears when the caret enters the control. */
export function controlAnnouncement(c: ControlState): string {
    const name = KIND_NAME[c.kind.type];
    const parts = c.title === '' || c.title === name ? [t(name)] : [c.title, t(name)];
    if (c.kind.type === 'CHECK_BOX') parts.push(t(c.kind.checked ? 'ticked' : 'not ticked'));
    if (c.content_locked) parts.push(t('locked'));
    const what = parts.join(t(', '));
    if (c.content_locked) return `${what}.`;
    if (c.kind.type === 'CHECK_BOX') return t('{what}. Space changes it.', { what });
    if (isList(c.kind)) return t('{what}. Alt+Down opens the list.', { what });
    if (c.kind.type === 'DATE') return t('{what}. Alt+Down opens the calendar.', { what });
    return `${what}.`;
}

const DotsIcon: Component = () => (
    <svg class="nge-content-control__dots" viewBox="0 0 6 10" aria-hidden="true">
        <For each={[1, 5, 9]}>
            {(y) => (
                <>
                    <circle cx="1" cy={y} r="0.9" />
                    <circle cx="5" cy={y} r="0.9" />
                </>
            )}
        </For>
    </svg>
);

const ChevronIcon: Component = () => (
    <svg viewBox="0 0 10 6" aria-hidden="true">
        <path d="M1 1l4 4 4-4" fill="none" stroke="currentColor" stroke-width="1.5" />
    </svg>
);

export const ContentControls: Component<ContentControlsProps> = (props) => {
    const state = createEditorState();
    const cmd = createEditorCommands();
    const menu = createMenu();
    const [calendar, setCalendar] = createSignal(false);
    let opener: HTMLButtonElement | undefined;

    const control = state.contentControl;

    /* The content's lines on this page, in page-local CSS px. */
    const boxes = createMemo<Box[]>(() => {
        const c = control();
        if (!c) return [];
        const geo = state.pageGeometry();
        const top = geo.tops[props.pageIdx] ?? (props.pageIdx === 0 ? 0 : undefined);
        if (top === undefined) return [];
        const height = geo.heights[props.pageIdx] ?? Number.POSITIVE_INFINITY;
        const ratio = deviceRatioFor(state.zoom(), window.devicePixelRatio || 1);
        return c.rects.flatMap((r, index) =>
            r.y + r.h <= top || r.y >= top + height
                ? []
                : [{ index, x: r.x / ratio, y: (r.y - top) / ratio, w: r.w / ratio, h: r.h / ratio }],
        );
    });
    const first = createMemo(() => boxes().find((b) => b.index === 0));
    const last = createMemo(() =>
        boxes().find((b) => b.index === (control()?.rects.length ?? 0) - 1),
    );
    /* One frame around whole paragraphs, one per line inside a line. */
    const frames = createMemo<Box[]>(() => {
        const all = boxes();
        const c = control();
        if (!c || c.appearance === 'HIDDEN' || all.length === 0) return [];
        if (!c.block) return all;
        const x = Math.min(...all.map((b) => b.x));
        const y = Math.min(...all.map((b) => b.y));
        return [
            {
                index: 0,
                x,
                y,
                w: Math.max(...all.map((b) => b.x + b.w)) - x,
                h: Math.max(...all.map((b) => b.y + b.h)) - y,
            },
        ];
    });

    const rtl = (): boolean => control()?.rtl ?? false;
    const color = (): string | undefined => {
        const c = control()?.color;
        return c ? `rgb(${c.r}, ${c.g}, ${c.b})` : undefined;
    };
    /** Anchored at the start edge of `b`, growing inwards. */
    const fromStart = (b: Box): JSX.CSSProperties =>
        rtl()
            ? { left: `${b.x + b.w}px`, translate: '-100% 0' }
            : { left: `${b.x}px` };

    const list = createMemo(() => {
        const k = control()?.kind;
        return k && isList(k) ? k : undefined;
    });
    const date = createMemo(() => {
        const k = control()?.kind;
        return k?.type === 'DATE' ? k : undefined;
    });
    const opens = (): boolean => list() !== undefined || date() !== undefined;
    const openerName = (): string => {
        const c = control();
        if (!c || c.title === '') return t(date() ? 'Choose a date' : 'Choose an item');
        return t(date() ? 'Choose a date: {title}' : 'Choose an item: {title}', {
            title: c.title,
        });
    };

    /** Why nothing can be chosen: a locked content, a protected document. */
    const gate = protectionGate(state, 'setControlValue');
    const refusal = (): string | undefined =>
        control()?.content_locked
            ? t('The content of this control is locked')
            : gate.refusal()?.title;

    const openPopup = (): void => {
        if (refusal() !== undefined) return;
        if (date()) setCalendar(true);
        else menu.openMenu();
    };

    /* The popups belong to the control they were opened for. */
    const identity = createMemo(() => {
        const c = control();
        return c ? `${c.kind.type} ${JSON.stringify(c.range.start)}` : '';
    });
    createEffect(
        on(
            identity,
            () => {
                menu.close({ restoreFocus: false });
                setCalendar(false);
            },
            { defer: true },
        ),
    );

    const choose = (index: number): void => {
        const c = control();
        menu.close({ restoreFocus: false });
        focusEditorInput();
        if (c) void cmd.setControlValue(c.range.start, { type: 'ITEM', index });
    };
    const chooseDate = (d: Ymd): void => {
        const c = control();
        setCalendar(false);
        focusEditorInput();
        if (c) void cmd.setControlValue(c.range.start, { type: 'DATE', ...d });
    };

    /* Alt+Down in the document opens what the button opens (the page that
       shows the button answers). */
    onMount(() => {
        const onKeyDown = (e: KeyboardEvent): void => {
            if (e.key !== 'ArrowDown' || !e.altKey || e.shiftKey || e.ctrlKey || e.metaKey) return;
            const t = e.target;
            if (!(t instanceof HTMLTextAreaElement) || !opens() || !last() || !opener) return;
            e.preventDefault();
            e.stopPropagation();
            openPopup();
        };
        document.addEventListener('keydown', onKeyDown, true);
        onCleanup(() => document.removeEventListener('keydown', onKeyDown, true));
    });

    return (
        <div class="nge-content-controls" data-page-index={props.pageIdx}>
            <For each={frames()}>
                {(b) => (
                    <div
                        class="nge-content-control__frame"
                        aria-hidden="true"
                        style={{
                            left: `${b.x}px`,
                            top: `${b.y}px`,
                            width: `${b.w}px`,
                            height: `${b.h}px`,
                            '--nge-content-control-color': color(),
                        }}
                    />
                )}
            </For>
            <Show when={frames().length > 0 && first()}>
                {(b) => (
                    <div
                        class="nge-content-control__tab"
                        aria-hidden="true"
                        dir={rtl() ? 'rtl' : 'ltr'}
                        style={{
                            ...fromStart(b()),
                            top: `${b().y}px`,
                            '--nge-content-control-color': color(),
                        }}
                        onPointerDown={(e) => {
                            e.preventDefault();
                            const c = control();
                            if (c) void cmd.setSelection(c.range, c.range.end);
                        }}
                    >
                        <DotsIcon />
                        <Show when={control()?.title}>
                            {(title) => (
                                <span class="nge-content-control__title" dir="auto">
                                    {title()}
                                </span>
                            )}
                        </Show>
                    </div>
                )}
            </Show>
            <Show when={opens() && last()}>
                {(b) => (
                    <div
                        class="nge-content-control__end"
                        dir={rtl() ? 'rtl' : 'ltr'}
                        style={{
                            left: `${rtl() ? b().x : b().x + b().w}px`,
                            top: `${b().y}px`,
                            height: `${b().h}px`,
                            '--nge-content-control-color': color(),
                        }}
                    >
                        <Show
                            when={list()}
                            fallback={
                                <button
                                    ref={(el) => (opener = el)}
                                    type="button"
                                    class="nge-content-control__open"
                                    aria-haspopup="dialog"
                                    aria-expanded={calendar()}
                                    aria-label={openerName()}
                                    title={refusal() ?? openerName()}
                                    disabled={refusal() !== undefined}
                                    onClick={() => setCalendar((v) => !v)}
                                >
                                    <ChevronIcon />
                                </button>
                            }
                        >
                            <button
                                {...menu.trigger}
                                ref={(el) => {
                                    opener = el;
                                    menu.trigger.ref(el);
                                }}
                                type="button"
                                class="nge-content-control__open"
                                aria-label={openerName()}
                                title={refusal() ?? openerName()}
                                disabled={refusal() !== undefined}
                            >
                                <ChevronIcon />
                            </button>
                        </Show>
                    </div>
                )}
            </Show>
            <Show when={menu.open() && last()}>
                {(b) => (
                    <ul
                        {...menu.list}
                        class="nge-content-control__list"
                        dir={rtl() ? 'rtl' : 'ltr'}
                        style={{
                            ...fromStart(b()),
                            top: `${b().y + b().h}px`,
                            'min-width': `${Math.max(b().w, 120)}px`,
                        }}
                    >
                        <For each={list()?.items ?? []}>
                            {(item, i) => (
                                <li role="none">
                                    <button
                                        type="button"
                                        role="menuitemradio"
                                        aria-checked={list()?.selected === i()}
                                        class="nge-content-control__item"
                                        dir="auto"
                                        onClick={() => choose(i())}
                                    >
                                        {item.text || item.value}
                                    </button>
                                </li>
                            )}
                        </For>
                        <Show when={list()?.items.length === 0}>
                            <li role="none" class="nge-content-control__none" dir="auto">
                                {t('The list has no items.')}
                            </li>
                        </Show>
                    </ul>
                )}
            </Show>
            <Show when={calendar() && date() && last()}>
                {(b) => (
                    <DatePopup
                        label={openerName()}
                        day={date()?.day}
                        look={{
                            calendar: !date()?.hijri
                                ? 'gregorian'
                                : date()?.umm_al_qura
                                  ? 'umm-al-qura'
                                  : 'hijri',
                            language: date()?.language ?? '',
                        }}
                        rtl={rtl()}
                        style={{ ...fromStart(b()), top: `${b().y + b().h}px` }}
                        opener={() => opener}
                        onChoose={chooseDate}
                        onClose={() => setCalendar(false)}
                    />
                )}
            </Show>
            <span class="nge-content-controls__status" role="status">
                {first() ? controlAnnouncement(control()!) : ''}
            </span>
        </div>
    );
};
