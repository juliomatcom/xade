// Pure reconnect retry and backoff controller for the phone web app.
// Clock and attempt creation are injected so the state machine is unit-tested in Node without a DOM.

export const ATTEMPT_MS = 20_000;
export const BACKOFF_MS = [2_000, 5_000, 10_000, 30_000] as const;
/** Minimum age of an in-flight attempt before a network wake event will interrupt and restart it. */
export const WAKE_RESTART_AGE_MS = 10_000;
/** After the channel opens, how long the desktop's `hello` may take before the attempt counts as failed. */
export const HELLO_MS = 10_000;
/** Retrying stops after this long without success; the user taps Try again to go on. */
export const GIVE_UP_MS = 3 * 60_000;

export function backoffDelay(failureCount: number): number {
  const idx = Math.max(0, Math.min(failureCount - 1, BACKOFF_MS.length - 1));
  return BACKOFF_MS[idx];
}

export type ProbeOutcome = "no_reply" | "slow" | "refused";

/** Why the last attempt ended, for the on-screen diagnostic line. */
export type AttemptDetail = ProbeOutcome | "prepare_timeout" | "prepare_failed" | "no_hello" | "closed_before_hello";

export type ReconnectHint = "none" | "blocked" | "slow";

export type ReconnectStatus =
  | "retrying"
  | "waiting"
  | "paused_hidden"
  | "stopped"
  | "gave_up"
  | "refused"
  | "tap_only"
  | "connected";

export interface ReconnectSnapshot {
  status: ReconnectStatus;
  attempt: number;
  noReplyStreak: number;
  refusedStreak: number;
  hint: ReconnectHint;
  lastDetail: AttemptDetail | null;
}

export interface AttemptHandle {
  close(): void;
  inspect(): Promise<ProbeOutcome>;
}

export type StartResult = AttemptHandle | "tap_only" | "failed";

export interface Clock {
  now(): number;
  setTimeout(fn: () => void, ms: number): unknown;
  clearTimeout(id: unknown): void;
}

const defaultClock: Clock = {
  now: () => Date.now(),
  setTimeout: (fn, ms) => globalThis.setTimeout(fn, ms),
  clearTimeout: (id) => globalThis.clearTimeout(id as ReturnType<typeof setTimeout>),
};

export interface ReconnectLoopOptions {
  startAttempt(id: number): Promise<StartResult>;
  onState(snapshot: ReconnectSnapshot): void;
  clock?: Clock;
  attemptMs?: number;
  helloMs?: number;
  initialHidden?: boolean;
}

export class ReconnectLoop {
  private readonly startAttempt: (id: number) => Promise<StartResult>;
  private readonly onState: (snapshot: ReconnectSnapshot) => void;
  private readonly clock: Clock;
  private readonly attemptMs: number;
  private readonly helloMs: number;

  private status: ReconnectStatus = "stopped";
  private attempt = 0;
  private failures = 0;
  private noReplyStreak = 0;
  private refusedStreak = 0;
  private lastOutcome: ProbeOutcome | null = null;
  private lastDetail: AttemptDetail | null = null;
  private opened = false;
  private attemptStartedAt = 0;
  /** When this round of retrying began: `start`, coming back to the tab or the network waking. */
  private retryingSince = 0;
  private hidden: boolean;
  private currentId = 0;
  private activeHandle: AttemptHandle | null = null;
  private activeExtended = false;
  private attemptTimer: unknown = null;
  private backoffTimer: unknown = null;

  constructor(opts: ReconnectLoopOptions) {
    this.startAttempt = opts.startAttempt;
    this.onState = opts.onState;
    this.clock = opts.clock ?? defaultClock;
    this.attemptMs = opts.attemptMs ?? ATTEMPT_MS;
    this.helloMs = opts.helloMs ?? HELLO_MS;
    this.hidden = opts.initialHidden ?? false;
  }

  /** True while `id` is still the active attempt (guards against late callbacks from old attempts). */
  isCurrent(id: number): boolean {
    return id === this.currentId;
  }

  snapshot(): ReconnectSnapshot {
    const hint: ReconnectHint =
      this.noReplyStreak >= 2 ? "blocked" : this.lastOutcome === "slow" ? "slow" : "none";
    return {
      status: this.status,
      attempt: this.attempt,
      noReplyStreak: this.noReplyStreak,
      refusedStreak: this.refusedStreak,
      hint,
      lastDetail: this.lastDetail,
    };
  }

  /** Starts (or restarts) retrying with reset backoff. */
  start(): void {
    this.clearTimers();
    this.closeActive();
    this.failures = 0;
    this.noReplyStreak = 0;
    this.refusedStreak = 0;
    this.lastOutcome = null;
    this.retryingSince = this.clock.now();
    if (this.hidden) {
      this.currentId += 1;
      this.status = "paused_hidden";
      this.emit();
      return;
    }
    this.launchAttempt();
  }

  /** Halts the retry loop and closes any in-flight attempt. */
  stop(): void {
    this.clearTimers();
    this.currentId += 1;
    this.closeActive();
    this.status = "stopped";
    this.emit();
  }

  /**
   * The attempt's channel opened. Retrying stops only on the desktop's `hello` (`markConnected`):
   * if it does not come within `helloMs`, the attempt counts as slow and the loop goes on.
   */
  markOpen(id: number): void {
    if (id !== this.currentId || this.status !== "retrying" || this.opened) return;
    this.opened = true;
    if (this.attemptTimer !== null) this.clock.clearTimeout(this.attemptTimer);
    this.attemptTimer = this.clock.setTimeout(() => {
      this.attemptTimer = null;
      if (id !== this.currentId) return;
      this.currentId += 1;
      this.closeActive();
      this.handleOutcome("slow", "no_hello");
    }, this.helloMs);
  }

  /** The attempt's channel closed before `hello`: count it and keep looping (same backoff). */
  markClosed(id: number): void {
    if (id !== this.currentId || this.status !== "retrying") return;
    this.clearTimers();
    this.currentId += 1;
    this.closeActive();
    this.handleOutcome("slow", "closed_before_hello");
  }

  /** The desktop said `hello`: leaves the live handle open and stops further retries. */
  markConnected(id: number): void {
    if (id !== this.currentId) return;
    if (this.status === "stopped" || this.status === "gave_up" || this.status === "connected") return;
    this.clearTimers();
    this.activeHandle = null;
    this.failures = 0;
    this.noReplyStreak = 0;
    this.refusedStreak = 0;
    this.lastOutcome = null;
    this.status = "connected";
    this.emit();
  }

  /** Pauses retries while the tab is hidden; resets backoff and retries immediately on visible. */
  setHidden(hidden: boolean): void {
    if (this.hidden === hidden) return;
    this.hidden = hidden;
    if (
      this.status === "stopped" ||
      this.status === "gave_up" ||
      this.status === "refused" ||
      this.status === "tap_only" ||
      this.status === "connected"
    ) {
      return;
    }
    if (hidden) {
      this.clearTimers();
      this.currentId += 1;
      this.closeActive();
      this.status = "paused_hidden";
      this.emit();
    } else {
      this.failures = 0;
      this.retryingSince = this.clock.now();
      this.launchAttempt();
    }
  }

  /**
   * Resets backoff and retries immediately on `online` or `navigator.connection` change when
   * waiting between attempts. While an attempt is in flight, ignores wakes unless it has already
   * been running for at least `WAKE_RESTART_AGE_MS` (10 s) so flaky events don't cut off a healthy
   * handshake.
   */
  onNetworkWake(): void {
    if (this.hidden) return;
    if (this.status === "waiting") {
      this.clearTimers();
      this.closeActive();
      this.failures = 0;
      this.retryingSince = this.clock.now();
      this.launchAttempt();
      return;
    }
    if (this.status === "retrying" && this.clock.now() - this.attemptStartedAt >= WAKE_RESTART_AGE_MS) {
      this.clearTimers();
      this.closeActive();
      this.failures = 0;
      this.launchAttempt();
    }
  }

  private launchAttempt(): void {
    this.clearTimers();
    this.closeActive();
    const id = ++this.currentId;
    this.attempt += 1;
    this.attemptStartedAt = this.clock.now();
    this.opened = false;
    this.activeExtended = false;
    this.status = "retrying";
    this.emit();
    // Armed before the attempt is even built: building can hang (IndexedDB right after an iOS
    // resume), and that must still end in a retry, not an endless spinner.
    this.attemptTimer = this.clock.setTimeout(() => {
      this.attemptTimer = null;
      void this.onAttemptTimeout(id);
    }, this.attemptMs);

    this.startAttempt(id).then(
      (result) => {
        if (id !== this.currentId) {
          if (typeof result === "object") result.close();
          return;
        }
        if (result === "tap_only") {
          this.clearTimers();
          this.status = "tap_only";
          this.emit();
          return;
        }
        if (result === "failed") {
          this.clearTimers();
          this.handleOutcome("no_reply", "prepare_failed");
          return;
        }
        this.activeHandle = result;
      },
      () => {
        if (id !== this.currentId) return;
        this.clearTimers();
        this.handleOutcome("no_reply", "prepare_failed");
      },
    );
  }

  private async onAttemptTimeout(id: number): Promise<void> {
    if (id !== this.currentId) return;
    const handle = this.activeHandle;
    if (!handle) {
      // Still building the attempt: give up on it; a late result is closed by the id check.
      this.currentId += 1;
      this.handleOutcome("no_reply", "prepare_timeout");
      return;
    }
    let outcome: ProbeOutcome = "no_reply";
    try {
      outcome = await handle.inspect();
    } catch {
      outcome = "no_reply";
    }
    if (id !== this.currentId) return;
    // On a slow link where replies arrived and DTLS is still progressing, extend the same attempt
    // once by `attemptMs` instead of tearing down an in-progress handshake.
    if (outcome === "slow" && !this.activeExtended) {
      this.activeExtended = true;
      this.noReplyStreak = 0;
      this.refusedStreak = 0;
      this.lastOutcome = "slow";
      this.emit();
      this.attemptTimer = this.clock.setTimeout(() => {
        this.attemptTimer = null;
        void this.onAttemptTimeout(id);
      }, this.attemptMs);
      return;
    }
    this.closeActive();
    this.handleOutcome(outcome);
  }

  private handleOutcome(outcome: ProbeOutcome, detail: AttemptDetail = outcome): void {
    this.lastOutcome = outcome;
    this.lastDetail = detail;
    if (outcome === "refused") {
      this.noReplyStreak = 0;
      this.refusedStreak += 1;
      if (this.refusedStreak >= 2) {
        this.status = "refused";
        this.emit();
        return;
      }
    } else if (outcome === "slow") {
      this.noReplyStreak = 0;
      this.refusedStreak = 0;
    } else {
      this.refusedStreak = 0;
      this.noReplyStreak += 1;
    }
    this.failures += 1;
    if (this.clock.now() - this.retryingSince >= GIVE_UP_MS) {
      // Not forever: a phone away for an hour shows Try again instead of retrying all along.
      this.status = "gave_up";
      this.emit();
      return;
    }
    this.status = "waiting";
    this.emit();
    const delay = backoffDelay(this.failures);
    this.backoffTimer = this.clock.setTimeout(() => {
      this.backoffTimer = null;
      if (this.status === "waiting" && !this.hidden) {
        this.launchAttempt();
      }
    }, delay);
  }

  private clearTimers(): void {
    if (this.attemptTimer !== null) {
      this.clock.clearTimeout(this.attemptTimer);
      this.attemptTimer = null;
    }
    if (this.backoffTimer !== null) {
      this.clock.clearTimeout(this.backoffTimer);
      this.backoffTimer = null;
    }
  }

  private closeActive(): void {
    const h = this.activeHandle;
    this.activeHandle = null;
    h?.close();
  }

  private emit(): void {
    this.onState(this.snapshot());
  }
}
