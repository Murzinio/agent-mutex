import { describe, it, expect } from "vitest";
import {
    busyTitle,
    elapsed,
    freeNote,
    holderCards,
    ownTicket,
    queueHeight,
    ticketTag,
    viewState,
    type Holder,
    type Snapshot,
} from "./model";
const base: Snapshot = {
    status: "free",
    holder: null,
    holders: { gpu: null, focus: null },
    admits: { gpu: true, focus: true },
    queue: [],
    mode: "idle",
    pid: 7,
    error: null,
    topmost: false,
    notify: true,
    version: "0.0.0",
};
describe("view", () =>
{
    it("maps observed and local states", () =>
    {
        expect(viewState(base)).toBe("available");
        expect(viewState({ ...base, status: "busy" })).toBe("busy");
        expect(viewState({ ...base, mode: "waiting" })).toBe("waiting");
        expect(viewState({ ...base, mode: "held" })).toBe("held");
    });
    it("formats elapsed and invalid times", () =>
    {
        expect(elapsed("2020-01-01T00:00:00Z", Date.parse("2020-01-01T00:01:05Z"))).toBe("1:05");
        expect(elapsed("bad", 0)).toBe("");
    });
    it("only exposes cancellation for our waiting ticket", () =>
    {
        const ticket = { id: "a", seq: 1, owner: "Manual / PC in use", pid: 7, queuedUtc: "" };
        expect(ownTicket({ ...base, mode: "waiting" }, ticket)).toBe(true);
        expect(ownTicket(base, ticket)).toBe(false);
        expect(ownTicket({ ...base, mode: "waiting" }, { ...ticket, pid: 8 })).toBe(false);
    });
});
describe("resources", () =>
{
    const held = (gpu: Holder | null, focus: Holder | null): Snapshot => ({
        ...base,
        status: "busy",
        holders: { gpu, focus },
        admits: { gpu: !gpu, focus: !focus },
    });
    const gpu: Holder = { owner: "train", resources: ["gpu"] };
    const focus: Holder = { owner: "clicks", resources: ["focus"] };
    const all: Holder = { owner: "bench" };
    const summary = (s: Snapshot) => ({
        tags: holderCards(s).map((c) => `${c.tag}:${c.holder.owner}`),
        title: busyTitle(s),
        note: freeNote(s),
    });
    it("shows a whole-PC holder once", () =>
    {
        expect(summary(held(all, all))).toEqual({
            tags: ["Whole PC:bench"],
            title: "In use",
            note: null,
        });
        expect(holderCards(held({}, {}))).toHaveLength(1);
    });
    it("names the held resource and the free one", () =>
    {
        expect(summary(held(gpu, null))).toEqual({
            tags: ["GPU:train"],
            title: "GPU in use",
            note: "Focus is free",
        });
        expect(summary(held(null, focus))).toEqual({
            tags: ["Focus:clicks"],
            title: "Focus in use",
            note: "GPU is free",
        });
        expect(busyTitle(held({}, null))).toBe("GPU in use");
    });
    it("says nothing is free while a queued request blocks it", () =>
    {
        expect(freeNote({ ...held(gpu, null), admits: { gpu: false, focus: false } })).toBeNull();
    });
    it("lists two partial holders GPU first", () =>
    {
        expect(summary(held(gpu, focus))).toEqual({
            tags: ["GPU:train", "Focus:clicks"],
            title: "In use",
            note: null,
        });
    });
    it("has no cards without a live holder", () =>
    {
        expect(summary(held(null, null))).toEqual({ tags: [], title: "In use", note: null });
    });
    it("tags only partial requests", () =>
    {
        const ticket = { id: "a", seq: 1, owner: "x", pid: 1, queuedUtc: "" };
        expect(ticketTag(ticket)).toBeNull();
        expect(ticketTag({ ...ticket, resources: ["gpu"] })).toBe("GPU");
        expect(ticketTag({ ...ticket, resources: ["focus"] })).toBe("Focus");
    });
});
it("shrinks the queue to keep the button in view, but not below one entry", () =>
{
    expect(queueHeight(720, 600, 100, 90)).toBe(220);
    expect(queueHeight(720, 783, 254, 90)).toBe(191);
    expect(queueHeight(400, 783, 254, 90)).toBe(90);
    expect(queueHeight(2000, 783, 254, 90)).toBe(254);
});
import { allowActivation } from "./model";
it("guards a second pointer activation after the action changes", () =>
{
    expect(allowActivation(-Infinity, 100, 1)).toBe(true);
    expect(allowActivation(100, 250, 2)).toBe(false);
    expect(allowActivation(100, 700, 1)).toBe(true);
    expect(allowActivation(100, 250, 0)).toBe(true);
});
