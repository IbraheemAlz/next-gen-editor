import { expect, type Locator, type Page } from '@playwright/test';
import { ARABIC } from '../../../packages/core/src/arabic';
import { settle } from './editor';

/* The interface in Arabic (issue #454), looked at as it is opened. */

/** The Arabic of an interface text, `values` in its places. */
export const ar = (english: string, values: Record<string, string | number> = {}): string => {
    const found = ARABIC[english];
    if (typeof found !== 'string') throw new Error(`no Arabic for ${english}`);
    return found.replace(/\{(\w+)\}/g, (_, place: string) => String(values[place]));
};

/** The engine has answered, and what the shell asks when it has an answer: a
 *  box that shows what the document has comes only then. */
export async function told(page: Page): Promise<void> {
    await settle(page);
    await settle(page);
}

/** What is wrong with what is on the screen now: words in Latin letters that
 *  are no names, text that does not fit its box, controls outside the window
 *  or on top of each other. */
async function faults(page: Page): Promise<string[]> {
    return page.evaluate(() => {
        const out = new Set<string>();
        const width = document.documentElement.clientWidth;
        const NAMES = new RegExp(
            [
                '\\u2068[^\\u2069]*\\u2069',
                '\\b(?:Ctrl|Shift|Alt|Esc|Escape|Tab|Enter|Delete|F\\d+)\\b',
                '\\b(?:Word|Office|PDF|HTML|JIS|OMML|LaTeX|cm|mm|in|Toggle Dev HUD)\\b',
                '\\b(?:https?|mailto|tel):\\S*',
                'U\\+[\\dA-F]{4,}|#(?:[\\da-f]{6}|RRGGBB)\\b|\\.(?:docx?|txt|html|[ot]tf)\\b',
            ].join('|'),
            'gu',
        );
        const isEnglish = (text: string) => /\p{Script=Latin}{2,}/u.test(text.replace(NAMES, ''));
        const pen = document.createElement('canvas').getContext('2d')!;
        /* Top and bottom of the letters themselves: the dots under a word stand
           lower than its line box says. */
        const inkOf = (text: string, style: CSSStyleDeclaration, box: DOMRect) => {
            pen.font = style.font;
            const ink = pen.measureText(text);
            const line = box.top + ink.fontBoundingBoxAscent;
            return {
                top: line - ink.actualBoundingBoxAscent,
                bottom: line + ink.actualBoundingBoxDescent,
            };
        };
        const shown = (el: Element) => el.checkVisibility({ visibilityProperty: true });
        /* What the reader of the document wrote, names that are the same
           everywhere, and what only developers see. */
        const NOT_OURS =
            '.editor-page canvas, .a11y-mirror, script, style, bdi, kbd, math, option, ' +
            '[dir="auto"], [lang="en"], .nge-symbols__symbol, .nge-layout-menu__name, .nge-linkcard__title, ' +
            '.nge-tc__loc, .nge-settings__menu [role="group"]:has([data-nge-renderer-target])';
        const place = (el: Element) => {
            const own = el.closest('[class*="nge-"]');
            return `<${el.tagName.toLowerCase()} ${own?.classList[0] ?? ''}>`;
        };
        const name = (el: Element) =>
            (el.getAttribute('aria-label') ?? el.textContent ?? '').trim().slice(0, 40);

        const all = document.createTreeWalker(
            document.body,
            NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT,
        );
        for (let node = all.nextNode(); node; node = all.nextNode()) {
            const el = node instanceof Element ? node : node.parentElement!;
            if (el.closest(NOT_OURS) || !shown(el)) continue;
            if (node instanceof Element) {
                for (const a of ['title', 'aria-label', 'placeholder', 'aria-description']) {
                    const said = el.getAttribute(a) ?? '';
                    if (isEnglish(said)) out.add(`${place(el)} says "${said}"`);
                }
                continue;
            }
            const text = node.textContent!.trim();
            if (text === '') continue;
            if (isEnglish(text)) out.add(`${place(el)} shows "${text}"`);
            const range = document.createRange();
            range.selectNodeContents(node);
            const at = range.getBoundingClientRect();
            /* Read out, not looked at. */
            const box = el.getBoundingClientRect();
            if (at.width === 0 || box.width <= 1 || box.height <= 1) continue;
            const ink = inkOf(text, getComputedStyle(el), at);
            const isOneLine = at.height < 2 * Number.parseFloat(getComputedStyle(el).fontSize);
            for (let up: Element | null = el; up && up !== document.body; up = up.parentElement) {
                const style = getComputedStyle(up);
                if (style.display === 'inline' || style.display === 'contents') continue;
                const r = up.getBoundingClientRect();
                if (at.left < r.left - 1 || at.right > r.right + 1) {
                    out.add(`"${text.slice(0, 40)}" does not fit ${place(up)}`);
                    break;
                }
                /* What scrolls shows the rest of it, whatever stands around it. */
                if (style.overflowY === 'auto' || style.overflowY === 'scroll') break;
                const cuts = style.overflowY === 'hidden' || style.overflowY === 'clip';
                if (cuts && isOneLine && (ink.top < r.top - 1 || ink.bottom > r.bottom + 1)) {
                    out.add(`"${text.slice(0, 40)}" is cut off by ${place(up)}`);
                    break;
                }
                if (style.position === 'absolute' || style.position === 'fixed') break;
            }
            if (at.left < -1 || at.right > width + 1) out.add(`"${text.slice(0, 40)}" is outside`);
        }

        const controls = [...document.querySelectorAll('button, input, select, textarea')].filter(
            (el) => shown(el) && !el.matches('.editor-page *, [type="file"]'),
        );
        const boxes = controls.map((el) => el.getBoundingClientRect());
        /* A menu lies on what is under it: only what shares a box counts. */
        const layer = (el: Element) =>
            el.closest('[role="menu"], [role="dialog"], [role="alertdialog"], .nge-ribbon__body');
        /* A row that stays at the foot of its list lies on what scrolls by. */
        const stays = (el: Element): boolean => {
            const end = layer(el);
            for (let up: Element | null = el; up && up !== end; up = up.parentElement)
                if (getComputedStyle(up).position === 'sticky') return true;
            return false;
        };
        boxes.forEach((a, i) => {
            const el = controls[i]!;
            if (a.width <= 1 || a.height <= 1) return;
            if (a.left < -0.5 || a.right > width + 0.5) out.add(`"${name(el)}" is outside`);
            boxes.slice(i + 1).forEach((b, k) => {
                const other = controls[i + 1 + k]!;
                if (el.contains(other) || layer(el) !== layer(other)) return;
                const x = Math.min(a.right, b.right) - Math.max(a.left, b.left);
                const y = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
                if (x > 1 && y > 1 && stays(el) === stays(other))
                    out.add(`"${name(el)}" lies on "${name(other)}"`);
            });
        });
        if (document.documentElement.scrollWidth > width) out.add('the page scrolls sideways');
        return [...out];
    });
}

/** Opens what can be opened and keeps what is wrong with it in `found`. */
export class Walk {
    readonly found: string[] = [];
    opened = 0;
    dialogs = 0;
    constructor(private readonly page: Page) {}

    async look(where: string): Promise<void> {
        for (const fault of await faults(this.page)) {
            if (!this.found.some((f) => f.startsWith(`${fault} `))) {
                this.found.push(`${fault} [${where}]`);
            }
        }
    }

    private popups(): Locator {
        return this.page
            .locator('[role="menu"], [role="dialog"], .nge-ribbon__group[data-open]')
            .filter({ visible: true });
    }

    private async closeAll(): Promise<void> {
        for (let i = 0; i < 4 && (await this.popups().count()) > 0; i++) {
            await this.page.keyboard.press('Escape');
            await settle(this.page);
        }
        await expect(this.popups()).toHaveCount(0);
    }

    /** Every door of `scope`, those in a group's "…" box too, and every line of
     *  a menu that asks for more. Each is reached from a closed state: the box
     *  closes when a dialog opens. */
    async doors(scope: Locator, where: string): Promise<void> {
        const dots = scope.locator('.nge-ribbon__dots, .nge-ribbon__fold').filter({ visible: true });
        const boxes = await dots.count();
        for (let box = -1; box < boxes; box++) {
            const inside = async (): Promise<Locator> => {
                if (box < 0) return scope;
                const open = scope.locator('.nge-ribbon__group[data-open]');
                if ((await open.count()) === 0) await dots.nth(box).click();
                await expect(open).toBeVisible();
                return open;
            };
            const all = (await inside())
                .locator('button[aria-haspopup]:not(.nge-ribbon__dots, .nge-ribbon__fold)')
                .filter({ visible: true });
            if (box >= 0) await this.look(`${where}, box ${box + 1}`);
            const count = await all.count();
            for (let i = 0; i < count; i++) {
                await inside();
                const door = all.nth(i);
                if (!(await door.isEnabled())) continue;
                const name = (await door.getAttribute('aria-label')) ?? (await door.innerText());
                await this.door(
                    async () => {
                        await inside();
                        await door.click();
                    },
                    `${where} > ${name.trim()}`,
                );
            }
            await this.closeAll();
        }
    }

    async door(press: () => Promise<unknown>, where: string): Promise<void> {
        /* What asks the engine first opens with its answer: the page's menu
           would lie over what the walk clicks next. */
        const open = async (): Promise<void> => {
            await press();
            await told(this.page);
        };
        await open();
        this.opened++;
        const dialog = this.page.getByRole('dialog').filter({ visible: true });
        if (await dialog.count()) this.dialogs++;
        await this.look(where);
        const more = this.page
            .getByRole('menu')
            .getByRole('menuitem')
            /* Restarts the engine; a tool for developers. */
            .and(this.page.locator(':not([data-nge-renderer-target])'))
            .filter({ visible: true, hasText: /(?:…|\.\.\.)$/ });
        const names = await more.allInnerTexts();
        await this.closeAll();
        for (const [i, name] of names.entries()) {
            await open();
            if (await more.nth(i).isEnabled()) {
                await more.nth(i).click();
                await told(this.page);
                if (await dialog.count()) this.dialogs++;
                await this.look(`${where} > ${name.trim()}`);
            }
            /* A list left open lies over the next door in a small window. */
            await this.closeAll();
        }
    }
}
