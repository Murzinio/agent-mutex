import { describe, it, expect } from "vitest";
import { elapsed, ownTicket, viewState, type Snapshot } from "./model";
const base: Snapshot = {
    status: "free",
    holder: null,
    queue: [],
    mode: "idle",
    pid: 7,
    error: null,
    topmost: false,
    notify: true,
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
import { allowActivation } from "./model";
it("guards a second pointer activation after the action changes", () =>
{
    expect(allowActivation(-Infinity, 100, 1)).toBe(true);
    expect(allowActivation(100, 250, 2)).toBe(false);
    expect(allowActivation(100, 700, 1)).toBe(true);
    expect(allowActivation(100, 250, 0)).toBe(true);
});
