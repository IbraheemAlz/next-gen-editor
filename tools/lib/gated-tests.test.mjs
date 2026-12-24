import { describe, expect, it } from 'vitest';
import { gatedTests, notRun } from './gated-tests.mjs';

const LIB = `
#[cfg(any(test, feature = "fuzz-native"))]
mod shared;
/// A comment that says fn nothing().
#[cfg(all(test, feature = "fuzz-native"))]
mod door_tests;
#[cfg(all(test, not(feature = "fuzz-native")))]
mod without_tests;
#[cfg(feature = "fuzz-native")]
#[path = "odd_tests.rs"]
mod tests;

#[cfg(test)]
mod more {
    #[test]
    fn always_there() {}

    #[cfg(feature = "fuzz-native")]
    #[test]
    fn gate_first() {}

    #[test]
    #[cfg(feature = "fuzz-native")]
    // why
    fn gate_second() {}

    #[cfg(feature = "fuzz-native")]
    fn a_helper() {}

    #[test]
    fn behind_the_helper() {}

    #[cfg(feature = "fuzz-native")]
    mod inner {
        #[test]
        fn of_a_block() {}
    }

    #[test]
    fn behind_the_block() {}
}
`;
const FILES = new Map([
    ['src/lib.rs', LIB],
    ['src/shared.rs', '#[test]\nfn shared_one() {}\n'],
    ['src/without_tests.rs', '#[test]\nfn without_one() {}\n'],
    ['src/door_tests.rs', 'fn helper() {}\n#[test]\n#[should_panic]\nfn of_a_file() {}\n'],
    ['src/odd_tests.rs', '#[test]\nfn of_a_named_file() {}\n'],
]);

describe('gatedTests (issue #699)', () => {
    it('finds the tests only the feature brings, one by one and by module', () => {
        expect(gatedTests(FILES, 'fuzz-native').sort()).toEqual([
            'gate_first',
            'gate_second',
            'of_a_block',
            'of_a_file',
            'of_a_named_file',
        ]);
        expect(gatedTests(FILES, 'other')).toEqual([]);
    });

    it('says when it cannot find the file of a module', () => {
        const files = new Map([['src/lib.rs', '#[cfg(feature = "x")]\nmod gone;\n']]);
        expect(() => gatedTests(files, 'x')).toThrow('no file for mod gone');
    });
});

it('notRun names those the log does not have (issue #699)', () => {
    const log = [
        'test more::gate_first ... ok',
        'test door_tests::of_a_file - should panic ... ok',
        'test more::inner::of_a_block ... ignored, slow',
        'test more::a_gate_second ... ok',
    ].join('\n');
    expect(notRun(['gate_first', 'gate_second', 'of_a_block', 'of_a_file'], log)).toEqual(['gate_second']);
});
