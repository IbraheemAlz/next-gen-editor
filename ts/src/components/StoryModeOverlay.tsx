/* Phase 3 (#39) — header/footer editing mode overlay, one per
 * `.editor-page` (the PageSelectionOverlay per-page pattern).
 *
 * While a story is active:
 *   - every page's BODY content area dims (the engine routes all input
 *     into the story, so the body is visibly inert — Word's treatment);
 *   - the ACTIVE band on the ANCHOR page gets a dashed outline + a
 *     label chip naming the story and the exit affordances.
 *
 * The whole overlay is `pointer-events: none` (see editor.css) — a
 * double-click on the dimmed body must still reach the canvas, because
 * that double-click IS the exit gesture.
 *
 * Band placement derives from the engine-reported per-page EFFECTIVE
 * body extents (`Painted.page_content_tops/bottoms`, issue #71: the
 * margins pushed inward by a band that overflows them; raw margins
 * before a paint carries them), the same numbers the pointer gate uses —
 * the zone you can double-click and the zone that lights up are one and
 * the same by construction. Issue #505 — they also enclose the entry
 * caret: the band being edited is laid out even when its part is empty,
 * and its line can be taller than the margin.
 */
import { Show } from 'solid-js';
import { bandOf, t, type Band } from '@nge/core';
import type { EngineStore } from '../state/engine-store';

export function StoryModeOverlay(props: { store: EngineStore; pageIdx: number }) {
    /* Issue #280 — the ratio the margins were painted at (zoom-aware). */
    const dpr = () => props.store.paintRatio();
    /* Issue #80 — note stories live in the body's own page flow (Word
       never dims the text around a footnote being edited); only the
       margin-band stories get the dim + chip treatment, a text box in one
       (issue #162) as the band it stands in. */
    const story = () => props.store.editingStory();
    const band = () => bandOf(story());
    const pageHeight = () => props.store.pageHeightCss(props.pageIdx);
    /* CSS-px page-local body top: the header band is above it. */
    const marginTopCss = () => {
        const t =
            props.store.contentGeometry()?.tops[props.pageIdx] ??
            props.store.marginGeometry()?.tops[props.pageIdx];
        return t !== undefined ? t / dpr() : undefined;
    };
    /* CSS-px height of the footer band (page bottom − body bottom). */
    const marginBottomCss = () => {
        const bodyBottom = props.store.contentGeometry()?.bottoms[props.pageIdx];
        if (bodyBottom !== undefined) return Math.max(0, pageHeight() - bodyBottom / dpr());
        const b = props.store.marginGeometry()?.bottoms[props.pageIdx];
        return b !== undefined ? b / dpr() : undefined;
    };
    const isAnchor = () => story()?.page === props.pageIdx;

    return (
        <Show when={band() && marginTopCss() !== undefined}>
            {/* Dimmed body content area — every page. */}
            <div
                class="story-dim"
                style={{
                    top: `${marginTopCss() ?? 0}px`,
                    height: `${Math.max(
                        0,
                        pageHeight() - (marginTopCss() ?? 0) - (marginBottomCss() ?? 0),
                    )}px`,
                }}
            />
            <Show when={isAnchor()}>
                <div
                    class="story-band"
                    classList={{ 'story-band--footer': band() === 'Footer' }}
                    style={
                        band() === 'Header'
                            ? { top: '2px', height: `${(marginTopCss() ?? 0) - 4}px` }
                            : {
                                  top: `${pageHeight() - (marginBottomCss() ?? 0) + 2}px`,
                                  height: `${(marginBottomCss() ?? 0) - 4}px`,
                              }
                    }
                >
                    <span class="story-band__chip">
                        {t('{band} — double-click the body or press Esc to finish', {
                            band: chipLabel(band(), story()),
                        })}
                    </span>
                </div>
            </Show>
        </Show>
    );
}

/* Issue #70/#74 — role-aware chip: names WHICH slot is being edited
 * ("First Page Header", "Even Page Footer") and mirrors Word's
 * "Same as Previous" tag on linked bands. */
function chipLabel(
    base: Band | undefined,
    story: { role?: string; linked?: boolean } | undefined,
): string {
    if (!base || !story) return '';
    const header = base === 'Header';
    const band = t(
        story.role === 'First'
            ? header
                ? 'First Page Header'
                : 'First Page Footer'
            : story.role === 'Even'
              ? header
                  ? 'Even Page Header'
                  : 'Even Page Footer'
              : header
                ? 'Header'
                : 'Footer',
    );
    return story.linked ? t('{band} (same as previous)', { band }) : band;
}
