<script lang="ts">
let {
    label,
    checked,
    change,
}: { label: string; checked: boolean; change: (checked: boolean) => void } = $props();
</script>
<label class="toggle"><input type="checkbox" {checked} onchange={(e)=>change(e.currentTarget.checked)}> {label}</label>
