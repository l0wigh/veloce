// The methods of docs/PROTOCOL.md, typed with the generated types of ../proto.
import type { Activity } from "../proto/Activity";
import type { BotDetails } from "../proto/BotDetails";
import type { BotSpec } from "../proto/BotSpec";
import type { Completion } from "../proto/Completion";
import type { Conversation } from "../proto/Conversation";
import type { CronJob } from "../proto/CronJob";
import type { Device } from "../proto/Device";
import type { Effort } from "../proto/Effort";
import type { Event } from "../proto/Event";
import type { FsListing } from "../proto/FsListing";
import type { Message } from "../proto/Message";
import type { Note } from "../proto/Note";
import type { Overlap } from "../proto/Overlap";
import type { Pairing } from "../proto/Pairing";
import type { Pulse } from "../proto/Pulse";
import type { Question } from "../proto/Question";
import type { Reply } from "../proto/Reply";
import type { InstallProgress } from "../proto/InstallProgress";
import type { KeyCheck } from "../proto/KeyCheck";
import type { LocalProvider } from "../proto/LocalProvider";
import type { ProviderInfo } from "../proto/ProviderInfo";
import type { ProviderStatus } from "../proto/ProviderStatus";
import type { QuotaStatus } from "../proto/QuotaStatus";
import type { ProcessInfo } from "../proto/ProcessInfo";
import type { ServerInfo } from "../proto/ServerInfo";
import type { SignIn } from "../proto/SignIn";
import type { SkillInfo } from "../proto/SkillInfo";
import type { TaskInfo } from "../proto/TaskInfo";
import type { Trace } from "../proto/Trace";
import type { Undone } from "../proto/Undone";
import type { UpdateStatus } from "../proto/UpdateStatus";
import type { VoicePackage } from "../proto/VoicePackage";
import type { VoiceSide } from "../proto/VoiceSide";
import type { VoiceStatus } from "../proto/VoiceStatus";
import type {
  McpAuthorize, McpDeclaration, McpEditable, McpOauth, McpServerInfo, McpState, McpTestResult,
} from "./mcp";

export interface UsageTotals {
  calls: number;
  input: number;
  output: number;
  cache_read: number;
  cache_write: number;
  cost_usd: number | null;
  unpriced_calls: number;
  partial: boolean;
}

export type UsageKey = "bot" | "model" | "provider" | "room" | "conv" | "caller" | "day";

export interface UsageSummary {
  /** Unix time in seconds. */
  since: number;
  groups: (UsageTotals & Partial<Record<UsageKey, string | number | null>>)[];
  total: UsageTotals;
}

export interface Opened {
  conversation: Conversation;
  summary: string | null;
  history: Message[];
  /** What consulted bots did for the calls of `history`; absent from an older server. */
  traces?: Trace[];
  /** Usage lines and lessons of the turns of `history`; absent from an older server. */
  notes?: Note[];
  /** When the calls to other bots of the replayed events began; absent from an older server. */
  running?: { call_id: string; started_ms: number }[];
  /** Every series of `ask_user` of `history`, as the server understood it; absent from an older server. */
  questions?: { call_id: string; questions: Question[] }[];
}

/** `spending.get`. A limit is `null` when there is none. */
export interface Spending {
  turn_usd: number | null;
  day_usd: number | null;
  /** A ceiling per room, in dollars; `null` when there is none. */
  rooms_usd: Record<string, number> | null;
  /** Tool steps a turn may take. */
  max_steps: number;
  today_usd: number;
  /** The server's day, `YYYY-MM-DD`, and its time zone. */
  date: string;
  timezone: string;
  /** Bots that no limit applies to. */
  uncovered: string[];
  /** The limits cannot be read: billed calls are refused. */
  error: string | null;
}

type M<P, R> = { params: P; result: R };
type None = Record<string, never>;

export interface Methods {
  "server.hello": M<None, ServerInfo>;
  "usage.summary": M<
    {
      since?: string;
      bot?: string;
      room?: string;
      conversation?: number;
      caller?: string;
      by?: UsageKey;
    },
    UsageSummary
  >;
  "spending.get": M<None, Spending>;
  "spending.set": M<
    {
      turn_usd: number | null;
      day_usd: number | null;
      max_steps: number;
      rooms_usd: Record<string, number> | null;
    },
    Spending
  >;
  "fs.list": M<{ path?: string }, FsListing>;
  "fs.complete": M<{ conversation: number; query: string }, Completion[]>;
  "skill.list": M<{ bot: string; conversation?: number }, SkillInfo[]>;
  "bot.list": M<None, string[]>;
  /** The bots left out because their file does not read, and why. */
  "bot.broken": M<None, Record<string, string>>;
  "bot.get": M<{ bot: string }, BotDetails>;
  "bot.create": M<{ spec: BotSpec; persona_text?: string }, BotDetails>;
  "bot.update": M<
    { spec: BotSpec; persona_text?: string; base?: BotSpec; base_persona_text?: string },
    BotDetails
  >;
  "bot.delete": M<{ bot: string; data: boolean }, unknown>;
  "provider.list": M<None, ProviderInfo[]>;
  "provider.models": M<{ provider: string }, string[]>;
  /** Says whether a key is good; stores nothing. */
  "provider.check_key": M<{ provider: string; key: string }, KeyCheck>;
  /** The local providers that run, with at least one model. */
  "provider.local": M<None, LocalProvider[]>;
  /** Signs in to a subscription; ends the sign-in before. Then ask `signin.get`. */
  "signin.start": M<{ provider: string }, SignIn>;
  "signin.get": M<{ id: string }, SignIn>;
  "signin.code": M<{ id: string; code: string }, SignIn>;
  "signin.cancel": M<{ id: string }, null>;
  "provider.set_key": M<{ provider: string; key: string }, null>;
  "provider.add": M<{ name: string; kind: string; base_url: string; key_env?: string }, ProviderInfo>;
  "provider.remove": M<{ provider: string }, null>;
  "conversation.list": M<None, Conversation[]>;
  "conversation.create": M<
    { bot: string; folder?: string; provider?: string; model?: string },
    Conversation
  >;
  "conversation.open": M<{ conversation: number }, Opened>;
  /** The human read it: it is no longer `unread`. Absent from an older server. */
  "conversation.read": M<{ conversation: number }, Conversation>;
  "conversation.rename": M<{ conversation: number; title: string }, Conversation>;
  "conversation.set_folder": M<{ conversation: number; folder: string | null }, Conversation>;
  "conversation.set_reasoning": M<{ conversation: number; reasoning: Effort | null }, Conversation>;
  "conversation.set_model": M<
    { conversation: number; provider?: string; model?: string },
    Conversation
  >;
  "conversation.set_plan": M<{ conversation: number; plan: boolean }, Conversation>;
  "conversation.set_copilot": M<{ conversation: number; copilot: boolean }, Conversation>;
  "plan.approve": M<{ conversation: number; version: number }, Conversation>;
  "plan.finish": M<{ conversation: number }, Conversation>;
  /**
   * The objective is also the human's first message. Refused in plan mode, during a turn, or with a goal under way.
   * `plan_version`: carries out the plan proposed in that version, approved by this same call.
   */
  "goal.start": M<
    {
      conversation: number;
      objective: string;
      max_turns?: number;
      cap_usd?: number;
      max_minutes?: number;
      plan_version?: number;
      attachments?: string[];
    },
    Conversation
  >;
  "goal.stop": M<{ conversation: number }, Conversation>;
  "goal.resume": M<{ conversation: number }, Conversation>;
  "goal.close": M<{ conversation: number }, Conversation>;
  "conversation.delete": M<{ conversation: number }, null>;
  "activity.subscribe": M<None, Activity[]>;
  /** What each open conversation is doing; `pulse` notifications follow. Absent from an older server. */
  "overview.subscribe": M<None, Pulse[]>;
  "message.send": M<
    /** `spoken`: said out loud, during a call; the bot answers for the ear. */
    { conversation: number; text: string; reasoning?: Effort; attachments?: string[]; spoken?: boolean },
    null
  >;
  /** `id`: the call of the series. Refused if it is answered, left aside, or a turn is running. */
  "question.answer": M<
    { conversation: number; id: string; replies: Reply[]; reasoning?: Effort },
    null
  >;
  "turn.cancel": M<{ conversation: number }, null>;
  "turn.undo": M<{ conversation: number }, Undone>;
  /** Stop a durable ticket of the conversation. */
  "task.list": M<{ conversation: number }, TaskInfo[]>;
  "task.stop": M<{ conversation: number; id: number }, TaskInfo>;
  /** Replay the recorded input of a durable ticket, server-side. */
  "task.restart": M<{ conversation: number; id: number }, TaskInfo>;
  "permission.answer": M<
    { conversation: number; call_id: string; allow: boolean; always?: boolean },
    boolean
  >;
  "pairing.create": M<None, Pairing>;
  "device.list": M<None, Device[]>;
  "device.rename": M<{ id: number; name: string }, Device>;
  "device.revoke": M<{ id: number }, boolean>;
  "update.status": M<None, UpdateStatus>;
  /** `quiet`: at most one real look in 10 minutes, and a failure shown stays. */
  "update.check": M<{ quiet?: boolean } | None, UpdateStatus>;
  /** `busy` not empty: refused, nothing was done. */
  "update.install": M<{ when: "now" | "idle" }, { status: UpdateStatus; busy: Activity[] }>;
  "update.cancel": M<None, UpdateStatus>;
  /** `endpoint`: this browser's subscription; `subscribed` is about it only. */
  "push.status": M<
    { endpoint?: string; lang: string },
    { available: boolean; key: string | null; subscribed: boolean }
  >;
  "push.subscribe": M<{ endpoint: string; p256dh: string; auth: string; lang: string }, null>;
  "push.unsubscribe": M<None, null>;
  "push.seen": M<{ ask: number }, null>;
  /** Where each provider stands. Never an account nor a key. */
  "providers.status": M<None, ProviderStatus[]>;
  /** Last global subscription quotas; a refresh continues in the background. */
  "quotas.get": M<None, QuotaStatus[]>;
  /** Installs `claude`: the answer comes at once, the progress by `providers.install` notifications. */
  "providers.install": M<{ provider: string }, { started: boolean }>;
  "voice.status": M<None, VoiceStatus>;
  /** A side left out does not change. */
  "voice.set": M<{ input?: VoiceSide; output?: VoiceSide }, VoiceStatus>;
  /** The answer comes at once, the progress by `voice` notifications. */
  "voice.install": M<{ package: VoicePackage }, VoiceStatus>;
  "voice.remove": M<{ package: VoicePackage }, VoiceStatus>;
  /** A call begins, under this name, told to all by `voice.call`: starts the local engines in use, so that the first sentence does not wait for them. */
  "voice.warm": M<{ call?: string }, null>;
  "process.list": M<None, ProcessInfo[]>;
  "process.output": M<{ process: number }, string>;
  "process.stop": M<{ process: number }, null>;
  "process.restart": M<{ process: number }, null>;
  "process.clear": M<{ process: number }, null>;
  "cron.list": M<{ bot?: string }, CronJob[]>;
  "cron.add": M<
    {
      bot: string;
      name: string;
      schedule: string;
      prompt: string;
      conversation?: string;
      title?: string;
      enabled?: boolean;
      catch_up?: boolean;
      on_overlap?: Overlap;
    },
    CronJob
  >;
  /** Replaces the declaration; the name, `enabled` and the history are kept. */
  "cron.update": M<
    {
      id: string;
      schedule: string;
      prompt: string;
      catch_up: boolean;
      conversation?: string;
      title?: string;
      on_overlap: Overlap;
    },
    CronJob
  >;
  "cron.remove": M<{ id: string }, null>;
  "cron.enable": M<{ id: string; enabled: boolean }, CronJob>;
  /** Runs the job now, without waiting for its schedule. */
  "cron.run": M<{ id: string }, TaskInfo>;
  "mcp.list": M<None, { servers: McpServerInfo[] }>;
  "mcp.get": M<{ name: string }, McpEditable>;
  /** No `revision`: a new server, refused if the name exists. A stale one is refused. */
  "mcp.save": M<
    { name: string; config: McpDeclaration; secrets?: Record<string, string>; revision?: string },
    McpEditable
  >;
  /** A draft (`config`) or a saved server (`name`); nothing is written. */
  "mcp.test": M<
    { name?: string; config?: McpDeclaration; secrets?: Record<string, string> },
    McpTestResult
  >;
  "mcp.delete": M<{ name: string }, { bots: string[]; revocation: string; message?: string }>;
  "mcp.enable": M<{ server: string; bot: string; on: boolean }, { bot: string; mcp: string[] }>;
  "mcp.oauth.start": M<{ name: string }, McpAuthorize>;
  "mcp.oauth.logout": M<{ name: string }, { revocation: string; message?: string }>;
  "mcp.oauth.paste": M<{ name: string; url: string }, { oauth: McpOauth }>;
}

export type MethodName = keyof Methods;

export type Notification =
  | { method: "event"; params: { conversation: number } & Event }
  | { method: "closed"; params: { conversation: number } }
  | { method: "conversations_deleted"; params: { conversations: number[] } }
  | { method: "lagged"; params: { conversation: number } }
  | { method: "activity"; params: Activity }
  | { method: "pulse"; params: Pulse }
  | { method: "conversation_updated"; params: { conversation: Conversation } }
  | { method: "update"; params: UpdateStatus }
  | { method: "processes"; params: { processes: ProcessInfo[] } }
  | { method: "device_paired"; params: { device: Device } }
  | { method: "presence_asked"; params: { conversation: number; ask: number } }
  | { method: "device_revoked"; params: { id: number } }
  | { method: "mcp.state"; params: McpState }
  | { method: "quotas"; params: { quotas: QuotaStatus[] } }
  | { method: "providers.install"; params: InstallProgress }
  /** After a change of the settings, and while an engine is installed. */
  | { method: "voice"; params: VoiceStatus }
  /** A call began, here or elsewhere: there is one at a time. */
  | { method: "voice.call"; params: { call: string } };
