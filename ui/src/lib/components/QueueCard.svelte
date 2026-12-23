<script lang="ts">
import { elapsed, ownTicket, ticketTag, type Snapshot } from "../model";
let {
    snapshot,
    now,
    pending,
    cancel,
}: { snapshot: Snapshot; now: number; pending: boolean; cancel: () => void } = $props();
</script>
<h2 class="section-title">Queue · {snapshot.queue.length}</h2>
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div class="queue" tabindex="0" role="region" aria-label="Pending requests"><ol>
{#each snapshot.queue as entry, index (entry.id)}<li class="card"><span class="number">{index+1}.</span><div class="info"><div class="heading"><div class="owner">{entry.owner}</div>{#if ticketTag(entry)}<span class="chip">{ticketTag(entry)}</span>{/if}</div><div class="meta">{elapsed(entry.queuedUtc,now)} waiting{ownTicket(snapshot,entry) ? ' · Your request' : ''}</div></div>{#if ownTicket(snapshot,entry)}<button onclick={cancel} disabled={pending} aria-label="Cancel your request">Cancel</button>{/if}</li>{:else}<li class="card"><span class="meta">No pending requests</span></li>{/each}</ol></div>
