<script module lang="ts">
  const paths = {
    chat: "M21 12a8 8 0 0 1-8 8H4l1.8-3.2A8 8 0 1 1 21 12z",
    bot: "M12 3v4M5 7h14a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2zM8.5 13v1.5M15.5 13v1.5",
    settings:
      "M4 7h10M18 7h2M4 17h2M10 17h10M16 4.5v5M8 14.5v5",
    plus: "M12 5v14M5 12h14",
    back: "M15 5l-7 7 7 7",
    close: "M6 6l12 12M18 6L6 18",
    check: "M5 12.5l4.5 4.5L19 7.5",
    bell: "M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15zM10 21h4",
    send: "M5 12l15-7-5 15-3-6z",
    stop: "M7 7h10v10H7z",
    "chevrons-up-down": "M7 15l5 5 5-5M7 9l5-5 5 5",
    search: "M11 4a7 7 0 1 1 0 14 7 7 0 0 1 0-14zM16 16l4 4",
    "arrow-up": "M12 19V5M6 11l6-6 6 6",
    sparkles:
      "M11 4l1.8 5.2L18 11l-5.2 1.8L11 18l-1.8-5.2L4 11l5.2-1.8zM18.5 3v4M16.5 5h4M18 17v4M16 19h4",
    folder: "M3 6a1 1 0 0 1 1-1h5l2 2h9a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z",
    chevron: "M9 5l7 7-7 7",
    clock: "M12 3a9 9 0 1 1 0 18 9 9 0 0 1 0-18zM12 7v5l3 2",
    paperclip:
      "M20 11.5l-8 8a5 5 0 0 1-7-7l8.5-8.5a3.3 3.3 0 0 1 4.7 4.7l-8.5 8.5a1.7 1.7 0 0 1-2.4-2.4l7.8-7.8",
    file: "M6 3h8l5 5v12a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM14 3v5h5",
    trash: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13",
    edit: "M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4",
    sidebar: "M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM9.5 4v16",
    expand: "M14 4h6v6M10 20H4v-6M20 4l-7 7M4 20l7-7",
    collapse: "M20 10h-6V4M4 14h6v6M14 10l7-7M3 21l7-7",
    loop: "M4 12a8 8 0 0 1 13.6-5.7L20 8.5M20 4v4.5h-4.5M20 12a8 8 0 0 1-13.6 5.7L4 15.5M4 20v-4.5h4.5",
    flag: "M6 21V4M6 5h11l-2 4 2 4H6",
    play: "M8 5.5v13l11-6.5z",
    alert: "M12 8v5M12 16.5v.01M12 3a9 9 0 1 1 0 18 9 9 0 0 1 0-18z",
    target: "M12 3a9 9 0 1 1 0 18 9 9 0 0 1 0-18zM12 7a5 5 0 1 1 0 10 5 5 0 0 1 0-10zM12 11.2a.8.8 0 1 1 0 1.6.8.8 0 0 1 0-1.6z",
    phone: "M8 3h8a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H8a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM11 18h2",
  };
  export type IconName = keyof typeof paths;
</script>

<script lang="ts">
  let { name, size = 18 }: { name: IconName; size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true">
  <path d={paths[name]} />
</svg>

<style>
  svg {
    flex-shrink: 0;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
