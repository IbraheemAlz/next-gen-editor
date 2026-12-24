/**
 * reviewer — whose name comments, answers and recorded changes carry (issue
 * #1169). It is asked for in New Comment and in the settings, and this browser
 * keeps it (`browserStore`), the same in every tab of it. "You", as the engine
 * has it, until somebody says who they are: that goes into the document in
 * English, and is shown in the language of the interface.
 */
import { createSignal, type Accessor } from 'solid-js';
import { keep, kept } from './browserStore';
import { t } from './language';

const KEY = 'nge.reviewer';
const NOBODY = 'You';

const [name, setName] = createSignal(kept('local', KEY) ?? NOBODY);

/** The name as its box shows it: also one that is being typed. */
export const reviewerName: Accessor<string> = () => (name() === NOBODY ? t('You') : name());

/** What is signed with. */
export const signature = (): string => name().trim() || NOBODY;

export function nameReviewer(next: string): void {
    const given = next === t('You') ? NOBODY : next;
    setName(given);
    keep('local', KEY, given.trim() === '' || given === NOBODY ? undefined : given);
}

/** Whoever wrote a comment or made a change, as its card names them. */
export const authorName = (author: string): string =>
    author === NOBODY ? t('You') : author || t('Anonymous');

/* Said in another tab. */
globalThis.window?.addEventListener('storage', (e) => {
    if (e.key === KEY) setName(e.newValue ?? NOBODY);
});
