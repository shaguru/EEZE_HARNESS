import { invoke } from "@tauri-apps/api/core";
import type { ThreadItem } from "../generated/ts/v2/ThreadItem";
export type Provider = "codex" | "claude";
export type UsageWindow = {
  usedPercent: number;
  windowMins?: number | null;
  resetsAt?: number | null;
};
/** A limit that is counted apart from the main one, for example one model's own limit. */
export type OtherLimit = {
  id: string;
  name: string;
  primary?: UsageWindow | null;
  secondary?: UsageWindow | null;
  limitReached?: boolean;
};
export type Usage = {
  primary?: UsageWindow | null;
  secondary?: UsageWindow | null;
  other?: OtherLimit[] | null;
  limitReached?: boolean;
  status?: string | null;
  limitResetsAt?: number | null;
  plan?: string | null;
};
export type Account = {
  id: string;
  provider: Provider;
  label: string;
  email: string | null;
  plan: string | null;
  usage: Usage | null;
  usageAt: number | null;
};
export type Config = {
  schemaVersion: number;
  projects: string[];
  selectedProject: string | null;
  selectedThread: string | null;
  binaryPath: string | null;
  model: string | null;
  theme: string;
  fontSize: number;
  sandbox: string;
  approvalPolicy: string;
  reasoningEffort: string | null;
  reasoningSummary: string;
  serviceTier: string | null;
  layout: "bottom" | "left" | "right" | string;
  sidebarWidth: number;
  inspectorWidth: number;
  labels: Record<string, string>;
  debugLog: boolean;
  provider: Provider;
  accounts: Account[];
  activeCodexAccount: string;
  activeClaudeAccount: string;
  claudeBinaryPath: string | null;
  claudeModel: string | null;
  claudeEffort: string | null;
  claudeProjectSettings: boolean;
  composerWidth: number;
  composerHeight: number;
  showInspector: boolean;
  autoConnect: boolean;
  proxy: string;
  caCertificate: string | null;
};
export type Approval = {
  key: string;
  id: string | number;
  method: string;
  params: Record<string, any>;
  supported: boolean;
};
export type Notice = { id: string; level: string; title: string; text: string };
export type Job = {
  id: string;
  title: string;
  state: "running" | "done" | "failed" | string;
  percent: number | null;
  message: string;
  log: string[];
  result: string | null;
};
export type ToolInfo = {
  id: "python" | "rust" | "git" | "pwsh" | "node" | string;
  name: string;
  purpose: string;
  downloadMb: number;
  diskMb: number;
  /** ready = in the app folder, system = installed on this PC, partial, missing */
  state: string;
  detail: string;
};
export type Template = { id: string; name: string; description: string; needs: string };
export type BinaryInfo = { path: string; version: string; sha256: string };
export type Snapshot = {
  lifecycle: string;
  error: string | null;
  warning: string | null;
  config: Config;
  root: string;
  binary: BinaryInfo | null;
  models: any[];
  account: any;
  login: any;
  threadId: string | null;
  turnId: string | null;
  threads: any[];
  items: (ThreadItem & Record<string, any>)[];
  approvals: Approval[];
  diff: string;
  capabilities: string[];
  threadCursor: string | null;
  historyCursor: string | null;
  generation: number;
  notices: Notice[];
  claudeBinary: BinaryInfo | null;
  claudeInfo: any;
  engines: {
    codexFound?: boolean;
    claudeFound?: boolean;
    claudePath?: string | null;
    gitBash?: string | null;
    gitBashBundled?: boolean;
  } | null;
  tools: ToolInfo[] | null;
  templates: Template[] | null;
  jobs: Job[];
  projectInfo: { run: string | null; tool?: string; toolReady?: boolean } | null;
  toolsStale: boolean;
  projectsDir: string;
  /** What the app is doing before the AI starts, e.g. reading a linked page. */
  status: string | null;
  /** The next message continues the conversation from the account used before. */
  carryover: boolean;
};
export const toolUsable = (t?: ToolInfo | null) =>
  !!t && (t.state === "ready" || t.state === "system" || (t.id === "rust" && t.state === "partial" && !/too long/.test(t.detail)));
export const call = <T = void>(
  command: string,
  args?: Record<string, unknown>,
) => invoke<T>(command, args);

/** The fields save_preferences accepts, taken from a config. */
export const prefsOf = (c: Config) => ({
  theme: c.theme,
  fontSize: c.fontSize,
  model: c.model,
  sandbox: c.sandbox,
  approvalPolicy: c.approvalPolicy,
  reasoningEffort: c.reasoningEffort,
  reasoningSummary: c.reasoningSummary,
  serviceTier: c.serviceTier,
  layout: c.layout,
  sidebarWidth: c.sidebarWidth,
  inspectorWidth: c.inspectorWidth,
  debugLog: c.debugLog,
  claudeModel: c.claudeModel,
  claudeEffort: c.claudeEffort,
  claudeProjectSettings: c.claudeProjectSettings,
  composerWidth: c.composerWidth,
  composerHeight: c.composerHeight,
  showInspector: c.showInspector,
  autoConnect: c.autoConnect,
  proxy: c.proxy,
});

export const PROVIDER_NAME: Record<Provider, string> = {
  codex: "Codex",
  claude: "Claude",
};
export const ACCOUNT_KIND: Record<Provider, string> = {
  codex: "ChatGPT",
  claude: "Claude",
};

/** Plain-language permission presets. Each maps to the sandbox + approval pair both agents understand. */
export const PRESETS = [
  {
    id: "edit",
    label: "Edit files, ask for commands",
    sandbox: "workspace-write",
    approval: "on-request",
    hint: "Can change files inside this project. Still asks before running commands.",
  },
  {
    id: "ask",
    label: "Ask before changes",
    sandbox: "read-only",
    approval: "on-request",
    hint: "Reads your project and explains. Asks you before it edits a file or runs a command.",
  },
  {
    id: "auto",
    label: "Work without asking",
    sandbox: "workspace-write",
    approval: "never",
    hint: "Edits and runs commands without asking. Only for projects you trust.",
  },
  {
    id: "full",
    label: "Omni: do everything, never ask",
    sandbox: "danger-full-access",
    approval: "never",
    hint: "Never stops to ask: edits, commands, installs and network. For sandboxed or practice computers while you teach.",
  },
] as const;
/** The same presets worded for what each AI actually does. Codex 0.163 cannot ask before a file
 *  change: in read-only mode it simply refuses to write. */
const WORDING: Record<Provider, Record<string, { label: string; hint: string }>> = {
  codex: {
    edit: { label: "Edit files in this project", hint: "Codex can edit files and run commands inside the project folder. It asks before going outside it." },
    ask: { label: "Read only (no changes)", hint: "Codex can read and explain your project but cannot save any file." },
    auto: { label: "Work without asking", hint: "Codex never asks for permission. Only for projects you trust." },
    full: { label: "Omni: do everything, never ask", hint: "Never stops to ask: edits, commands, installs and network, even outside the project. For sandboxed or practice computers." },
  },
  claude: {
    edit: { label: "Edit files, ask for commands", hint: "Claude can change files in the project. It asks before running commands." },
    ask: { label: "Ask before changes", hint: "Claude asks you before every file change or command." },
    auto: { label: "Work without asking", hint: "Claude edits and runs commands without asking. Only for projects you trust." },
    full: { label: "Omni: do everything, never ask", hint: "Never stops to ask: edits, commands, installs and network, even outside the project. For sandboxed or practice computers." },
  },
};
export const presetsFor = (provider: Provider) =>
  PRESETS.map((p) => ({ ...p, ...(WORDING[provider][p.id] || {}) }));
export const presetOf = (c: Pick<Config, "sandbox" | "approvalPolicy">) =>
  PRESETS.find((p) => p.sandbox === c.sandbox && p.approval === c.approvalPolicy)
    ?.id ?? "custom";

/** Turns raw errors into a short title, a next step, and the button that helps. */
export function explain(
  raw: string,
  provider: Provider,
): { title: string; hint: string; action?: "signin" | "accounts" | "advanced" } {
  const t = raw || "";
  const name = PROVIDER_NAME[provider];
  if (/not logged in|authentication_failed|unauthori[sz]ed|\b401\b|invalid api key|please run \/login|sign in again|requiresOpenaiAuth/i.test(t))
    return {
      title: "You're not signed in",
      hint: `Sign in to your ${ACCOUNT_KIND[provider]} account to use ${name}.`,
      action: "signin",
    };
  if (/rate.?limit|usage limit|limit reached|hit your limit|\b429\b|quota|usage_limit/i.test(t))
    return {
      title: "Usage limit reached",
      hint: "Wait until your limit resets (see the usage meter), or continue this conversation on another of your own accounts.",
      action: "accounts",
    };
  if (/certificate|self.signed|UNABLE_TO_VERIFY|CERT_|unknown issuer|tls/i.test(t))
    return {
      title: "The school network is checking secure connections",
      hint: "Ask IT for the school's security certificate (.pem) and add it in Settings → Advanced → Network.",
      action: "advanced",
    };
  if (/ENOTFOUND|ECONNREFUSED|ECONNRESET|ETIMEDOUT|network|timed out|proxy|dns|could not connect|unable to connect|fetch failed/i.test(t))
    return {
      title: `Can't reach ${name}`,
      hint: "Check the internet connection. If your school uses a proxy, set it in Settings → Advanced → Network.",
      action: "advanced",
    };
  if (/requires a shell tool|git.?bash|PowerShell tool is disabled/i.test(t))
    return {
      title: "No command shell available",
      hint: "Claude can still read and edit files. To run commands, ask your teacher for the copy that includes PortableGit.",
    };
  if (/os error 1260|os error 4551|blocked by group policy|Application Control|AppLocker|os error 5\b|Access is denied/i.test(t))
    return {
      title: "Windows blocked a program",
      hint: "School security rules stopped the AI program from starting. Ask IT to allow this app folder.",
    };
  if (/os error 112|not enough space|disk full|ENOSPC/i.test(t))
    return { title: "The disk is full", hint: "Free some space, then try again." };
  if (/not included in this copy|claude\.exe is missing|codex\.exe is missing/i.test(t))
    return { title: `${name} is not set up`, hint: t, action: "advanced" };
  return { title: "Something needs attention", hint: "" };
}

/**
 * Usage as it stands now. Accounts that are not in use only have their last known numbers, so a
 * window whose reset time has passed counts as empty and a limit that has reset is no longer reached.
 */
export function liveUsage(u: Usage | null | undefined, now = Date.now()): Usage | null {
  if (!u) return null;
  const over = (w?: UsageWindow | null) => !!w?.resetsAt && w.resetsAt * 1000 <= now;
  const fresh = (w?: UsageWindow | null) => (w && over(w) ? { ...w, usedPercent: 0, resetsAt: null } : w);
  let limitReached = !!u.limitReached;
  if (limitReached) {
    if (u.limitResetsAt) limitReached = u.limitResetsAt * 1000 > now;
    else {
      const all = [u.primary, u.secondary].filter((w): w is UsageWindow => !!w);
      const full = all.filter((w) => w.usedPercent >= 100);
      const blocking = full.length ? full : all;
      if (blocking.length && blocking.every(over)) limitReached = false;
    }
  }
  return { ...u, primary: fresh(u.primary), secondary: fresh(u.secondary), limitReached };
}

/** What the app sends for the student when it carries a conversation on by itself. */
export const CONTINUE_TEXT = "Please continue where we left off.";

/**
 * True when the account's allowance is spent. A brief "slow down" from the server (a plain 429)
 * only counts when the account's own usage also says the limit is reached.
 */
export function usageLimitHit(error: string, usage?: Usage | null, now = Date.now()) {
  if (!error) return false;
  if (/usage limit|usage_limit|usageLimit|hit your limit|limit reached|quota/i.test(error)) return true;
  return /rate.?limit|\b429\b/i.test(error) && !!liveUsage(usage, now)?.limitReached;
}

/** How much the signed-in accounts of one AI have used between them (an average of their bars). */
export function combinedUsage(accounts: Account[]) {
  const known = accounts
    .filter((a) => a.email)
    .map((a) => liveUsage(a.usage))
    .filter((u): u is Usage => !!u && (!!u.primary || !!u.secondary));
  if (known.length < 2) return null;
  const average = (pick: (u: Usage) => UsageWindow | null | undefined) => {
    const values = known.map(pick).filter((w): w is UsageWindow => !!w).map((w) => Math.max(0, Math.min(100, w.usedPercent)));
    return values.length ? Math.round(values.reduce((a, b) => a + b, 0) / values.length) : null;
  };
  return {
    count: known.length,
    available: known.filter((u) => !u.limitReached).length,
    primary: average((u) => u.primary),
    secondary: average((u) => u.secondary),
  };
}

/** Text the app adds after what the student typed (see links.rs). The chat folds it away. */
const ADDED = ["[Web page details added by RustPortableHarness]", "[Earlier conversation, carried over by RustPortableHarness]"];
export function splitAdded(text: string): { typed: string; added: string } {
  const at = ADDED.map((m) => text.indexOf(m)).filter((i) => i >= 0).sort((a, b) => a - b)[0];
  return at === undefined ? { typed: text, added: "" } : { typed: text.slice(0, at).trimEnd(), added: text.slice(at) };
}
/** A rough size of added text in tokens (about four characters each), rounded for display. */
export const roughTokens = (text: string) => {
  const n = Math.ceil(text.length / 4);
  return n < 1000 ? `${Math.max(50, Math.round(n / 50) * 50)}` : `${(n / 1000).toFixed(1)}k`;
};

export const percentLevel = (p: number) =>
  p >= 90 ? "high" : p >= 70 ? "mid" : "low";

export function windowLabel(w?: UsageWindow | null, fallback = "") {
  const m = w?.windowMins;
  if (!m) return fallback;
  if (m <= 360) return `${Math.round(m / 60)}-hour`;
  if (m >= 10000) return "Weekly";
  if (m >= 1440) return `${Math.round(m / 1440)}-day`;
  return `${Math.round(m / 60)}-hour`;
}

export function resetText(resetsAt?: number | null) {
  if (!resetsAt) return "";
  const d = new Date(resetsAt * 1000);
  const now = Date.now();
  const diff = d.getTime() - now;
  if (diff <= 0) return "resets soon";
  if (diff < 60 * 60 * 1000) return `resets in ${Math.max(1, Math.round(diff / 60000))} min`;
  if (diff < 24 * 60 * 60 * 1000)
    return `resets ${d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}`;
  return `resets ${d.toLocaleDateString([], { weekday: "short", hour: "numeric", minute: "2-digit" })}`;
}

export function ago(secs?: number | null) {
  if (!secs) return "never";
  const diff = Math.max(0, Date.now() / 1000 - secs);
  if (diff < 90) return "just now";
  if (diff < 3600) return `${Math.round(diff / 60)} min ago`;
  if (diff < 86400) return `${Math.round(diff / 3600)} h ago`;
  return `${Math.round(diff / 86400)} days ago`;
}
