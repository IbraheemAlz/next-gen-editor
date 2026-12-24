/* Whether an error thrown out of a call into the engine means that the engine
 * is dead (issue #98).
 *
 * A trap ends the wasm code where it stood: nothing unwinds, a borrowed engine
 * stays borrowed, and every later call fails or works on half an edit. Only a
 * new engine helps. The worker used to look for "unreachable" (a Rust panic) in
 * the text alone, so an engine that had read past its memory or run out of
 * stack stayed in place and answered every key with an error. */

/** How Chrome and Safari, then Firefox, call an exhausted stack. */
const NO_STACK = /call stack size exceeded|too much recursion/i;
/** The next call finds the engine still borrowed by the one that trapped
 *  (wasm-bindgen's own words). */
const STILL_BORROWED = /recursive use of an object/i;

/** `e` came out of a task of the worker's queue, which runs one at a time: an
 *  engine it finds borrowed was left so. */
export function engineDied(e: unknown): boolean {
    if (e instanceof WebAssembly.RuntimeError) return true;
    const text = e instanceof Error ? `${e.name}: ${e.message}` : String(e);
    return /RuntimeError|unreachable/.test(text) || NO_STACK.test(text) || STILL_BORROWED.test(text);
}
