import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { useT } from "./useT.ts";
import { captureErrorKey, failureKey, formatElapsed, MIN_SAMPLES, Recorder, retryable } from "./voice.ts";
import type { VoiceJobs, VoiceLink, VoiceMode } from "./voice.ts";

/// What the page gives the composer when the desktop offers voice.
export interface VoiceApi {
  mode: Exclude<VoiceMode, "off">;
  jobs: VoiceJobs;
  link: VoiceLink;
}

export type VoicePhase = "idle" | "starting" | "recording" | "converting";

const BARS = 28;
/// How long a passing notice stays up.
const NOTICE_MS = 4000;

/** Recording and transcribing for one composer; everything is dropped when the session changes or the page unmounts. */
export function useVoice(voice: VoiceApi | undefined, sessionId: string, onText: (text: string) => void) {
  const t = useT();
  const [phase, setPhaseState] = useState<VoicePhase>("idle");
  const [hasBuffer, setHasBuffer] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [seconds, setSeconds] = useState(0);
  const phaseRef = useRef<VoicePhase>("idle");
  const rec = useRef<Recorder | null>(null);
  const wav = useRef<Uint8Array | null>(null);
  const job = useRef<string | null>(null);
  const noticeTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const latest = useRef({ voice, onText, t });
  latest.current = { voice, onText, t };

  const setPhase = (p: VoicePhase) => {
    phaseRef.current = p;
    setPhaseState(p);
  };
  const say = (text: string | null, transient = false) => {
    clearTimeout(noticeTimer.current);
    setNotice(text);
    if (text && transient) noticeTimer.current = setTimeout(() => setNotice(null), NOTICE_MS);
  };
  const keep = (bytes: Uint8Array | null) => {
    wav.current = bytes;
    setHasBuffer(bytes !== null);
  };

  /** Sends `bytes` under a fresh job id and waits for the text. */
  const transcribe = (bytes: Uint8Array) => {
    const { voice: v, onText: put, t: tr } = latest.current;
    if (!v || v.mode !== "ready") {
      keep(bytes);
      say(tr("voice_setup"), true);
      setPhase("idle");
      return;
    }
    keep(bytes);
    say(null);
    setPhase("converting");
    const { jobId, result } = v.jobs.start(v.link, bytes);
    job.current = jobId;
    result.then(
      (text) => {
        if (job.current !== jobId) return; // cancelled, or another session's
        job.current = null;
        setPhase("idle");
        if (!text.trim()) {
          keep(null);
          say(tr("voice_nothing"), true);
          return;
        }
        keep(null);
        put(text);
      },
      (e: unknown) => {
        if (job.current !== jobId) return;
        job.current = null;
        setPhase("idle");
        const code = e instanceof Error && "code" in e ? String((e as { code: unknown }).code) : "failed";
        const key = failureKey(code);
        if (!retryable(code)) keep(null);
        say(tr(key), key === "voice_nothing" || key === "voice_setup");
      },
    );
  };

  const stop = (r: Recorder) => {
    if (rec.current !== r) return;
    rec.current = null;
    const done = r.finish();
    if (done.samples < MIN_SAMPLES) {
      setPhase("idle");
      say(latest.current.t("voice_nothing"), true);
      return;
    }
    transcribe(done.wav);
  };

  const begin = () => {
    const { voice: v, t: tr } = latest.current;
    if (!v || phaseRef.current !== "idle") return;
    if (v.mode !== "ready") {
      say(tr("voice_setup"), true);
      return;
    }
    keep(null);
    say(null);
    let r: Recorder;
    try {
      r = new Recorder(); // makes and resumes the AudioContext before anything is awaited
    } catch {
      say(tr("voice_capture_failed"));
      return;
    }
    rec.current = r;
    r.onFull = () => stop(r);
    setSeconds(0);
    setPhase("starting");
    r.start().then(
      () => {
        if (rec.current === r) setPhase("recording");
      },
      (e: unknown) => {
        if (rec.current !== r) return;
        rec.current = null;
        r.cancel();
        setPhase("idle");
        say(latest.current.t(captureErrorKey(e)));
      },
    );
  };

  const discard = () => {
    rec.current?.cancel();
    rec.current = null;
    setPhase("idle");
  };

  /** Ends the transcription: the job is dropped here and on the desktop. */
  const cancelJob = () => {
    const { voice: v } = latest.current;
    const id = job.current;
    job.current = null;
    if (v && id) v.jobs.cancel(v.link, id);
    setPhase("idle");
  };

  const retry = () => {
    const { voice: v, t: tr } = latest.current;
    if (!wav.current || phaseRef.current !== "idle") return;
    if (!v || v.mode !== "ready") {
      say(tr("voice_setup"), true);
      return;
    }
    transcribe(wav.current);
  };

  const api = useRef({ discard, cancelJob, stop });
  api.current = { discard, cancelJob, stop };

  useEffect(() => {
    if (phase !== "recording") return;
    const id = setInterval(() => setSeconds(Math.floor(rec.current?.seconds ?? 0)), 200);
    return () => clearInterval(id);
  }, [phase]);

  // A page in the background pauses the link: the recording stops and waits, buffered, for Retry.
  useEffect(() => {
    const onHide = () => {
      if (document.visibilityState !== "hidden") return;
      const r = rec.current;
      if (!r) return;
      if (phaseRef.current !== "recording") {
        api.current.discard();
        return;
      }
      rec.current = null;
      const done = r.finish();
      setPhase("idle");
      if (done.samples < MIN_SAMPLES) return;
      keep(done.wav);
      say(latest.current.t("voice_background"));
    };
    document.addEventListener("visibilitychange", onHide);
    return () => document.removeEventListener("visibilitychange", onHide);
  }, []);

  // Another session, or leaving the page: nothing carries over.
  useEffect(
    () => () => {
      api.current.discard();
      if (job.current) api.current.cancelJob();
      keep(null);
      say(null);
    },
    [sessionId],
  );

  return {
    phase,
    busy: phase !== "idle",
    seconds,
    hasBuffer,
    notice,
    recorder: rec,
    begin,
    stop: () => rec.current && stop(rec.current),
    discard,
    cancelJob,
    retry,
    /** The recording kept for Retry is dropped (the message was sent). */
    forget: () => keep(null),
  };
}

const Icon = ({ children, size = 18 }: { children: ReactNode; size?: number }) => (
  <svg viewBox="0 0 24 24" width={size} height={size} fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    {children}
  </svg>
);

export function MicButton({ onClick }: { onClick(): void }) {
  const t = useT();
  return (
    <button type="button" className="voice-btn mic" aria-label={t("voice_dictate")} title={t("voice_dictate")} onClick={onClick}>
      <Icon>
        <rect x="9" y="3" width="6" height="11" rx="3" />
        <path d="M5 11a7 7 0 0 0 14 0M12 18v3" />
      </Icon>
    </button>
  );
}

export function RetryButton({ onClick }: { onClick(): void }) {
  const t = useT();
  return (
    <button type="button" className="voice-btn retry" aria-label={t("voice_retry")} title={t("voice_retry")} onClick={onClick}>
      <Icon size={16}>
        <path d="M4 12a8 8 0 1 0 2.5-5.8M4 4v5h5" />
      </Icon>
    </button>
  );
}

/** Live bars of the microphone, redrawn a few times a second. */
function Waveform({ read, live }: { read(bars: number): number[]; live: boolean }) {
  const [bars, setBars] = useState<number[]>(() => new Array<number>(BARS).fill(0));
  const reader = useRef(read);
  reader.current = read;
  useEffect(() => {
    if (!live) return;
    const id = setInterval(() => setBars(reader.current(BARS)), 70);
    return () => clearInterval(id);
  }, [live]);
  return (
    <span className={live ? "voice-wave" : "voice-wave idle"} aria-hidden="true">
      {bars.map((h, i) => (
        <i key={i} style={live ? { height: `${Math.max(8, Math.round(Math.min(1, h * 2.2) * 100))}%` } : { animationDelay: `${(i % 7) * 0.12}s` }} />
      ))}
    </span>
  );
}

/** Takes the textarea's place while recording or transcribing. */
export function VoicePanel({ v }: { v: ReturnType<typeof useVoice> }) {
  const t = useT();
  const recording = v.phase === "starting" || v.phase === "recording";
  return (
    <div className="voice-panel" role="group" aria-label={recording ? t("voice_recording") : t("voice_transcribing")}>
      {recording ? (
        <>
          <span className="voice-dot" aria-hidden="true" />
          <span className="voice-time">{formatElapsed(v.seconds)}</span>
          <Waveform read={(n) => v.recorder.current?.levels(n) ?? new Array<number>(n).fill(0)} live={v.phase === "recording"} />
          <button type="button" className="voice-btn discard" aria-label={t("voice_discard")} title={t("voice_discard")} onClick={v.discard}>
            <Icon size={14}>
              <path d="M6 6l12 12M18 6L6 18" />
            </Icon>
          </button>
          {v.phase === "recording" && (
            <button type="button" className="voice-btn stop-rec" aria-label={t("voice_stop")} title={t("voice_stop")} onClick={v.stop}>
              <svg viewBox="0 0 24 24" width="14" height="14" aria-hidden="true">
                <rect x="5" y="5" width="14" height="14" fill="currentColor" />
              </svg>
            </button>
          )}
        </>
      ) : (
        <>
          <Waveform read={() => []} live={false} />
          <span className="voice-label" role="status">
            {t("voice_transcribing")}
          </span>
          <button type="button" className="voice-btn discard" aria-label={t("voice_cancel")} title={t("voice_cancel")} onClick={v.cancelJob}>
            <Icon size={14}>
              <path d="M6 6l12 12M18 6L6 18" />
            </Icon>
          </button>
        </>
      )}
    </div>
  );
}
