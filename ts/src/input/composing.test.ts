import { describe, expect, test } from 'vitest';
import { Composing } from './composing';

const begin = { type: 'BEGIN_COMPOSITION', at: undefined };
const show = (text: string) => ({ type: 'UPDATE_COMPOSITION', text, target_range: undefined });
const commit = { type: 'END_COMPOSITION', commit: true };
const giveUp = { type: 'END_COMPOSITION', commit: false };

describe('a composition as commands', () => {
    test('a dead key and its letter', () => {
        const c = new Composing();
        expect(c.meanwhile(false), 'the key itself').toEqual([]);
        expect(c.start()).toEqual([begin]);
        expect(c.update('´')).toEqual([show('´')]);
        expect(c.meanwhile(true)).toEqual([]);
        expect(c.update('é')).toEqual([show('é')]);
        expect(c.end('é')).toEqual([commit]);
        expect(c.meanwhile(false), 'the letter key goes up').toEqual([]);
    });

    test('a cancelled one hands over that nothing is left', () => {
        const c = new Composing();
        c.start();
        c.update('に');
        expect(c.end('')).toEqual([show(''), commit]);
    });

    test('a final text that was never shown', () => {
        const c = new Composing();
        c.start();
        c.update('nihon');
        expect(c.end('日本')).toEqual([show('日本'), commit]);
        c.start();
        expect(c.end(''), 'opened and closed').toEqual([commit]);
    });

    /* Chrome on Linux with ibus: keydown (composing), `historyUndo` (not), and
       no `compositionend`. */
    test('one that ends without a word is given up, once', () => {
        const c = new Composing();
        c.start();
        c.update('´');
        expect(c.meanwhile(true)).toEqual([]);
        expect(c.meanwhile(false)).toEqual([giveUp]);
        expect(c.meanwhile(false)).toEqual([]);
        expect(c.end('é'), 'and what comes of it after all is typed').toEqual([show('é'), commit]);
    });

    test('after a crash the end is told with its text', () => {
        const c = new Composing();
        c.start();
        c.update('é');
        c.engineLost();
        expect(c.end('é')).toEqual([show('é'), commit]);
        c.start();
        c.engineLost();
        expect(c.end('')).toEqual([show(''), commit]);
    });
});
