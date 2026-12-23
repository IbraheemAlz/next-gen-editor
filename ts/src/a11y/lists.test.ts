import { describe, expect, it } from 'vitest';
import { planLists, type NodeShape } from './lists';

/* Issue #758 — the list structure of the accessibility mirror. A plan is
 * printed as one line per node: `L0` = in list 0 (`L1<2` = list 1, nested in
 * node 2), `in 3` = a region inside item 3, `-` = directly in the container,
 * `(2/3)` = an explicit position and size. */

const item = (numId: number, level: number, marker: string): NodeShape => ({
    kind: 'item',
    list: { numId, level, marker },
});
const text: NodeShape = { kind: 'other' };
const region: NodeShape = { kind: 'region' };
const heading = (numId: number, level: number, marker: string): NodeShape => ({
    kind: 'other',
    list: { numId, level, marker },
});

function show(shapes: NodeShape[]): string[] {
    const plan = planLists(shapes);
    return plan.places.map((p) => {
        const count = p.size ? ` (${p.pos}/${p.size})` : '';
        if (p.list >= 0) {
            const host = plan.lists[p.list]!.host;
            return `L${p.list}${host >= 0 ? `<${host}` : ''}${count}`;
        }
        return p.host >= 0 ? `in ${p.host}` : '-';
    });
}

describe('planLists', () => {
    it('neighbouring items of one numId are one list, counted by the browser', () => {
        expect(show([text, item(1, 1, '1.'), item(1, 1, '2.'), text])).toEqual(['-', 'L0', 'L0', '-']);
    });

    it('a deeper level nests in the item before it and returns to the same list', () => {
        expect(
            show([
                item(1, 1, '1.'),
                item(1, 2, 'a)'),
                item(1, 3, 'i.'),
                item(1, 2, 'b)'),
                item(1, 1, '2.'),
                item(1, 2, 'a)'),
            ]),
        ).toEqual(['L0', 'L1<0', 'L2<1', 'L1<0', 'L0', 'L3<4']);
    });

    it('a restart and a change of kind at one level are other lists', () => {
        expect(show([item(1, 1, '1.'), item(1, 1, '2.'), item(2, 1, '1.'), item(3, 1, '•')])).toEqual([
            'L0',
            'L0',
            'L1',
            'L2',
        ]);
    });

    it('bullets under a numbered item nest although their numId differs', () => {
        expect(show([item(1, 1, '1.'), item(3, 2, '•'), item(3, 2, '•'), item(1, 1, '2.')])).toEqual([
            'L0',
            'L1<0',
            'L1<0',
            'L0',
        ]);
    });

    it('a list that starts at a deep level needs no parent', () => {
        expect(show([item(1, 3, 'i.'), item(1, 1, '1.'), item(1, 3, 'i.')])).toEqual(['L0', 'L1', 'L2<1']);
    });

    it('a numbered list continues its count over a paragraph', () => {
        expect(show([item(1, 1, '1.'), item(1, 1, '2.'), text, item(1, 1, '3.')])).toEqual([
            'L0 (1/3)',
            'L0 (2/3)',
            '-',
            'L1 (3/3)',
        ]);
    });

    it('only the interrupted level is counted by hand', () => {
        /* 1. / a) / text / b) / 2. — the a) b) count is one set, and so is
           1. 2.; the a) under 2. is a set of its own. */
        expect(
            show([item(1, 1, '1.'), item(1, 2, 'a)'), text, item(1, 2, 'b)'), item(1, 1, '2.'), item(1, 2, 'a)')]),
        ).toEqual(['L0 (1/2)', 'L1<0 (1/2)', '-', 'L2 (2/2)', 'L3 (2/2)', 'L4<4']);
    });

    it('bullets apart on the page are not joined by their shared numId', () => {
        expect(show([item(3, 1, '•'), item(3, 1, '•'), text, item(3, 1, '•')])).toEqual(['L0', 'L0', '-', 'L1']);
    });

    it('a numbered heading restarts the count of the levels below it', () => {
        /* 1 Heading / 1.1 / text / 1.2 / 2 Heading / 2.1 */
        expect(
            show([
                heading(4, 1, '1'),
                item(4, 2, '1.1'),
                text,
                item(4, 2, '1.2'),
                heading(4, 1, '2'),
                item(4, 2, '2.1'),
            ]),
        ).toEqual(['-', 'L0 (1/2)', '-', 'L1 (2/2)', '-', 'L2']);
    });

    it('a text box and a footnote of an item go inside it and cut nothing', () => {
        expect(show([item(1, 1, '1.'), region, region, item(1, 2, 'a)'), region, item(1, 1, '2.')])).toEqual([
            'L0',
            'in 0',
            'in 0',
            'L1<0',
            'in 3',
            'L0',
        ]);
        expect(show([text, region, item(1, 1, '1.')])).toEqual(['-', '-', 'L0']);
    });
});
