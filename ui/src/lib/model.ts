export interface Ticket
{
    id: string;
    seq: number;
    owner: string;
    pid: number;
    queuedUtc: string;
}
export interface Holder
{
    owner?: string;
    pid?: number;
    startedUtc?: string;
    queued?: boolean;
}
export interface Snapshot
{
    status: "free" | "busy";
    holder: Holder | null;
    queue: Ticket[];
    mode: "idle" | "waiting" | "held";
    pid: number;
    error: string | null;
    topmost: boolean;
    notify: boolean;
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
/** Ignore repeated pointer activation briefly across a change of action. Keyboard activation stays available. */
export function allowActivation(lastPointer: number, now: number, detail: number): boolean
{
    return detail === 0 || now - lastPointer >= 600;
}
