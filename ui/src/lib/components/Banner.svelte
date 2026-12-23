<script lang="ts">
import { busyTitle, holderCards, type Snapshot, type ViewState } from "../model";
let { view, snapshot }: { view: ViewState; snapshot: Snapshot } = $props();
const labels = {
    available: ["✓", "Available", "The PC is ready to reserve."],
    busy: ["■", "In use", "Another task holds the lock."],
    waiting: ["◷", "Waiting for the lock", "Your request is in the queue."],
    held: ["◆", "Locked for you", "Your reservation is active."],
};
let title = $derived(view === "busy" ? busyTitle(snapshot) : labels[view][1]);
let detail = $derived(
    view === "busy" && holderCards(snapshot).length > 1
        ? "Other tasks hold the lock."
        : labels[view][2],
);
</script>
<section class="banner {view}" aria-label="Status: {title}"><span class="symbol" aria-hidden="true">{labels[view][0]}</span><div><h1>{title}</h1><p>{detail}</p></div></section>
