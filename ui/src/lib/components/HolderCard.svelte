<script lang="ts">
import {
    elapsed,
    freeNote,
    holderCards,
    type Holder,
    type Snapshot,
    type Tag,
    type ViewState,
} from "../model";
let { view, snapshot, now }: { view: ViewState; snapshot: Snapshot; now: number } = $props();
let cards = $derived(view === "available" ? [] : holderCards(snapshot));
let note = $derived(view === "available" ? null : freeNote(snapshot));
</script>
{#snippet card(holder: Holder | null, tag: Tag | null)}
 <section class="card">{#if holder}<div class="heading"><div class="owner">{holder.owner || 'Owner unavailable'}</div>{#if tag}<span class="chip">{tag}</span>{/if}</div><div class="meta">{#if holder.queued}Waiting for handoff{:else if holder.startedUtc}Since {new Date(holder.startedUtc).toLocaleTimeString([], {hour:'2-digit',minute:'2-digit'})} · {elapsed(holder.startedUtc,now)} elapsed · PID {holder.pid}{/if}</div>
 {:else}<div class="owner">Owner unavailable</div>{/if}</section>
{/snippet}
<h2 class="section-title">{cards.length > 1 ? 'Holders' : 'Holder'}</h2>
{#if view === 'available'}<section class="card"><div class="owner">No current holder</div><div class="meta">No test holds the GPU and window-focus lock.</div></section>
{:else}{#each cards as entry (entry.tag)}{@render card(entry.holder, entry.tag)}{:else}{@render card(snapshot.holder, null)}{/each}{/if}
{#if note}<p class="hint">{note}</p>{/if}
