// The categories of the settings, from how Veloce looks to the app itself.
export const categories = [
  { href: "/settings/appearance", title: "appearance", description: "appearance_help", icon: "eye" },
  { href: "/settings/providers", title: "providers", description: "providers_help", icon: "sparkles" },
  { href: "/settings/voice", title: "voice", description: "voice_help", icon: "mic" },
  { href: "/settings/mcp", title: "mcp", description: "mcp_help", icon: "tool-external" },
  { href: "/settings/usage", title: "usage", description: "usage_help", icon: "overview" },
  { href: "/settings/limits", title: "limits", description: "limits_help", icon: "goal" },
  { href: "/settings/devices", title: "devices", description: "devices_help", icon: "phone" },
  { href: "/settings/application", title: "application", description: "application_help", icon: "upgrade" },
] as const;
