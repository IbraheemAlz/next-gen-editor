/* Issue #162 - the header or footer a story belongs to. A text box in one is a
 * story of its own (`area: 'TextBox'`, `band` says where it stands), and while
 * its text is edited the header or footer is still the part being edited: its
 * tab, its label and its pictures stay, and a press beside the box goes back
 * into it. A text box of the body, a footnote and an endnote have none. */

/** What `BridgeStoryRef` says of a story. */
export interface StoryPlace {
    area: string;
    band?: string | undefined;
}

export type Band = 'Header' | 'Footer';

export function bandOf(story: StoryPlace | undefined): Band | undefined {
    const area = story?.band ?? story?.area;
    return area === 'Header' || area === 'Footer' ? area : undefined;
}
