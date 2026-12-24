/**
 * Whether somebody waits for the engine.
 *
 * It does one thing after the other. Most take a few milliseconds; the margins
 * of a book of 300 pages or Replace All take seconds, in which nothing on the
 * page moves and no key shows. Whoever has waited a second is told that the
 * editor is at work.
 */
export class Waiting<Command> {
    /** What is on its way, the oldest first. */
    private readonly out: { cmd: Command; at: number }[] = [];
    private timer: ReturnType<typeof setTimeout> | undefined;
    private told = false;

    /** `tell(true)` when an answer is `after` ms late, `tell(false)` when none is any more. */
    constructor(
        private readonly tell: (working: boolean) => void,
        private readonly after = 1000,
    ) {}

    posted(cmd: Command): void {
        this.out.push({ cmd, at: performance.now() });
        if (this.out.length === 1) this.look();
    }

    answered(cmd: Command): void {
        const at = this.out.findIndex((sent) => sent.cmd === cmd);
        if (at < 0) return;
        this.out.splice(at, 1);
        if (at === 0) this.look();
    }

    /** Nothing that is on its way is answered any more: another engine runs. */
    forget(): void {
        this.out.length = 0;
        this.look();
    }

    private look(): void {
        clearTimeout(this.timer);
        const oldest = this.out[0];
        const left = oldest === undefined ? undefined : oldest.at + this.after - performance.now();
        const late = left !== undefined && left <= 0;
        if (late !== this.told) this.tell((this.told = late));
        if (left !== undefined && !late) this.timer = setTimeout(() => this.look(), Math.ceil(left));
    }
}
