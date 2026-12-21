# AgentMutex UI design

## Principles
- Glanceable status first; one primary action reflects the actual reservation state.
- Preserve the navy, white and sky-blue padlock brand; state hue is paired with a label and distinct symbol.
- Design for a 400 CSS px window and a secondary touch display. Grow with content up to the work area, then scroll the queue.
- V1 is one PC reservation and a FIFO queue. Resource selection is a separate, explicitly future concept.

## Tokens and type
`tokens.css` is authoritative. Light and dark follow Windows by default; `data-theme="dark"`, `"light"` or `"high-contrast"` selects an explicit theme. High contrast also respects Windows forced-colors. System font: Segoe UI with system-ui fallback. Body 15/21 px, metadata 14 px, headings 22 px semibold, small labels 13 px. Use 4/8/12/16/20/24 px spacing, 14 px cards and 10 px controls; keep 44 px minimum targets. Token colors are foreground/background pairs, not interchangeable decorative swatches.

## Components and current behavior
- **Banner:** prominent icon, state label and short explanation; announce meaningful state changes via a polite live region, not each timer tick. Available means a status snapshot, not an acquisition guarantee.
- **Holder card:** owner, local start time, elapsed duration and wrapper PID. Show `Owner unavailable` during partial publication; show `Waiting for handoff` when appropriate. For available, explain that no holder is present. Never infer ownership from a stale label.
- **Queue cards:** FIFO position, supplied owner and elapsed waiting time. `No pending requests` for zero; cap list height and permit touch/keyboard scrolling for long queues. Only show Cancel on entries the UI can prove it owns; the user's own row and the primary Cancel request invoke the same operation. Other agents' tickets cannot be canceled here.
- **Primary button:** one state-specific operation, full width, at least 52 px high. Wait for backend confirmation before showing ownership; prevent duplicate requests while commands are pending. Release is explicit.
- **Toggle:** a native checkbox with the entire 44 px row as its label; persist per user, apply immediately, and report persistence errors without implying the active setting failed.
- **Toast:** optional on actual acquisition after waiting: “Lock granted. The PC is reserved for you.” Use a system notification if hidden and enabled; do not notify merely because status appears free. Long-hold reminders are future configurable behavior, never a forced release.
- **Tray menu:** Open AgentMutex; Exit and release. Left-click opens. Exit cancels a pending request or releases the manual hold. Tray tooltip includes state and holder where known. Popover is a compact optional surface; closing it preserves the request or hold.
- **Error:** inline alert near the top, e.g. “Could not save window position. The window still works; its position may not be remembered.” Recovery errors should describe what is known, without concealing the lock state.
- **First run:** explain cooperation and tray behavior; Continue shows status, never acquires automatically. This is a proposed onboarding addition.

## States
| State | Symbol | Primary action | Meaning |
|---|---|---|---|
| Available | check | Lock for me | No holder at the status snapshot; acquisition still requires admission. |
| In use | square | Lock when free | Another holder; requests join FIFO. |
| Waiting for the lock | clock | Cancel request | The manual request remains queued, including while hidden. |
| Locked for you | diamond | Release lock | Manual reservation is held until explicit release or exit. |

## Interaction and accessibility
- Every interactive target is at least 44×44 CSS px. No action depends on hover; dragging away and releasing cancels activation. Avoid double activation from touch and synthesized mouse events.
- Use semantic buttons, checkbox and ordered queue, meaningful accessible names, visible keyboard focus, logical tab order and a keyboard-scrollable queue. Mark decorative icons hidden from assistive technology. Keep owner names wrapping without truncating information.
- Respect text scaling, Windows contrast settings and `prefers-reduced-motion`. Forced colors must retain boundaries and focus. Don't convey status with color alone: text and symbol are required in window, popover and tray tooltip.
- Close or minimize hides the window without releasing or canceling; reopening preserves state. Remember position and recover to a visible display when disconnected. Always-on-top is independent of the lock.
- Tray SVGs use a simplified brand lock with a distinct central glyph per state; export to native multi-size icons at build time. Tooltips provide the readable state at small sizes. Verify icon legibility on actual light and dark Windows taskbars.

## Contrast audit
WCAG relative luminance, foreground on its actual background; ratios rounded to two decimals. All exceed AA 4.5:1 for normal text. Borders/focus should be checked in Windows forced colors during implementation.

| Pair | Light | Dark | High contrast |
|---|---:|---:|---:|
| Text / surface | 15.28 | 14.34 | 21.00 |
| Muted / surface | 7.53 | 9.72 | 21.00 |
| Button text / primary | 15.28 | 13.06 | 21.00 |
| Available / banner | 6.38 | 8.54 | 21.00 |
| In use / banner | 6.73 | 8.11 | 21.00 |
| Waiting / banner | 6.31 | 8.92 | 21.00 |
| Locked / banner | 7.21 | 7.83 | 21.00 |

## Future: resources (protocol v2)
The concept presents a lane for each resource, its holder, elapsed time and queue chips, then a request view identifying blocking holders and resources. Counted resources show usage versus capacity. Admission remains subject to earlier conflicting requests, not only current holders. Resource picking, filters, shared holders and a queue matrix are open future design work; none changes v1 parity.

## Review and implementation notes
Mockups are static HTML, with light/dark variants for preview generation. The actions are examples, not functional controls. Verify real secondary-display touch, high-DPI tray rendering, Windows forced colors, window-state recovery and screen-reader announcements in the implemented app. Confirm whether onboarding and the tray popover should ship in v1, and whether notifications default on or off.
