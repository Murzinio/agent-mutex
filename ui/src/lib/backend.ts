import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Holder, Resource, Snapshot } from "./model";
const params = new URLSearchParams(location.search);
const mock = import.meta.env.DEV && params.has("mock");
export const mockMode = (name: string) => mock && (params.get("mock") ?? "").includes(name);
function mockSnapshot(): Snapshot
{
    const state = params.get("mock") ?? "available-light";
    const busy = /busy|waiting|long|error/.test(state);
    const held = /held|toast/.test(state);
    const waiting = state.startsWith("waiting");
    const now = Date.now();
    const ticket = (id: string, owner: string, pid: number, seconds: number) => ({
        id,
        seq: Number(id),
        owner,
        pid,
        queuedUtc: new Date(now - seconds * 1000).toISOString(),
    });
    let queue =
        busy || held
            ? [
                ticket("1", "render / capture", 3, 185),
                ...(waiting ? [ticket("2", "Manual / PC in use", 5372, 72)] : []),
            ]
            : [];
    if (state.includes("long"))
        queue = Array.from({ length: 9 }, (_, i) =>
            ticket(String(i + 1), `project ${i + 1} / test`, 100 + i, 65 + i * 60),
        );
    if (state.includes("empty")) queue = [];
    const holder: Holder | null = busy
        ? {
            owner: "my-game / opaque replay",
            pid: 4820,
            startedUtc: new Date(now - 728000).toISOString(),
        }
        : held
            ? {
                owner: "Manual / PC in use",
                pid: 5372,
                startedUtc: new Date(now - 130000).toISOString(),
            }
            : null;
    const snapshot: Snapshot = {
        status: busy || held ? "busy" : "free",
        mode: held ? "held" : waiting ? "waiting" : "idle",
        pid: 5372,
        holder,
        holders: { gpu: holder, focus: holder },
        admits: { gpu: !holder && !queue.length, focus: !holder && !queue.length },
        queue,
        error: state.includes("error")
            ? "Could not save window position. The window still works; its position may not be remembered."
            : null,
        topmost: false,
        notify: true,
        version: "0.0.0-mock",
    };
    // Resource states: gpu-only, focus-only, split, mixed.
    const gpu: Holder = {
        owner: "model / training run",
        pid: 4820,
        startedUtc: new Date(now - 1924000).toISOString(),
        resources: ["gpu"],
    };
    const focus: Holder = {
        owner: "desktop-app / installer-and-first-run-ui-automation-with-a-very-long-owner-name",
        pid: 6112,
        startedUtc: new Date(now - 94000).toISOString(),
        resources: ["focus"],
    };
    const wants = (resources: Resource[]) => ({ resources });
    const partial = (g: Holder | null, f: Holder | null): Snapshot => ({
        ...snapshot,
        status: "busy",
        holder: g ?? f,
        holders: { gpu: g, focus: f },
        admits: { gpu: !g, focus: !f },
    });
    if (state.startsWith("gpu-only")) return partial(gpu, null);
    if (state.startsWith("focus-only")) return partial(null, focus);
    if (state.startsWith("split")) return partial(gpu, focus);
    if (state.startsWith("mixed"))
        return {
            ...partial(gpu, focus),
            queue: [
                { ...ticket("1", "model / evaluation", 7, 310), ...wants(["gpu"]) },
                ticket("2", "game / benchmark", 8, 140),
                { ...ticket("3", "editor / drag and drop test", 9, 35), ...wants(["focus"]) },
            ],
        };
    return snapshot;
}
if (mock)
    document.documentElement.dataset.theme = params.get("mock")?.includes("dark")
        ? "dark"
        : "light";
export async function connect(
    receive: (s: Snapshot) => void,
    report: (error: string) => void,
    grant: () => void,
): Promise<() => void>
{
    if (mock)
    {
        receive(mockSnapshot());
        return () => {};
    }
    const unlisten = await listen<Snapshot>("snapshot", (e) => receive(e.payload));
    const unlistenError = await listen<string>("snapshot-error", (e) => report(e.payload));
    const unlistenGrant = await listen("grant", grant);
    receive(await invoke<Snapshot>("snapshot"));
    return () =>
    {
        unlisten();
        unlistenError();
        unlistenGrant();
    };
}
export async function command(name: string, args?: Record<string, unknown>)
{
    if (!mock) await invoke(name, args);
}

export async function currentSnapshot(): Promise<Snapshot | null>
{
    return mock ? null : invoke<Snapshot>("snapshot");
}
