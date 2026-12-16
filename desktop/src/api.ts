// The only file that talks to Rust.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface WalletInfo {
  wallet: string;
  relays: string[];
  methods: string[];
  encryption: string[];
  network: string | null;
  get_info: Record<string, unknown> | null;
  problem: string | null;
}

export interface RequestInput {
  method: string;
  params: string;
  encryption: string;
  expired: boolean;
  stale: boolean;
  unknown_client: boolean;
  allow_mainnet: boolean;
}

export interface RequestOutput {
  request_id: string;
  request_encryption: string;
  reply_id: string | null;
  reply_encryption: string | null;
  body: { error?: unknown } | null;
  error: string | null;
  ms: number;
}

export interface CatalogSection {
  section: string;
  checks: { id: string; title: string; why: string; severity: string }[];
}

export type Status = "pass" | "warn" | "fail" | "skip";

export interface Outcome {
  id: string;
  title: string;
  why: string;
  severity: string;
  status: Status;
  detail: string;
  duration_ms: number | null;
  evidence: { method: string; request: string; reply: string | null; ms: number }[];
}

export interface Progress {
  section: string;
  outcomes: Outcome[];
}

export interface LoadInput {
  method: string;
  count: number;
}

export interface Burst {
  tally: { sent: number; answered: number; limited: number; silent: number; rejected: number };
  ms: number;
  stalled: string | null;
}

export interface Latency {
  samples: (number | null)[];
  min: number | null;
  median: number | null;
  p95: number | null;
  max: number | null;
}

export interface RunInput {
  only: string[];
  strict: boolean;
  flood: boolean;
  payments: {
    counterparty:
      | { kind: "lnd"; url: string; macaroon: string; cert: string | null }
      | { kind: "address"; address: string };
    amount_sats: number;
    max_sats: number;
    budget_sats: number | null;
    allow_mainnet: boolean;
  } | null;
}

export interface RunOutput {
  summary: { passed: number; warnings: number; failed: number; skipped: number };
  payments: string;
  ms: number;
}

export const api = {
  connect: (uri: string) => invoke<WalletInfo>("connect", { uri }),
  onConnectStep: (handle: (step: string) => void) =>
    listen<string>("connect-step", (event) => handle(event.payload)),
  setReadonly: (uri: string) => invoke<void>("set_readonly", { uri }),
  disconnect: () => invoke<void>("disconnect"),
  catalog: () => invoke<CatalogSection[]>("catalog"),
  sendRequest: (input: RequestInput) => invoke<RequestOutput>("send_request", { input }),
  runChecks: (input: RunInput) => invoke<RunOutput>("run_checks", { input }),
  burst: (input: LoadInput) => invoke<Burst>("load_burst", { input }),
  latency: (input: LoadInput) => invoke<Latency>("load_latency", { input }),
  saveReport: () => invoke<string>("save_report"),
  onProgress: (handle: (progress: Progress) => void) =>
    listen<Progress>("check-progress", (event) => handle(event.payload)),
};
