<script lang="ts">
 import { elapsed, type Holder, type ViewState } from '../model';
 let { view, holder, now }: { view: ViewState; holder: Holder | null; now: number } = $props();
</script>
<h2 class="section-title">Holder</h2><section class="card">
{#if view === 'available'}<div class="owner">No current holder</div><div class="meta">No test holds the GPU and window-focus lock.</div>
{:else if holder}<div class="owner">{holder.owner || 'Owner unavailable'}</div><div class="meta">{#if holder.queued}Waiting for handoff{:else if holder.startedUtc}Since {new Date(holder.startedUtc).toLocaleTimeString([], {hour:'2-digit',minute:'2-digit'})} · {elapsed(holder.startedUtc,now)} elapsed · PID {holder.pid}{/if}</div>
{:else}<div class="owner">Owner unavailable</div>{/if}</section>
