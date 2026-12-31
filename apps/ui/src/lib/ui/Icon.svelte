<script module lang="ts">
  // The only icon set: 24×24 line drawings, 1.5px whatever the size. The pixel art is
  // for the companions of the bots (lib/avatar).
  const paths = {
    chat: "M21 12a8 8 0 0 1-8 8H4l1.8-3.2A8 8 0 1 1 21 12z",
    bot: "M12 3v4M5 7h14a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2zM8.5 13v1.5M15.5 13v1.5",
    settings: "M4 7h10M18 7h2M4 17h2M10 17h10M16 4.5v5M8 14.5v5",
    plus: "M12 5v14M5 12h14",
    back: "M15 5l-7 7 7 7",
    close: "M6 6l12 12M18 6L6 18",
    mic: "M12 3a3 3 0 0 1 3 3v5a3 3 0 0 1-6 0V6a3 3 0 0 1 3-3zM5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21M9 21h6",
    "mic-off": "M9 9v2a3 3 0 0 0 5 2.2M15 10V6a3 3 0 0 0-5.9-.8M5.5 11a6.5 6.5 0 0 0 10.2 5.3M18.5 11a6.5 6.5 0 0 1-.4 2.3M12 17.5V21M9 21h6M4 4l16 16",
    "hang-up": "M3 14.500c0-6 18-6 18 0v2l-5 .5-1-3.500a9 9 0 0 0-6 0L8 17l-5-.5z",
    hand: "M8 12V6a1.5 1.5 0 0 1 3 0v5V4.5a1.5 1.5 0 0 1 3 0V11V6a1.5 1.5 0 0 1 3 0v8a7 7 0 0 1-7 7 7 7 0 0 1-6-3.5L2.500 13.500a1.5 1.5 0 0 1 2.5-1.5z",
    keyboard: "M4 6h16a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1zM7 10v.01M12 10v.01M17 10v.01M7 14h10",
    sound: "M4 9h4l5-4v14l-5-4H4zM16.500 9a4 4 0 0 1 0 6M19 6.500a8 8 0 0 1 0 11",
    check: "M5 12.5l4.5 4.5L19 7.5",
    bell: "M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15zM10 21h4",
    send: "M5 12l15-7-5 15-3-6z",
    stop: "M7 7h10v10H7z",
    "chevrons-up-down": "M7 15l5 5 5-5M7 9l5-5 5 5",
    search: "M11 4a7 7 0 1 1 0 14 7 7 0 0 1 0-14zM16 16l4 4",
    "arrow-up": "M12 19V5M6 11l6-6 6 6",
    sparkles: "M11 4l1.8 5.2L18 11l-5.2 1.8L11 18l-1.8-5.2L4 11l5.2-1.8zM18.5 3v4M16.5 5h4M18 17v4M16 19h4",
    folder: "M3 6a1 1 0 0 1 1-1h5l2 2h9a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1z",
    chevron: "M9 5l7 7-7 7",
    clock: "M12 3a9 9 0 1 1 0 18 9 9 0 0 1 0-18zM12 7v5l3 2",
    paperclip: "M20 11.5l-8 8a5 5 0 0 1-7-7l8.5-8.5a3.3 3.3 0 0 1 4.7 4.7l-8.5 8.5a1.7 1.7 0 0 1-2.4-2.4l7.8-7.8",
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
    copy: "M9 9h10a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V10a1 1 0 0 1 1-1zM5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1",
    ok: "M5 12.5l4.5 4.5L19 7.5",
    cross: "M6 6l12 12M18 6L6 18",
    goal: "M12 3a9 9 0 1 1 0 18 9 9 0 0 1 0-18zM12 7.5a4.5 4.5 0 1 1 0 9 4.5 4.5 0 0 1 0-9zM12 12v.01",
    plan: "M9 6h11M9 12h11M9 18h11M4.5 6v.01M4.5 12v.01M4.5 18v.01",
    // A steering wheel: the human drives.
    copilot: "M12 3a9 9 0 1 1 0 18 9 9 0 0 1 0-18zM12 10a2 2 0 1 1 0 4 2 2 0 0 1 0-4zM3.2 10.5l6.9 1M20.8 10.5l-6.9 1M12 14v7",
    question: "M9 9a3 3 0 1 1 4.2 2.8c-.8.4-1.2 1-1.2 1.9M12 17v.01M12 3a9 9 0 1 1 0 18 9 9 0 0 1 0-18z",
    memory: "M6 4h12v17l-6-4-6 4z",
    skill: "M4 5h6a2 2 0 0 1 2 2v13a2 2 0 0 0-2-2H4zM20 5h-6a2 2 0 0 0-2 2v13a2 2 0 0 1 2-2h6z",
    upgrade: "M12 20V9M7 13l5-5 5 5M5 4h14",
    eye: "M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12zM12 9.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5z",
    down: "M5 9l7 7 7-7",
    overview: "M3 12h4l3-8 4 16 3-8h4",
    "tool-write": "M6 3h8l5 5v12a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1zM12 11v6M9 14h6",
    "tool-shell": "M4 5h16a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zM7 9l3 3-3 3M12.5 15H17",
    "tool-web": "M12 3a9 9 0 1 1 0 18 9 9 0 0 1 0-18zM3 12h18M12 3c3 3 3.5 6 3.5 9s-.5 6-3.5 9c-3-3-3.5-6-3.5-9S9 6 12 3z",
    "tool-ask": "M4 5h16v11H11l-5 4v-4H4zM8 9h8M8 12h5",
    "tool-subagent": "M6 4v10a3 3 0 0 0 3 3h9M6 9h12M15 6l3 3-3 3M15 14l3 3-3 3",
    "tool-send": "M4 12h15M13 6l6 6-6 6",
    "tool-pass": "M4 8h15M15 4l4 4-4 4M20 16H5M9 12l-4 4 4 4",
    "tool-recall": "M4 12a8 8 0 1 0 2.5-5.8L4 8.5M4 4v4.5h4.5M12 8v4l3 2",
    "tool-external": "M9 3v5M15 3v5M6 8h12v3a6 6 0 0 1-12 0zM12 17v4",
    "tool-other": "M14.5 6.5a4 4 0 0 1 5-1.5l-2.7 2.7 1.5 1.5L21 6.5a4 4 0 0 1-5.5 5L8 19a2 2 0 0 1-3-3l7.5-7.5a4 4 0 0 1 2-2z",
    panel: "M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1zM14.5 4v16",
    code: "M8 7l-5 5 5 5M16 7l5 5-5 5",
    menu: "M4 7h16M4 12h16M4 17h16",
  };
  // The same drawing under the name of what uses it.
  const aliases = {
    clip: "paperclip",
    discussions: "chat",
    bots: "bot",
    "tool-read": "file",
    "tool-edit": "edit",
    "tool-glob": "folder",
    "tool-grep": "search",
    "tool-doc": "skill",
    "tool-job": "loop",
    "tool-memory-save": "memory",
    "tool-memory-search": "search",
    "tool-memory-forget": "trash",
    "tool-skill-write": "skill",
    "tool-skill-load": "skill",
    "tool-bot-create": "bot",
    "tool-bot-configure": "settings",
    "tool-bot-list": "bot",
    "tool-bot-retire": "trash",
  } satisfies Record<string, keyof typeof paths>;
  export type IconName = keyof typeof paths | keyof typeof aliases;
  const drawing = (name: IconName) => paths[name in aliases ? aliases[name as keyof typeof aliases] : (name as keyof typeof paths)];
</script>

<script lang="ts">
  let { name, size = 16 }: { name: IconName; size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 24 24" aria-hidden="true">
  <path d={drawing(name)} />
</svg>

<style>
  svg {
    display: block;
    flex-shrink: 0;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5px;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  path {
    vector-effect: non-scaling-stroke;
  }
</style>
