/**
 * equationGallery — the ready equations and the structures the ribbon offers
 * (issue #898). The table itself is `equations.json`; a Rust test
 * (`every_equation_of_the_ribbon_builds_up_whole`) builds every entry, so none
 * can end up as a line of signs in the document.
 *
 * A button shows its entry in MathML, which every browser draws itself.
 */
import file from './equations.json';

/** An empty place, in the linear form and in a look. */
export const PLACE = '\u2b1a';

/** A sign, or an element of MathML with its children. `mfrac.bare` is the
 *  element `mfrac` in the variant `bare`. */
export type Look = string | LookElement;
export interface LookElement extends ReadonlyArray<Look> {
    readonly 0: string;
}
/** The children of an element. */
export const childrenOf = (look: LookElement): readonly Look[] => look.slice(1);

export interface GalleryItem {
    readonly name: string;
    /** What `insertEquation` gets. */
    readonly linear: string;
    readonly look: Look;
}

export interface GalleryGroup {
    readonly id: string;
    readonly name: string;
    readonly title: string;
    readonly look: Look;
    readonly items: readonly GalleryItem[];
}

export const EQUATIONS = file.equations as unknown as readonly GalleryItem[];
export const STRUCTURES = file.structures as unknown as readonly GalleryGroup[];

/** What a variant of an element is in MathML. */
export const VARIANTS: Readonly<Record<string, readonly [attribute: string, value: string]>> = {
    accent: ['accent', 'true'],
    bare: ['linethickness', '0'],
    framed: ['class', 'nge-equation__framed'],
};

const MATHML = 'http://www.w3.org/1998/Math/MathML';

function element(look: Look): Element {
    const make = (tag: string) => document.createElementNS(MATHML, tag);
    if (typeof look === 'string') {
        const place = look === PLACE;
        const letters = place || /^\p{L}*$/u.test(look);
        const sign = make(letters ? 'mi' : /^\p{N}+$/u.test(look) ? 'mn' : 'mo');
        sign.textContent = place ? '' : look;
        if (place) sign.setAttribute('class', 'nge-equation__place');
        return sign;
    }
    const [tag = '', variant] = look[0].split('.');
    const made = make(tag);
    const attribute = variant === undefined ? undefined : VARIANTS[variant];
    if (attribute) made.setAttribute(...attribute);
    made.append(...childrenOf(look).map(element));
    return made;
}

/** `look` as a `<math>` element. Decorative: the button names itself. */
export function drawnEquation(look: Look): Element {
    const math = document.createElementNS(MATHML, 'math');
    math.setAttribute('class', 'nge-equation__look');
    math.setAttribute('displaystyle', 'true');
    math.setAttribute('aria-hidden', 'true');
    math.append(element(look));
    return math;
}
