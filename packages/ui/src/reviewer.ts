/**
 * reviewer — whose name comments, answers and recorded changes carry (issue
 * #1169). It is asked for in New Comment and in the settings, and this browser
 * keeps it (`browserStore`), the same in every tab of it. "You", as the engine
 * has it, until somebody says who they are.
 */
import { createSignal, type Accessor } from 'solid-js';
import { keep, kept } from './browserStore';

const KEY = 'nge.reviewer';
const NOBODY = 'You';

const [name, setName] = createSignal(kept('local', KEY) ?? NOBODY);

/** The name as its box shows it: also one that is being typed. */
export const reviewerName: Accessor<string> = name;

/** What is signed with. */
export const signature = (): string => name().trim() || NOBODY;

export function nameReviewer(next: string): void {
    setName(next);
    keep('local', KEY, next.trim() === '' ? undefined : next);
}

/* Said in another tab. */
globalThis.window?.addEventListener('storage', (e) => {
    if (e.key === KEY) setName(e.newValue ?? NOBODY);
});
