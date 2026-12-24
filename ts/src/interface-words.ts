/**
 * interface-words — issue #454: the words a source file puts on the screen,
 * read out of its syntax tree. `interface-words.test.ts` compares them with
 * the Arabic table; the app does not import this module.
 *
 * What stands in JSX is shown where it stands, and what a function returns or
 * hands on is shown by somebody who cannot know that it is still English: both
 * have to come through `t` on the spot. In a table (`{ label: 'Center' }`) words
 * are translated where the row is drawn (`t(row.label)`): there all this module
 * can say is that they read like words.
 */
import ts from 'typescript';

export interface Word {
    readonly line: number;
    /** Of words drawn straight from a table of constants, the table's name. */
    readonly text: string;
    /** `translated`: an argument of `t`, `tn` or `tParts`. `bare`: drawn or
     *  handed on as it is. `label`: a value in a table that reads like words. */
    readonly how: 'translated' | 'bare' | 'label';
    /** `tn`: what is said of ONE thing; it may do without an entry. */
    readonly one?: true;
    /** Translated once, when the module or the component starts: a switch of
     *  the language does not reach it. */
    readonly frozen?: true;
}

/** Attributes a person reads or hears, of elements and of our components. What
 *  `when` holds a `<Show>` hands on to what it draws. */
const READ = new Set([
    'alt',
    'aria-description',
    'aria-label',
    'aria-roledescription',
    'aria-valuetext',
    'description',
    'heading',
    'hint',
    'label',
    'legend',
    'placeholder',
    'title',
    'when',
    'word',
]);

/** Properties of label tables: here a single word is one too. */
const LABELLED =
    /^(?:title|label|word|words|name|text|shown|hint|heading|legend|item|option|description|detail|message|tip|note|more|less|normal|above|below)$/i;

const isRead = (attribute: string): boolean => READ.has(attribute) || attribute.endsWith('Label');

/** Components of the shelf that translate the words they are given. */
const TRANSLATE_WHAT_THEY_GET = new Set([
    'RibbonTab',
    'RibbonGroup',
    'ShowCommentsButton',
    'SlotSection',
]);

/** Calls whose strings nobody reads. */
const UNREAD_CALLS =
    /(?:^|\.)(?:console\.\w+|querySelector(?:All)?|matches|closest|addEventListener|removeEventListener|setAttribute|getAttribute|removeAttribute|hasAttribute|toggleAttribute|createElement(?:NS)?|matchMedia|getItem|setItem|removeItem|keep|kept|startsWith|endsWith|includes|indexOf|split|test|match|matchAll|replace|replaceAll|localeCompare|getPropertyValue|setProperty|removeProperty|protectionGate|protectionRefusal|installDevHook|onUiRequest|requestUi|getContext|post|postMessage|withdrawn|super|has|get|set|delete)$/;

const LETTERS = /\p{L}{2,}/u;
const WORDS = /(?:\p{L}{2,}|\{\w+\})[,.;:!?…]? \(?(?:\p{L}{2,}|\{\w+\})/u;
const CAPITAL_WORD = /^\p{Lu}\p{Ll}+/u;
/** `nge-btn nge-btn--sm`, `1px solid var(--x)`, `[role="dialog"] button`:
 *  code with spaces in it. */
const CODE =
    /(?:^|\s)(?:nge-|\.[a-z]|#[\w-]+\b)|--[\w-]+|^[a-z-]+(?: [a-z-]+)*:|\bvar\(|\bcalc\(|=>|^\w+\(|\[[\w-]+\W?=|^\(prefers-|^[a-z]+-\S+ [a-z]+-|^(?:[\da-f]{6} ?)+$/;
/** Names of keys and of kinds of files are the same in every language. */
const NAMES = /(?:(?:Ctrl|Shift|Alt|Esc)\b\+?)+(?:F?\d+|Enter|[A-Z])?\b|\bF\d+\b|(?<!\w)\.[a-z]+\b/g;
const readsAsWords = (text: string): boolean => LETTERS.test(text.replace(NAMES, ''));

/** A string, however it is written; `${…}` is a space in it. */
function textOf(node: ts.Expression): string | undefined {
    if (ts.isStringLiteralLike(node)) return node.text;
    if (ts.isTemplateExpression(node)) {
        return node.head.text + node.templateSpans.map((s) => ` ${s.literal.text}`).join('');
    }
    if (
        ts.isBinaryExpression(node) &&
        node.operatorToken.kind === ts.SyntaxKind.PlusToken
    ) {
        const [left, right] = [textOf(node.left), textOf(node.right)];
        return left === undefined || right === undefined ? undefined : left + right;
    }
    return undefined;
}

const composed = (node: ts.Node): boolean =>
    ts.isTemplateExpression(node) || ts.forEachChild(node, composed) === true;

/** The strings an expression can come to: both arms of a choice. */
function outcomes(node: ts.Expression): ts.Expression[] {
    if (ts.isParenthesizedExpression(node)) return outcomes(node.expression);
    if (ts.isAsExpression(node) || ts.isNonNullExpression(node)) return outcomes(node.expression);
    if (ts.isConditionalExpression(node)) {
        return [...outcomes(node.whenTrue), ...outcomes(node.whenFalse)];
    }
    if (ts.isBinaryExpression(node)) {
        switch (node.operatorToken.kind) {
            case ts.SyntaxKind.QuestionQuestionToken:
            case ts.SyntaxKind.BarBarToken:
                return [...outcomes(node.left), ...outcomes(node.right)];
            case ts.SyntaxKind.AmpersandAmpersandToken:
                return outcomes(node.right);
        }
    }
    return [node];
}

/** Whether nobody reads this string: a type, an import, a comparison, the
 *  argument of a call that takes names. */
function unread(node: ts.Node): boolean {
    let child = node;
    for (let up = node.parent; up; child = up, up = up.parent) {
        if (
            ts.isTypeNode(up) ||
            ts.isImportDeclaration(up) ||
            ts.isExportDeclaration(up) ||
            ts.isElementAccessExpression(up) ||
            ts.isCaseClause(up) ||
            ts.isThrowStatement(up) ||
            ts.isTaggedTemplateExpression(up)
        ) {
            return true;
        }
        if (ts.isBinaryExpression(up)) {
            const op = up.operatorToken.kind;
            if (
                op === ts.SyntaxKind.EqualsEqualsEqualsToken ||
                op === ts.SyntaxKind.ExclamationEqualsEqualsToken ||
                op === ts.SyntaxKind.InKeyword
            ) {
                return true;
            }
        }
        if (ts.isPropertyAssignment(up)) return up.name === child;
        if (ts.isJsxAttribute(up)) {
            const name = up.name.getText();
            return name === 'rel' || (!isRead(name) && !WORDS.test(node.getText()));
        }
        if (ts.isNewExpression(up)) return /(?:Error|RegExp|Event|Observer)$/.test(up.expression.getText());
        if (ts.isCallExpression(up)) return UNREAD_CALLS.test(up.expression.getText());
        if (ts.isStatement(up) || ts.isArrowFunction(up)) return false;
    }
    return false;
}

const isFunction = (node: ts.Node): node is ts.ArrowFunction | ts.FunctionExpression =>
    ts.isFunctionLike(node) && 'body' in node && node.body !== undefined;

const isJsx = (node: ts.Node): boolean =>
    ts.isJsxElement(node) || ts.isJsxSelfClosingElement(node) || ts.isJsxFragment(node);

/** Whether a function makes elements: a component, a row of a `For`. It runs
 *  once; only what stands in its JSX is read again. */
function makesElements(fn: ts.ArrowFunction | ts.FunctionExpression): boolean {
    if (!ts.isBlock(fn.body)) return outcomes(fn.body).some(isJsx);
    const returns = (node: ts.Node): boolean => {
        if (ts.isReturnStatement(node)) {
            return node.expression !== undefined && outcomes(node.expression).some(isJsx);
        }
        return !isFunction(node) && ts.forEachChild(node, returns) === true;
    };
    return ts.forEachChild(fn.body, returns) === true;
}

/** Whether a call runs once and never again. */
function runsOnce(call: ts.Node): boolean {
    for (let up = call.parent; up; up = up.parent) {
        if (ts.isJsxExpression(up) || ts.isJsxSpreadAttribute(up)) return false;
        if (isFunction(up)) return makesElements(up);
    }
    return true;
}

/** Whether a value leaves the function it stands in under no name: returned,
 *  or passed to a call or a component. `{min}` in it says that the receiver
 *  fills it in, which `t` does. */
function isHandedOn(node: ts.Node, text: string): boolean {
    if (/\{\w+\}/.test(text)) return false;
    for (let up = node.parent; up; up = up.parent) {
        if (ts.isPropertyAssignment(up) || ts.isArrayLiteralExpression(up)) return false;
        if (ts.isJsxAttribute(up) || isFunction(up)) return true;
    }
    return false;
}

/** `{span('Row', from, to)}`: whether the word goes into a call whose answer
 *  is drawn. */
function isDrawnByACall(node: ts.Node): boolean {
    for (let up = node.parent; up; up = up.parent) {
        if (isFunction(up)) return false;
        if (ts.isJsxExpression(up)) {
            return !ts.isJsxAttribute(up.parent) || isRead(up.parent.name.getText());
        }
    }
    return false;
}

const CONSTANT = /^[A-Z][A-Z\d_]+$/;

const binds = (name: ts.BindingName, wanted: string): boolean =>
    ts.isIdentifier(name)
        ? name.text === wanted
        : name.elements.some((el) => ts.isBindingElement(el) && binds(el.name, wanted));

/** The list whose rows a function draws: `<For each={LIST}>`, `LIST.map(…)`. */
function listOf(fn: ts.ArrowFunction | ts.FunctionExpression): ts.Node | undefined {
    const up = fn.parent;
    if (ts.isCallExpression(up)) {
        return ts.isPropertyAccessExpression(up.expression) ? up.expression.expression : undefined;
    }
    if (!ts.isJsxExpression(up) || !ts.isJsxElement(up.parent)) return undefined;
    return ts.forEachChild(up.parent.openingElement.attributes, (attribute) =>
        ts.isJsxAttribute(attribute) && attribute.name.getText() === 'each'
            ? (attribute.initializer as ts.JsxExpression).expression
            : undefined,
    );
}

/** The table of constants that `{row.label}` or `{NAMES[kind]}` is taken from:
 *  its words are English until they come through `t`. */
function tableOf(node: ts.Expression): string | undefined {
    let root = node;
    while (
        ts.isPropertyAccessExpression(root) ||
        ts.isElementAccessExpression(root) ||
        ts.isNonNullExpression(root) ||
        ts.isCallExpression(root)
    ) {
        root = root.expression;
    }
    if (!ts.isIdentifier(root)) return undefined;
    const { text } = root;
    if (CONSTANT.test(text)) {
        return ts.isElementAccessExpression(node) || isLabelled(node) ? text : undefined;
    }
    if (!isLabelled(node)) return undefined;
    for (let up: ts.Node = node.parent; up; up = up.parent) {
        if (!isFunction(up) || !up.parameters.some((p) => binds(p.name, text))) continue;
        const list = listOf(up)?.getText() ?? '';
        return CONSTANT.test(list) ? list : undefined;
    }
    return undefined;
}

const isLabelled = (node: ts.Expression): boolean =>
    LABELLED.test(ts.isPropertyAccessExpression(node) ? node.name.text : node.getText());

/** The property a value stands under, through arrays and choices. */
function propertyOf(node: ts.Node): string | undefined {
    for (let up = node.parent; up; up = up.parent) {
        if (ts.isPropertyAssignment(up)) return up.name.getText().replace(/['"]/g, '');
        if (!ts.isConditionalExpression(up) && !ts.isParenthesizedExpression(up)) return undefined;
    }
    return undefined;
}

export function wordsOf(file: string, source: string): Word[] {
    const tree = ts.createSourceFile(
        file,
        source,
        ts.ScriptTarget.Latest,
        true,
        file.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS,
    );
    const words: Word[] = [];
    const taken = new Set<ts.Node>();
    const add = (
        node: ts.Node,
        text: string,
        how: Word['how'],
        more?: Pick<Word, 'one' | 'frozen'>,
    ): void => {
        const line = tree.getLineAndCharacterOfPosition(node.getStart(tree)).line + 1;
        const shown = how === 'translated' ? text : text.replace(/\s+/g, ' ').trim();
        words.push({ line, text: shown, how, ...more });
    };

    /** `t(…)`: a key has to stand there whole, or nobody finds it. */
    const translated = (node: ts.Expression | undefined, one?: true): void => {
        for (const outcome of node ? outcomes(node) : []) {
            const text = textOf(outcome);
            if (text === undefined || text === '') continue;
            taken.add(outcome);
            add(outcome, text, composed(outcome) ? 'bare' : 'translated', {
                ...(one ? { one } : {}),
                ...(runsOnce(node!.parent) ? { frozen: true } : {}),
            });
        }
    };
    const drawn = (node: ts.Expression, how: Word['how'] = 'bare'): void => {
        for (const outcome of outcomes(node)) {
            const text = textOf(outcome) ?? (how === 'bare' ? tableOf(outcome) : undefined);
            if (text === undefined || taken.has(outcome) || !readsAsWords(text)) continue;
            taken.add(outcome);
            add(outcome, text, how);
        }
    };

    const visit = (node: ts.Node): void => {
        if (taken.has(node)) return;
        if (ts.isCallExpression(node)) {
            const name = node.expression.getText(tree);
            if (name === 't' || name === 'tParts') translated(node.arguments[0]);
            if (name === 'tn') {
                translated(node.arguments[1], true);
                translated(node.arguments[2]);
            }
        } else if (ts.isJsxText(node)) {
            if (readsAsWords(node.text)) add(node, node.text, 'bare');
        } else if (ts.isJsxAttribute(node) && isRead(node.name.getText(tree))) {
            const value = node.initializer;
            const how = TRANSLATE_WHAT_THEY_GET.has(node.parent.parent.tagName.getText(tree))
                ? 'label'
                : 'bare';
            if (value && ts.isStringLiteral(value)) drawn(value, how);
            else if (value && ts.isJsxExpression(value) && value.expression) {
                drawn(value.expression, how);
            }
        } else if (ts.isJsxExpression(node) && node.expression && !ts.isJsxAttribute(node.parent)) {
            drawn(node.expression);
        } else if (textOf(node as ts.Expression) !== undefined) {
            /* `'one line ' + 'and the next'` is one text. */
            const text = textOf(node as ts.Expression) ?? '';
            const named =
                CAPITAL_WORD.test(text) &&
                readsAsWords(text) &&
                (LABELLED.test(propertyOf(node) ?? '') || isDrawnByACall(node));
            if ((named || WORDS.test(text)) && !CODE.test(text) && !unread(node)) {
                add(node, text, isHandedOn(node, text) ? 'bare' : 'label');
            }
            return;
        }
        ts.forEachChild(node, visit);
    };
    visit(tree);
    return words;
}
