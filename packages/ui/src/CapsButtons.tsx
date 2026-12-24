/**
 * CapsButtons — the All Caps and Small Caps switches.
 *
 * Turning one on clears the other in the same engine patch, so the two are
 * never pressed together (caps would win over small caps per OOXML
 * §17.3.2.7). Word's Font dialog lets both flags coexist; so does ours.
 */
import { type Component } from 'solid-js';
import { FormatToggle } from './FormatToggle';
import { t } from './language';

export const CapsButtons: Component = () => (
    <>
        <FormatToggle
            attr="Caps"
            label={t('All caps')}
            icon="caps"
            shortcut="caps"
            on={(a) => a.caps}
            mixed={(m) => m.caps === true}
        />
        <FormatToggle
            attr="SmallCaps"
            label={t('Small caps')}
            icon="small-caps"
            shortcut="small-caps"
            on={(a) => a.small_caps}
            mixed={(m) => m.small_caps === true}
        />
    </>
);
