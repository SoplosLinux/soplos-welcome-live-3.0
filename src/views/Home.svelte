<script lang="ts">
  import { onMount, getContext } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { open } from "@tauri-apps/plugin-shell";
  import { _ } from "svelte-i18n";
  import SystemCard from "../components/SystemCard.svelte";
  import { api } from "../lib/api";
  import {
    Cpu,
    MemoryStick,
    CircuitBoard,
    HardDrive,
    Globe,
    MessageCircle,
    BookOpen,
    Heart,
  } from "lucide-svelte";

  const navigate = getContext<(id: string) => void>("navigate");
  const environment = getContext<() => { edition: string; desktopEnvironment: string } | null>("environment");

  interface SystemInfo {
    cpu: string;
    memory: string;
    gpu: string;
    storage: string;
    uefi: boolean;
  }

  let info: SystemInfo | null = null;
  let edition = "unknown";

  onMount(async () => {
    try {
      info = await api.invoke<SystemInfo>("get_system_info");
    } catch (error) {
      console.error("Failed to read system info", error);
    }
    try {
      const env = await api.invoke<{ edition: string }>("get_environment_info");
      edition = env.edition;
    } catch {
      edition = environment()?.edition ?? "unknown";
    }
  });

  $: system = [
    { icon: Cpu, label: $_("home.system.cpu"), value: info?.cpu || "—" },
    { icon: MemoryStick, label: $_("home.system.memory"), value: info?.memory || "—" },
    { icon: CircuitBoard, label: $_("home.system.graphics"), value: info?.gpu || "—" },
    {
      icon: HardDrive,
      label: $_("home.system.storage"),
      value: info?.storage ? `${info.storage} · ${info.uefi ? "UEFI" : "BIOS"}` : "—",
    },
  ];

  $: links = [
    { label: $_("home.links.web"), icon: Globe, url: "https://soplos.org" },
    { label: $_("home.links.forums"), icon: MessageCircle, url: "https://soplos.org/forums/" },
    { label: $_("home.links.wiki"), icon: BookOpen, url: "https://soplos.org/wiki" },
    { label: $_("home.links.donate"), icon: Heart, url: "https://soplos.org/community/donate/" },
  ];

  $: editionLabel = edition === "unknown" ? "" : $_(`home.editions.${edition}`);
</script>

<div class="flex min-h-full flex-col">
  <!-- The cover: a thick banner from the top edge of the window, as the cover of
       Soplos ISO Builder 3.0. The window buttons float over its top right. -->
  <div
    class="shrink-0 px-7 pt-12 pb-7 border-b border-border flex flex-col items-center text-center"
    style="background-color: #141416;
      background-image:
        linear-gradient(to right, #141416 0%, transparent 18%, transparent 82%, #141416 100%),
        linear-gradient(rgba(20, 20, 22, 0.5), rgba(20, 20, 22, 0.92)),
        url('/assets/hero/welcome-live-background.jpg');
      background-size: 100% 100%, 100% 100%, clamp(780px, 72%, 980px) auto;
      background-position: center, center, center center;
      background-repeat: no-repeat;"
    data-tauri-drag-region
  >
    <img src="/assets/icons/soplos-logo.png" alt="Soplos" class="w-14 h-14 object-contain mb-2" data-tauri-drag-region />
    <h1 class="text-[1.6rem] font-bold text-white drop-shadow-sm" data-tauri-drag-region>{$_("home.title")}</h1>
    {#if editionLabel}
      <p class="text-[0.9rem] mt-0.5 font-semibold" style="color: #ffb27a;" data-tauri-drag-region>{editionLabel}</p>
    {/if}
    <p class="text-white/85 text-[0.84rem] leading-snug max-w-[560px] mt-2 mb-4 drop-shadow-sm" data-tauri-drag-region>
      {$_("home.description")}
    </p>
    <div class="flex flex-wrap items-center justify-center gap-2.5">
      <button
        class="bg-primary hover:bg-primary-hover text-white px-5 py-2 rounded font-semibold text-[0.86rem]"
        on:click={() => navigate("install")}
      >
        {$_("home.install")}
      </button>
      <button
        class="bg-white/15 hover:bg-white/25 border border-white/35 text-white px-5 py-2 rounded font-semibold text-[0.86rem]"
        on:click={() => getCurrentWindow().close()}
      >
        {$_("home.keepTrying")}
      </button>
    </div>
  </div>

  <div class="flex flex-1 flex-col gap-3.5 p-7">
    <div class="grid grid-cols-2 gap-3.5">
      {#each system as item}
        <SystemCard icon={item.icon} label={item.label} value={item.value} />
      {/each}
    </div>

    <div class="flex flex-wrap items-center justify-center gap-2.5 mt-auto">
      {#each links as link}
        <button
          class="flex items-center gap-2 px-4 py-2 rounded border border-border text-text hover:bg-surface hover:text-text-bright text-[0.88rem] transition-colors"
          on:click={() => open(link.url)}
        >
          <svelte:component this={link.icon} size={16} />
          <span>{link.label}</span>
        </button>
      {/each}
    </div>
  </div>
</div>
