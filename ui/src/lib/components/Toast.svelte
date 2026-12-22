<script lang="ts">
let { visible }: { visible: boolean } = $props();
</script>
{#if visible}<div class="toast" role="status">Lock granted. The PC is reserved for you.</div>{/if}
