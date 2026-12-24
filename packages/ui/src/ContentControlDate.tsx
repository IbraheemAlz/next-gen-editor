/**
 * DatePopup - issue #862: the calendar of a date control. One month in the
 * control's own calendar (Gregorian or Hijri), language and digits; the model
 * is `controlCalendar.ts`.
 *
 * Keyboard (the WAI-ARIA date grid): arrows by day and week, Home / End to
 * the ends of the week, PageUp / PageDown by month, Enter or Space chooses,
 * Escape closes. Tab goes round inside; the focus starts on the control's
 * day, or on today.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    For,
    onCleanup,
    type Component,
    type JSX,
} from 'solid-js';
import {
    addMonths,
    dayAfterKey,
    monthView,
    sameDay,
    today,
    type CalendarLook,
    type Ymd,
} from './controlCalendar';
import { createFocusTrap } from './focusTrap';
import { t } from './language';

export interface DatePopupProps {
    label: string;
    day: Ymd | undefined;
    look: CalendarLook;
    rtl: boolean;
    style: JSX.CSSProperties;
    /** The button that opened it: a press on it is not a press outside. */
    opener: () => HTMLElement | undefined;
    onChoose: (day: Ymd) => void;
    onClose: () => void;
}

export const DatePopup: Component<DatePopupProps> = (props) => {
    let root: HTMLDivElement | undefined;
    const now = today();
    /* The day the arrow keys stand on. */
    const [marked, setMarked] = createSignal<Ymd>(props.day ?? now);
    /* The same month is the same grid: a step inside it moves the focus from
       button to button and re-creates none. */
    const view = createMemo(() => monthView(marked(), props.look), undefined, {
        equals: (a, b) => a.title === b.title,
    });

    createFocusTrap({ active: () => true, container: () => root });
    const focusMarked = (): void => {
        root?.querySelector<HTMLElement>('[role="gridcell"] [tabindex="0"]')?.focus();
    };
    createEffect(focusMarked);
    createEffect(() => {
        const onPointerDown = (e: PointerEvent): void => {
            const t = e.target;
            if (!(t instanceof Node) || root?.contains(t) || props.opener()?.contains(t)) return;
            props.onClose();
        };
        document.addEventListener('pointerdown', onPointerDown, true);
        onCleanup(() => document.removeEventListener('pointerdown', onPointerDown, true));
    });

    const onKeyDown = (e: KeyboardEvent): void => {
        if (e.key === 'Escape') {
            e.preventDefault();
            e.stopPropagation();
            props.onClose();
            return;
        }
        if (!(e.target instanceof Element) || !e.target.closest('[role="grid"]')) return;
        const to = dayAfterKey(marked(), e.key, props.look, props.rtl);
        if (!to) return;
        e.preventDefault();
        e.stopPropagation();
        setMarked(to);
        focusMarked();
    };
    const month = (n: number): void => {
        setMarked((d) => addMonths(d, n, props.look));
    };

    return (
        <div
            ref={(el) => (root = el)}
            class="nge-content-date"
            role="dialog"
            aria-modal="true"
            aria-label={props.label}
            dir={props.rtl ? 'rtl' : 'ltr'}
            style={props.style}
            onKeyDown={onKeyDown}
        >
            <div class="nge-content-date__head">
                <button
                    type="button"
                    class="nge-content-date__step"
                    aria-label={t('Previous month')}
                    title={t('Previous month')}
                    onClick={() => month(-1)}
                >
                    <svg viewBox="0 0 6 10" aria-hidden="true">
                        <path d="M5 1L1 5l4 4" fill="none" stroke="currentColor" stroke-width="1.5" />
                    </svg>
                </button>
                <span class="nge-content-date__month">{view().title}</span>
                <button
                    type="button"
                    class="nge-content-date__step"
                    aria-label={t('Next month')}
                    title={t('Next month')}
                    onClick={() => month(1)}
                >
                    <svg viewBox="0 0 6 10" aria-hidden="true">
                        <path d="M1 1l4 4-4 4" fill="none" stroke="currentColor" stroke-width="1.5" />
                    </svg>
                </button>
            </div>
            <div class="nge-content-date__grid" role="grid" aria-label={view().title}>
                <div class="nge-content-date__row" role="row">
                    <For each={view().weekdays}>
                        {(w) => (
                            <span
                                class="nge-content-date__weekday"
                                role="columnheader"
                                aria-label={w.long}
                            >
                                {w.short}
                            </span>
                        )}
                    </For>
                </div>
                <For each={view().weeks}>
                    {(week) => (
                        <div class="nge-content-date__row" role="row">
                            <For each={week}>
                                {(cell) => (
                                    <span
                                        role="gridcell"
                                        aria-selected={sameDay(cell.date, props.day)}
                                    >
                                        <button
                                            type="button"
                                            class="nge-content-date__day"
                                            classList={{
                                                'nge-content-date__day--other': !cell.inMonth,
                                                'nge-content-date__day--today': sameDay(
                                                    cell.date,
                                                    now,
                                                ),
                                                'nge-content-date__day--chosen': sameDay(
                                                    cell.date,
                                                    props.day,
                                                ),
                                            }}
                                            aria-label={cell.name}
                                            aria-current={
                                                sameDay(cell.date, now) ? 'date' : undefined
                                            }
                                            tabIndex={sameDay(cell.date, marked()) ? 0 : -1}
                                            onClick={() => props.onChoose(cell.date)}
                                        >
                                            {cell.label}
                                        </button>
                                    </span>
                                )}
                            </For>
                        </div>
                    )}
                </For>
            </div>
            <button
                type="button"
                class="nge-content-date__today"
                onClick={() => props.onChoose(now)}
            >
                {t('Today')}
            </button>
        </div>
    );
};
