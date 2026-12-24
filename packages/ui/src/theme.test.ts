import { describe, expect, it } from 'vitest';
import { readTheme, themeInForce } from './theme';

describe('theme (issue #863)', () => {
    it('is light until the user chooses, whatever the storage holds', () => {
        expect(readTheme(null)).toBe('light');
        expect(readTheme('')).toBe('light');
        expect(readTheme('sepia')).toBe('light');
        expect(readTheme('dark')).toBe('dark');
        expect(readTheme('system')).toBe('system');
    });

    it('follows the system only when asked to', () => {
        expect(themeInForce('system', true)).toBe('dark');
        expect(themeInForce('system', false)).toBe('light');
        expect(themeInForce('light', true)).toBe('light');
        expect(themeInForce('dark', false)).toBe('dark');
    });
});
