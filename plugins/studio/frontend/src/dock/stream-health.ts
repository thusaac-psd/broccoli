// How OBS's stream stands, from `GetStreamStatus` read every few seconds:
// what the dock shows, reports in its heartbeat and tells Operations.

/** The fields of `GetStreamStatus` the dock reads. */
export interface StreamStatus {
  outputActive: boolean;
  outputReconnecting: boolean;
  outputSkippedFrames: number;
  outputTotalFrames: number;
  outputBytes: number;
}

export type StreamState = 'off' | 'live' | 'reconnecting';

export interface StreamHealth {
  state: StreamState;
  /** Kilobits a second over the last reads, while live. */
  kbps: number | null;
  /** The share of frames OBS skipped over the last minute, 0 to 1. */
  dropped: number;
}

/** The window dropped frames are counted over. */
export const WINDOW_MS = 60_000;
/** Past this share of frames skipped in the window, the stream is
    dropping frames. */
export const DROPPING = 0.01;

interface Sample extends StreamStatus {
  at: number;
}

/** Keeps the last minute of reads. */
export class StreamWatch {
  private samples: Sample[] = [];

  read(status: StreamStatus, at: number): StreamHealth {
    // A stream started again counts its frames from zero.
    const last = this.samples[this.samples.length - 1];
    if (
      !status.outputActive ||
      (last && status.outputTotalFrames < last.outputTotalFrames)
    ) {
      this.samples = [];
    }
    if (status.outputActive) this.samples.push({ ...status, at });
    this.samples = this.samples.filter(
      (sample, i, all) =>
        sample.at >= at - WINDOW_MS || all[i + 1]?.at === undefined,
    );
    const first = this.samples[0];
    if (!status.outputActive) return { state: 'off', kbps: null, dropped: 0 };
    const frames = first
      ? status.outputTotalFrames - first.outputTotalFrames
      : 0;
    const skipped = first
      ? status.outputSkippedFrames - first.outputSkippedFrames
      : 0;
    const previous = this.samples[this.samples.length - 2];
    const kbps =
      previous && at > previous.at
        ? Math.round(
            ((status.outputBytes - previous.outputBytes) * 8) /
              (at - previous.at),
          )
        : null;
    return {
      state: status.outputReconnecting ? 'reconnecting' : 'live',
      kbps,
      dropped: frames > 0 ? Math.max(0, skipped) / frames : 0,
    };
  }
}

/** What the heartbeat says the stream is doing, in plain words. */
export function streamShowing(health: StreamHealth | null): string {
  if (!health) return 'obs unreachable';
  if (health.state !== 'live') return `stream ${health.state}`;
  const parts = ['stream live'];
  if (health.kbps !== null) parts.push(`${health.kbps} kbps`);
  if (health.dropped >= DROPPING)
    parts.push(`${(health.dropped * 100).toFixed(1)}% dropped`);
  return parts.join(' ');
}
