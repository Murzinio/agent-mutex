<script lang="ts">
import type { ViewState } from "../model";
let { view }: { view: ViewState } = $props();
const labels = {
    available: ["✓", "Available", "The PC is ready to reserve."],
    busy: ["■", "In use", "Another task holds the lock."],
    waiting: ["◷", "Waiting for the lock", "Your request is in the queue."],
    held: ["◆", "Locked for you", "Your reservation is active."],
};
</script>
<section class="banner {view}" aria-label="Status: {labels[view][1]}"><span class="symbol" aria-hidden="true">{labels[view][0]}</span><div><h1>{labels[view][1]}</h1><p>{labels[view][2]}</p></div></section>
