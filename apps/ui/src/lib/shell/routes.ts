// Every path and the screen behind it. A screen lives in its own folder.
import type { Component } from "svelte";
import BotEditor from "../../routes/bots/BotEditor.svelte";
import Bots from "../../routes/bots/Bots.svelte";
import Chat from "../../routes/chat/Chat.svelte";
import Conversations from "../../routes/conversations/Conversations.svelte";
import NewConversation from "../../routes/conversations/NewConversation.svelte";
import Cron from "../../routes/cron/Cron.svelte";
import Overview from "../../routes/overview/Overview.svelte";
import Rights from "../../routes/rights/Rights.svelte";
import Devices from "../../routes/pair/Devices.svelte";
import Setup from "../../routes/setup/Setup.svelte";
import Appearance from "../../routes/settings/Appearance.svelte";
import Application from "../../routes/settings/Application.svelte";
import McpServers from "../../routes/settings/McpServers.svelte";
import Providers from "../../routes/settings/Providers.svelte";
import Settings from "../../routes/settings/Settings.svelte";
import Spending from "../../routes/settings/Spending.svelte";
import Usage from "../../routes/settings/Usage.svelte";
import Voice from "../../routes/settings/Voice.svelte";
import { match, type Params } from "../router/match";

export interface Route {
  pattern: string;
  /** Receives `params`, the `:name` parts of the pattern, if it declares it. */
  component: Component<any>;
  tab: "overview" | "chats" | "bots" | "cron" | "settings";
  /** On a phone, takes the whole screen: no tab bar. */
  full?: boolean;
  /** Without the navigation, even on a wide screen. */
  bare?: boolean;
}

// The first match wins.
export const routes: Route[] = [
  { pattern: "/overview", component: Overview, tab: "overview" },
  { pattern: "/", component: Conversations, tab: "chats" },
  { pattern: "/new", component: NewConversation, tab: "chats", full: true },
  { pattern: "/c/:id", component: Chat, tab: "chats", full: true },
  { pattern: "/bots", component: Bots, tab: "bots" },
  { pattern: "/bots/new", component: BotEditor, tab: "bots", full: true },
  { pattern: "/bots/:name", component: BotEditor, tab: "bots", full: true },
  { pattern: "/rights", component: Rights, tab: "bots" },
  { pattern: "/cron", component: Cron, tab: "cron" },
  { pattern: "/settings", component: Settings, tab: "settings" },
  { pattern: "/settings/appearance", component: Appearance, tab: "settings" },
  { pattern: "/settings/providers", component: Providers, tab: "settings" },
  { pattern: "/settings/voice", component: Voice, tab: "settings" },
  { pattern: "/settings/mcp", component: McpServers, tab: "settings" },
  { pattern: "/settings/usage", component: Usage, tab: "settings" },
  { pattern: "/settings/limits", component: Spending, tab: "settings" },
  { pattern: "/settings/devices", component: Devices, tab: "settings" },
  { pattern: "/settings/application", component: Application, tab: "settings" },
  { pattern: "/setup", component: Setup, tab: "settings", full: true, bare: true },
  { pattern: "/setup/:step", component: Setup, tab: "settings", full: true, bare: true },
];

export function resolve(path: string): { route: Route; params: Params } | null {
  for (const route of routes) {
    const params = match(route.pattern, path);
    if (params) return { route, params };
  }
  return null;
}
