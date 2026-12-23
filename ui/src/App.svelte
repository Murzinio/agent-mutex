<script lang="ts">
import { onMount } from "svelte";
import { connect, command, mockMode, currentSnapshot } from "./lib/backend";
import { busyTitle, viewState, type Snapshot } from "./lib/model";
import Banner from "./lib/components/Banner.svelte";
import HolderCard from "./lib/components/HolderCard.svelte";
import QueueCard from "./lib/components/QueueCard.svelte";
import PrimaryButton from "./lib/components/PrimaryButton.svelte";
import Toggle from "./lib/components/Toggle.svelte";
import ErrorLine from "./lib/components/ErrorLine.svelte";
import Toast from "./lib/components/Toast.svelte";
import icon from "../../assets/icon.svg";
let snapshot = $state<Snapshot>({
    status: "free",
    holder: null,
    holders: { gpu: null, focus: null },
    queue: [],
    mode: "idle",
    pid: 0,
    error: null,
    topmost: false,
    notify: true,
});
let now = $state(Date.now());
let error = $state("");
let pollError = $state("");
let pending = $state(false);
let announcement = $state("");
let previous = "";
let ready = $state(false);
let toast = $state(mockMode("toast"));
let content: HTMLElement;
let view = $derived(viewState(snapshot));
const labels = {
    available: "Available",
    busy: "In use",
    waiting: "Waiting for the lock",
    held: "Locked for you",
};
onMount(() =>
{
    const shortcut = (event: KeyboardEvent) =>
    {
        if (import.meta.env.DEV && event.ctrlKey && event.shiftKey && event.key === "F12")
            void command("fixture_exit");
    };
    window.addEventListener("keydown", shortcut);
    let dispose = () => {};
    let toastTimer: ReturnType<typeof setTimeout>;
    connect(
        (s) =>
        {
            snapshot = s;
            ready = true;
            pollError = "";
            const state = viewState(s);
            const next = state === "busy" ? busyTitle(s) : labels[state];
            if (next !== previous)
            {
                announcement = next;
                previous = next;
            }
        },
        (message) => (pollError = message),
        () =>
        {
            toast = true;
            clearTimeout(toastTimer);
            toastTimer = setTimeout(() => (toast = false), 5000);
        },
    )
        .then((fn) => (dispose = fn))
        .catch((e) => (pollError = String(e)));
    const timer = setInterval(() => (now = Date.now()), 1000);
    const observer = new ResizeObserver(() =>
    {
        void command("resize_to_content", { height: Math.ceil(content.scrollHeight) }).catch(
            (e) => (error = String(e)),
        );
    });
    observer.observe(content);
    return () =>
    {
        dispose();
        clearInterval(timer);
        clearTimeout(toastTimer);
        observer.disconnect();
        window.removeEventListener("keydown", shortcut);
    };
});
async function act()
{
    pending = true;
    error = "";
    try
    {
        await command(view === "held" ? "release" : view === "waiting" ? "cancel" : "reserve");
        const confirmed = await currentSnapshot();
        if (confirmed) snapshot = confirmed;
    }
    catch (e)
    {
        error = String(e);
    }
    finally
    {
        pending = false;
    }
}
async function toggle(topmost: boolean, notify: boolean)
{
    snapshot = { ...snapshot, topmost, notify };
    try
    {
        await command("preferences", { topmost, notify });
    }
    catch (e)
    {
        error = String(e);
    }
}
</script>
<main class="window" bind:this={content}>
 <header><img src={icon} alt=""><strong>AgentMutex</strong><span>PC RESERVATION</span></header>
 {#if ready}<Banner {view} {snapshot}/>{:else}<section class="card" role="status">Checking lock status…</section>{/if}<ErrorLine message={error || pollError || snapshot.error || ''}/><div class="sr-only" aria-live="polite">{announcement}</div><Toast visible={toast}/>
 <HolderCard {view} {snapshot} {now}/>
 <QueueCard {snapshot} {now} {pending} cancel={act}/>
 <PrimaryButton {view} pending={pending || !ready} action={act}/>
 <Toggle label="Always on top" checked={snapshot.topmost} change={(checked)=>toggle(checked,snapshot.notify)}/>
 <Toggle label="Notify when granted" checked={snapshot.notify} change={(checked)=>toggle(snapshot.topmost,checked)}/>
 <p class="hint">Close to hide in the tray. This keeps your lock.</p>
</main>






