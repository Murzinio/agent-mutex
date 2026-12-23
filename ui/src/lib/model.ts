export type Resource = "gpu" | "focus";
export interface Ticket
{
    id: string;
    seq: number;
    owner: string;
    pid: number;
    queuedUtc: string;
    /** Absent for a whole-PC request. */
    resources?: Resource[];
}
export interface Holder
{
    owner?: string;
    pid?: number;
    startedUtc?: string;
    queued?: boolean;
    /** Absent for a whole-PC holder. */
    resources?: Resource[];
}
export interface Snapshot
{
    status: "free" | "busy";
    holder: Holder | null;
    holders: Record<Resource, Holder | null>;
    /** Whether a request for that resource alone would be admitted now. */
    admits: Record<Resource, boolean>;
    queue: Ticket[];
    mode: "idle" | "waiting" | "held";
    pid: number;
    error: string | null;
    topmost: boolean;
    notify: boolean;
    /** The app's version; empty until the first snapshot. */
    version: string;
}
export type ViewState = "available" | "busy" | "waiting" | "held";
export function viewState(s: Snapshot): ViewState
{
    return s.mode === "held"
        ? "held"
        : s.mode === "waiting"
            ? "waiting"
            : s.status === "free"
                ? "available"
                : "busy";
}
export type Tag = "GPU" | "Focus" | "Whole PC";
export interface HolderEntry
{
    tag: Tag;
    holder: Holder;
}
/** One entry per live holder, GPU first. Empty when nobody holds anything. */
export function holderCards({ holders: { gpu, focus } }: Snapshot): HolderEntry[]
{
    // A readable label without resources is a whole-PC holder; so are two unreadable ones.
    const whole = [gpu, focus].find((h) => h?.owner !== undefined && !h.resources);
    if (whole) return [{ tag: "Whole PC", holder: whole }];
    if (gpu && focus && gpu.owner === undefined && focus.owner === undefined)
        return [{ tag: "Whole PC", holder: gpu }];
    const cards: HolderEntry[] = [];
    if (gpu) cards.push({ tag: "GPU", holder: gpu });
    if (focus) cards.push({ tag: "Focus", holder: focus });
    return cards;
}
/** Names the resource left over when only one is held, if a request for it would get it. */
export function freeNote(s: Snapshot): string | null
{
    const cards = holderCards(s);
    if (cards.length !== 1 || cards[0].tag === "Whole PC") return null;
    const other = cards[0].tag === "GPU" ? "focus" : "gpu";
    if (!s.admits[other]) return null;
    return other === "focus" ? "Focus is free" : "GPU is free";
}
/** Matches `Snapshot::busy_title` in the tray. */
export function busyTitle(s: Snapshot): string
{
    const cards = holderCards(s);
    return cards.length === 1 && cards[0].tag !== "Whole PC" ? `${cards[0].tag} in use` : "In use";
}
export function ticketTag(t: Ticket): Tag | null
{
    if (t.resources?.length !== 1) return null;
    return t.resources[0] === "gpu" ? "GPU" : "Focus";
}
export function ownTicket(s: Snapshot, t: Ticket): boolean
{
    return s.mode === "waiting" && t.pid === s.pid && t.owner === "Manual / PC in use";
}
export function elapsed(timestamp: string | undefined, now: number): string
{
    if (!timestamp) return "";
    const seconds = Math.max(0, Math.floor((now - Date.parse(timestamp)) / 1000));
    if (!Number.isFinite(seconds)) return "";
    return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}
/**
 * Queue height that keeps the content up to the primary button (`bottom`) inside the viewport,
 * between one full entry and the normal cap.
 */
export function queueHeight(
    viewport: number,
    bottom: number,
    queue: number,
    entry: number,
    cap = 254,
): number
{
    return Math.max(entry, Math.min(cap, Math.floor(viewport - (bottom - queue))));
}
/** Ignore repeated pointer activation briefly across a change of action. Keyboard activation stays available. */
export function allowActivation(lastPointer: number, now: number, detail: number): boolean
{
    return detail === 0 || now - lastPointer >= 600;
}
