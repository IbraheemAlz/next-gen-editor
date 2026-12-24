/**
 * Issue #907 — the fonts of this computer (`window.queryLocalFonts`: Chrome and
 * Edge on a desktop). The browser asks the user once, after a click; from then
 * on every document finds its fonts without a question. Only names are listed;
 * a file is read when a text needs it and goes to the engine of this page alone.
 */
import { createSignal, type Accessor } from 'solid-js';
import { oneFont } from './fontCollection';
import { spelled } from './namedFaces';
import { MAX_OWN_FONT_BYTES } from './ownFonts';
import { systemFamilies } from './systemFamilies';

/** What the browser says of a font. */
interface FontData {
    readonly family: string;
    readonly fullName: string;
    readonly postscriptName: string;
    readonly style: string;
    blob(): Promise<Blob>;
}

export interface LocalFonts {
    /** Reactive: a click can bring them. The browser has them, and the user has
     *  said neither yes nor no. */
    askable: Accessor<boolean>;
    /** From a click: ask for them. */
    use: () => Promise<void>;
    /** Reactive: the families, none before the user has said yes. */
    families: Accessor<readonly string[]>;
    /** The face ids of a family: regular, bold, italic and both. */
    of: (family: string) => readonly string[];
    /** The face ids of a family for these characters. */
    forText: (chars: string) => readonly string[];
    file: (id: string) => Promise<Uint8Array>;
}

const ID = 'local:';
/** The styles a document asks for. */
const PLAIN = /^(regular|normal|book|roman|bold|italic|oblique|bold (italic|oblique)|)$/i;

/** Which faces a name stands for. "Segoe UI Light" is a family of its own to a
 *  document, and a family without a regular face has its first one. */
function byName(fonts: readonly FontData[]): Map<string, string[]> {
    const faces = new Map<string, string[]>();
    const ids = fonts.map((font, i) => [font, `${ID}${i}`] as const);
    for (const [{ family, style }, id] of ids) {
        const found = faces.get(spelled(family)) ?? [];
        if (PLAIN.test(style) && found.length < 4) faces.set(spelled(family), [...found, id]);
    }
    for (const name of ['fullName', 'family'] as const) {
        for (const [font, id] of ids) {
            if (!faces.has(spelled(font[name]))) faces.set(spelled(font[name]), [id]);
        }
    }
    return faces;
}

/** `changed`: the list is there. */
export function createLocalFonts(changed: () => void): LocalFonts {
    const host = globalThis as { queryLocalFonts?: () => Promise<FontData[]> };
    const [askable, setAskable] = createSignal(false);
    const [families, setFamilies] = createSignal<readonly string[]>([]);
    let fonts: FontData[] = [];
    let faces = new Map<string, string[]>();

    const read = async (): Promise<void> => {
        const list = (await host.queryLocalFonts?.()) ?? [];
        setAskable(false);
        /* An empty list is a "no". */
        if (list.length === 0 || fonts.length > 0) return;
        fonts = list;
        faces = byName(list);
        setFamilies([...new Set(list.map((f) => f.family))]);
        changed();
    };
    const begin = async (): Promise<void> => {
        if (!host.queryLocalFonts) return;
        const name = 'local-fonts' as PermissionName;
        const permission = await navigator.permissions.query({ name });
        const look = async (): Promise<void> => {
            setAskable(permission.state === 'prompt');
            if (permission.state !== 'granted') return;
            /* The browser answers only a page somebody sees. */
            if (document.visibilityState === 'hidden') {
                document.addEventListener('visibilitychange', () => void look(), { once: true });
            } else await read().catch(() => undefined);
        };
        /* Another tab may have asked. */
        permission.addEventListener('change', () => void look());
        await look();
    };
    /* A browser that does not say has none. */
    void begin().catch(() => undefined);

    const of = (family: string): readonly string[] => faces.get(spelled(family)) ?? [];
    return {
        askable,
        use: () =>
            read().catch(() => {
                setAskable(false);
            }),
        families,
        of,
        forText: (chars) =>
            systemFamilies(chars).flatMap(
                (names) => names.map(of).find((ids) => ids.length > 0) ?? [],
            ),
        file: async (id) => {
            const font = fonts[Number(id.slice(ID.length))];
            if (!font) throw new Error('this computer no longer has the font');
            const file = new Uint8Array(await (await font.blob()).arrayBuffer());
            const one = oneFont(file, font.postscriptName);
            if (one.length > MAX_OWN_FONT_BYTES) throw new Error('the font is too large');
            /* The engine takes the buffer: it holds this font alone. */
            return one.length === one.buffer.byteLength ? one : one.slice();
        },
    };
}
