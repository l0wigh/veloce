// The server says why it asks in fixed English words.
import { t } from "./messages";

const REASONS = {
  "`ask` rule": "why_rule",
  "read outside the project": "why_read_outside",
  "write outside the project": "why_write_outside",
  "write into the git or Veloce configuration": "why_write_config",
  "strict profile": "why_strict",
  "shell command": "why_shell",
  "network access": "why_network",
  "long-term memory": "why_memory",
} as const;

export function why(reason: string): string {
  return Object.hasOwn(REASONS, reason) ? t(REASONS[reason as keyof typeof REASONS]) : reason;
}
