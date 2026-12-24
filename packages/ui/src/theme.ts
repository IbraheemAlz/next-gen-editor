/**
 * theme — issue #863: light, dark, or as the system is, for the controls
 * around the document (Word's View > Dark Mode). The page itself stays white.
 *
 * The choice is this browser's (`browserStore`), light until the user makes
 * one, as in Word. It takes effect as `data-nge-theme` on the root element;
 * `theme.css` holds both sets of colours.
 */
import { createSignal, type Accessor } from 'solid-js';
import { keep, kept } from './browserStore';

export type ThemeChoice = 'light' | 'dark' | 'system';

const KEY = 'nge.theme';
const DARK_SYSTEM = '(prefers-color-scheme: dark)';

/** The stored text, read: anything but a choice is none. */
export function readTheme(stored: string | null): ThemeChoice {
    return stored === 'dark' || stored === 'system' ? stored : 'light';
}

/** The set of colours a choice comes to. */
export function themeInForce(choice: ThemeChoice, systemIsDark: boolean): 'light' | 'dark' {
    if (choice === 'system') return systemIsDark ? 'dark' : 'light';
    return choice;
}

const [choice, setChoice] = createSignal<ThemeChoice>('light');
let watching = false;

/** The user's choice. */
export const themeChoice: Accessor<ThemeChoice> = choice;

function apply(): void {
    document.documentElement.dataset['ngeTheme'] = themeInForce(
        choice(),
        matchMedia(DARK_SYSTEM).matches,
    );
}

/** Take up the stored choice. A host calls it before it renders, so the first
 *  picture has the right colours. */
export function startTheme(): void {
    setChoice(readTheme(kept('local', KEY)));
    if (!watching) {
        watching = true;
        matchMedia(DARK_SYSTEM).addEventListener('change', apply);
    }
    apply();
}

export function chooseTheme(next: ThemeChoice): void {
    setChoice(next);
    keep('local', KEY, next);
    apply();
}
