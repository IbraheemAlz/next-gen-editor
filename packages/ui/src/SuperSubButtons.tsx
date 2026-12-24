/**
 * SuperSubButtons — Superscript (X²) + Subscript (X₂) toolbar toggles.
 *
 * Dispatches via createEditorCommands().toggleFormatting(...) (issue
 * #286 — the engine computes Super/Sub ↔ Normal from its live state).
 *
 * Bridge note: `TextAttrsPatch.script` holds a `VerticalScript`
 * (Normal | Superscript | Subscript) on the wire — the field is *named*
 * `script` but it carries vertical positioning, not script (Latin/
 * Arabic/etc.). The original Sprint 1 (UI Edition) plan flagged a
 * missing bridge field; once the real types were inspected, the field
 * already exists. No bridge change required.
 *
 * State source: `TextAttrs.script` (resolved at caret) — when the
 * selection straddles a Super↔Normal boundary the engine collapses to
 * one resolved value, which is acceptable for an MVP toggle.
 */
import { type Component } from 'solid-js';
import { createEditorCommands, createEditorState, withShortcut } from '@nge/core';
import { protectionGate } from './protectionGate';
import './SuperSubButtons.css';

export const SuperSubButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();

    /* Issue #449 - formatting is refused by read-only / comments / forms. */
    const gate = protectionGate(state, 'toggleFormatting');
    const isSuper = () => state.attrsAtCaret()?.script === 'Superscript';
    const isSub = () => state.attrsAtCaret()?.script === 'Subscript';

    /* Issue #286 — the engine derives the target from its live state;
     * `isSuper` / `isSub` only mirror it for the pressed styling. */
    const toggleSuper = async () => {
        await cmd.toggleFormatting('Superscript');
    };
    const toggleSub = async () => {
        await cmd.toggleFormatting('Subscript');
    };

    return (
        <div class="nge-vscript" role="group" aria-label="Vertical script">
            <button
                class="nge-btn nge-vscript__btn"
                type="button"
                aria-label="Superscript"
                aria-pressed={isSuper()}
                data-active={isSuper()}
                disabled={gate.locked()}
                title={gate.title(withShortcut('Superscript', 'superscript'))}
                onClick={() => void toggleSuper()}
            >
                X<sup>2</sup>
            </button>
            <button
                class="nge-btn nge-vscript__btn"
                type="button"
                aria-label="Subscript"
                aria-pressed={isSub()}
                data-active={isSub()}
                disabled={gate.locked()}
                title={gate.title(withShortcut('Subscript', 'subscript'))}
                onClick={() => void toggleSub()}
            >
                X<sub>2</sub>
            </button>
        </div>
    );
};
