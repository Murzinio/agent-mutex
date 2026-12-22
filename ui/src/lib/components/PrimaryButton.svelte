<script lang="ts">
import { allowActivation, type ViewState } from "../model";
let { view, pending, action }: { view: ViewState; pending: boolean; action: () => void } = $props();
const labels = {
    available: "Lock for me",
    busy: "Lock when free",
    waiting: "Cancel request",
    held: "Release lock",
};
let lastPointer = -Infinity;
function activate(event: MouseEvent)
{
    const now = performance.now();
    if (!allowActivation(lastPointer, now, event.detail)) return;
    if (event.detail !== 0) lastPointer = now;
    action();
}
</script>
<button class="primary" disabled={pending} onclick={activate}>{labels[view]}</button>
